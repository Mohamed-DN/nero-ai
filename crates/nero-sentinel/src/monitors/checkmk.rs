//! Checkmk through its REST API, through Livestatus, or through the agent of one machine.

use super::http::{describe, Api, Login};
use super::{site, Failure, MonitorConfig, MonitorProblem, MonitorReading};
use crate::alerts::AlertSeverity;
use crate::collector::tls_client_config;
use jiff::Timestamp;
use reqwest::{StatusCode, Url};
use rustls::pki_types::ServerName;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

const LIVESTATUS_PORT: u16 = 6557;
const AGENT_PORT: u16 = 6556;
const MAX_ANSWER_BYTES: u64 = 32 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

const HOST_COLUMNS: [&str; 7] = [
    "name",
    "state",
    "state_type",
    "acknowledged",
    "scheduled_downtime_depth",
    "plugin_output",
    "last_state_change",
];
const SERVICE_COLUMNS: [&str; 8] = [
    "host_name",
    "description",
    "state",
    "acknowledged",
    "scheduled_downtime_depth",
    "host_scheduled_downtime_depth",
    "plugin_output",
    "last_state_change",
];

/// `state_type` 1 is a confirmed state, after the retries set in Checkmk.
const CONFIRMED: i64 = 1;

/// Livestatus sends rows without names, so the fields keep the order of the columns.
#[derive(Debug, Deserialize)]
struct Host {
    name: String,
    state: i64,
    state_type: i64,
    acknowledged: i64,
    scheduled_downtime_depth: i64,
    plugin_output: String,
    last_state_change: i64,
}

#[derive(Debug, Deserialize)]
struct Service {
    host_name: String,
    description: String,
    state: i64,
    acknowledged: i64,
    scheduled_downtime_depth: i64,
    host_scheduled_downtime_depth: i64,
    plugin_output: String,
    last_state_change: i64,
}

fn since(seconds: i64) -> Option<Timestamp> {
    (seconds > 0)
        .then(|| Timestamp::from_second(seconds).ok())
        .flatten()
}

/// Services are those of hosts that are up: a host that is down explains its own services.
fn reading(version: Option<String>, hosts: &[Host], services: Vec<Service>) -> MonitorReading {
    let down: Vec<&Host> = hosts
        .iter()
        .filter(|h| h.state != 0 && h.state_type == CONFIRMED)
        .collect();
    let problems = down
        .iter()
        .map(|h| MonitorProblem {
            object: h.name.clone(),
            check: String::new(),
            // 2 is "unreachable": the fault is in a machine on the way.
            severity: if h.state == 1 {
                AlertSeverity::Critical
            } else {
                AlertSeverity::Warning
            },
            message: h.plugin_output.clone(),
            since: since(h.last_state_change),
            handled: h.acknowledged != 0 || h.scheduled_downtime_depth > 0,
        })
        .chain(services.into_iter().map(|s| MonitorProblem {
            handled: s.acknowledged != 0
                || s.scheduled_downtime_depth > 0
                || s.host_scheduled_downtime_depth > 0,
            object: s.host_name,
            check: s.description,
            severity: service_severity(s.state),
            message: s.plugin_output,
            since: since(s.last_state_change),
        }))
        .collect();
    MonitorReading {
        version,
        objects: Some(hosts.len()),
        objects_down: Some(down.len()),
        ..MonitorReading::default()
    }
    .with_problems(problems)
}

/// 1 is a warning, 2 critical and 3 unknown.
fn service_severity(state: i64) -> AlertSeverity {
    if state == 2 {
        AlertSeverity::Critical
    } else {
        AlertSeverity::Warning
    }
}

#[derive(Deserialize)]
struct Collection<T> {
    value: Vec<Member<T>>,
}

#[derive(Deserialize)]
struct Member<T> {
    extensions: T,
}

pub(super) async fn rest(config: &MonitorConfig, url: &Url) -> Result<MonitorReading, Failure> {
    let api = Api::new(config, Login::CheckmkBearer)?;
    let site = site(url).unwrap_or_default();
    let base = url
        .join(&format!("/{site}/check_mk/api/1.0/"))
        .map_err(|e| Failure::NotRead(e.to_string()))?;
    let at = |path: &str| base.join(path).map_err(|e| Failure::NotRead(e.to_string()));
    let version: Value = api.read(api.get(at("version")?)).await?;
    let version = version["versions"]["checkmk"].as_str().map(str::to_string);
    let hosts = collection::<Host>(
        &api,
        at("domain-types/host/collections/all")?,
        &HOST_COLUMNS,
        None,
    )
    .await?;
    let is = |op: &str, left: &str, right: &str| json!({"op": op, "left": left, "right": right});
    let query = json!({"op": "and", "expr": [
        is("!=", "state", "0"), is("=", "state_type", "1"), is("=", "host_state", "0"),
    ]});
    let services = collection::<Service>(
        &api,
        at("domain-types/service/collections/all")?,
        &SERVICE_COLUMNS,
        Some(query),
    )
    .await?;
    Ok(reading(version, &hosts, services))
}

/// Newer versions read the query from the body, older ones from the address.
async fn collection<T: DeserializeOwned>(
    api: &Api,
    url: Url,
    columns: &[&str],
    query: Option<Value>,
) -> Result<Vec<T>, Failure> {
    let mut body = json!({ "columns": columns });
    if let Some(query) = &query {
        body["query"] = query.clone();
    }
    let answer = match api.send(api.post(url.clone()).json(&body)).await? {
        Err(StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) => {
            let mut pairs: Vec<(&str, String)> = columns
                .iter()
                .map(|c| ("columns", (*c).to_string()))
                .collect();
            pairs.extend(query.map(|q| ("query", q.to_string())));
            api.read(api.get(url).query(&pairs)).await?
        }
        Err(status) => {
            return Err(Failure::Unreachable(format!(
                "the server answered {status}"
            )))
        }
        Ok(answer) => answer,
    };
    let answer: Collection<T> = answer;
    Ok(answer.value.into_iter().map(|m| m.extensions).collect())
}

pub(super) async fn livestatus(url: &Url) -> Result<MonitorReading, Failure> {
    let version: Vec<(String,)> = ask(url, "GET status\nColumns: livestatus_version\n").await?;
    let hosts = format!("GET hosts\nColumns: {}\n", HOST_COLUMNS.join(" "));
    let hosts: Vec<Host> = ask(url, &hosts).await?;
    let services = format!(
        "GET services\nColumns: {}\nFilter: state != 0\nFilter: state_type = {CONFIRMED}\n\
         Filter: host_state = 0\n",
        SERVICE_COLUMNS.join(" ")
    );
    let services: Vec<Service> = ask(url, &services).await?;
    let version = version.into_iter().next().map(|row| row.0);
    Ok(reading(version, &hosts, services))
}

async fn connect(url: &Url, default_port: u16) -> Result<TcpStream, Failure> {
    let host = url.host_str().unwrap_or_default();
    let address = (
        host.trim_matches(['[', ']']),
        url.port().unwrap_or(default_port),
    );
    match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(address)).await {
        Ok(stream) => stream.map_err(|e| Failure::Unreachable(describe(&e))),
        Err(_) => Err(Failure::Unreachable("no connection in 5 seconds".into())),
    }
}

async fn ask<T: DeserializeOwned>(url: &Url, query: &str) -> Result<Vec<T>, Failure> {
    let stream = connect(url, LIVESTATUS_PORT).await?;
    let request = format!("{query}OutputFormat: json\nResponseHeader: fixed16\n\n");
    let answer = if url.scheme() == "livestatus" {
        // The certificate of a Checkmk site carries the name of the site, not of the machine.
        let name = site(url).or(url.host_str()).unwrap_or_default();
        let name = ServerName::try_from(name.to_string())
            .map_err(|e| Failure::NotRead(format!("the name of the site: {e}")))?;
        let tls = tls_client_config().map_err(Failure::NotRead)?;
        let stream = tokio_rustls::TlsConnector::from(Arc::new(tls))
            .connect(name, stream)
            .await
            .map_err(|e| Failure::Unreachable(describe(&e)))?;
        exchange(stream, &request).await?
    } else {
        exchange(stream, &request).await?
    };
    let text = String::from_utf8_lossy(&answer);
    serde_json::from_str(&text)
        .map_err(|e| Failure::Unreachable(format!("the answer was not understood: {e}")))
}

/// The answer starts with 16 bytes: a status of three digits and the length of the rest.
async fn exchange(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    request: &str,
) -> Result<Vec<u8>, Failure> {
    let broken = |e: std::io::Error| Failure::Unreachable(format!("Livestatus: {}", describe(&e)));
    stream.write_all(request.as_bytes()).await.map_err(broken)?;
    stream.flush().await.map_err(broken)?;
    let mut header = [0; 16];
    stream.read_exact(&mut header).await.map_err(broken)?;
    let header = String::from_utf8_lossy(&header);
    let (Some(status), Some(length)) = (
        header.get(..3),
        header.get(3..).and_then(|l| l.trim().parse::<u64>().ok()),
    ) else {
        return Err(Failure::Unreachable("this is not Livestatus".into()));
    };
    if length > MAX_ANSWER_BYTES {
        return Err(Failure::Unreachable("the answer is too large".into()));
    }
    let mut body = Vec::new();
    stream
        .take(length)
        .read_to_end(&mut body)
        .await
        .map_err(broken)?;
    if status != "200" {
        return Err(Failure::Unreachable(format!(
            "Livestatus answered {status}: {}",
            String::from_utf8_lossy(&body)
        )));
    }
    Ok(body)
}

pub(super) async fn agent(url: &Url) -> Result<MonitorReading, Failure> {
    let stream = connect(url, AGENT_PORT).await?;
    let mut output = Vec::new();
    let mut limited = stream.take(MAX_ANSWER_BYTES);
    // A registered agent offers TLS with two digits and then waits for the other side.
    let mut start = [0; 2];
    match limited.read_exact(&mut start).await {
        Ok(_) if start == *b"<<" => output.extend(start),
        Ok(_) => {
            return Err(Failure::Unreachable(
                "this agent answers only to its Checkmk server: register the server instead".into(),
            ))
        }
        Err(_) => {
            return Err(Failure::Unreachable(
                "the agent said nothing: this server may be missing from its allowed addresses"
                    .into(),
            ))
        }
    }
    limited
        .read_to_end(&mut output)
        .await
        .map_err(|e| Failure::Unreachable(format!("agent: {}", describe(&e))))?;
    let host = url.host_str().unwrap_or_default();
    Ok(read_agent_output(host, &String::from_utf8_lossy(&output)))
}

/// File systems, memory and local checks. Disks hold 80 and 90 percent, memory 90 and 95.
fn read_agent_output(host: &str, output: &str) -> MonitorReading {
    let mut section = "";
    let mut inodes = false;
    let mut version = None;
    let mut name = host.to_string();
    let (mut memory_total, mut memory_free) = (None, None);
    let mut found: Vec<(String, AlertSeverity, String)> = Vec::new();
    for line in output.lines() {
        if let Some(header) = line
            .strip_prefix("<<<")
            .and_then(|rest| rest.strip_suffix(">>>"))
        {
            section = header.split(':').next().unwrap_or_default();
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        match (section, words.as_slice()) {
            ("check_mk", ["Version:", v]) => version = Some((*v).to_string()),
            ("check_mk", ["Hostname:", h]) => name = (*h).to_string(),
            ("mem", ["MemTotal:", kib, ..]) => memory_total = kib.parse::<f64>().ok(),
            ("mem", ["MemAvailable:", kib, ..]) => memory_free = kib.parse::<f64>().ok(),
            ("df" | "df_v2", [marker]) if marker.starts_with('[') => {
                inodes = marker.contains("inodes_start");
            }
            ("df" | "df_v2", [_, _, _, _, _, percent, mount @ ..]) if !inodes => {
                let used = percent.trim_end_matches('%').parse::<f64>().ok();
                if let Some(severity) = used.and_then(|u| over(u, 80.0, 90.0)) {
                    let check = format!("Filesystem {}", mount.join(" "));
                    found.push((check, severity, format!("{percent} used")));
                }
            }
            ("local", [state, ..]) => {
                let Some(severity) = local_severity(state) else {
                    continue;
                };
                let (check, rest) = local_name(line);
                found.push((check, severity, rest));
            }
            _ => {}
        }
    }
    if let (Some(total), Some(free)) = (memory_total, memory_free) {
        let used = 100.0 * (1.0 - free / total);
        if let Some(severity) = (total > 0.0).then(|| over(used, 90.0, 95.0)).flatten() {
            found.push(("Memory".into(), severity, format!("{used:.0}% used")));
        }
    }
    MonitorReading {
        version,
        objects: Some(1),
        objects_down: Some(0),
        ..MonitorReading::default()
    }
    .with_problems(
        found
            .into_iter()
            .map(|(check, severity, message)| MonitorProblem {
                object: name.clone(),
                check,
                severity,
                message,
                since: None,
                handled: false,
            })
            .collect(),
    )
}

fn over(used: f64, warning: f64, critical: f64) -> Option<AlertSeverity> {
    if used >= critical {
        Some(AlertSeverity::Critical)
    } else {
        (used >= warning).then_some(AlertSeverity::Warning)
    }
}

/// `P` leaves the judgement to the Checkmk server, which is not here.
fn local_severity(state: &str) -> Option<AlertSeverity> {
    match state {
        "1" | "3" => Some(AlertSeverity::Warning),
        "2" => Some(AlertSeverity::Critical),
        _ => None,
    }
}

/// A local check is `state name metrics text`, with quotes around a name with spaces.
fn local_name(line: &str) -> (String, String) {
    let rest = line
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest.trim_start());
    let (name, rest) = match rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
        Some(quoted) => quoted,
        None => rest.split_once(char::is_whitespace).unwrap_or((rest, "")),
    };
    let text = rest
        .trim_start()
        .split_once(char::is_whitespace)
        .map_or("", |(_, text)| text);
    (name.to_string(), text.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_output_is_judged_without_a_server() {
        let output = "<<<check_mk>>>\nVersion: 2.4.0\nHostname: db-01\n\
            <<<df_v2>>>\n/dev/sda1 ext4 100 93 7 93% /var/lib/my data\n/dev/sdb1 ext4 100 10 90 10% /\n\
            [df_inodes_start]\n/dev/sda1 ext4 100 99 1 99% /var\n[df_inodes_end]\n\
            <<<mem>>>\nMemTotal: 1000 kB\nMemFree: 10 kB\nMemAvailable: 80 kB\n\
            <<<local:sep(0)>>>\n2 \"Backup of today\" - no file since 30 h\n0 Fine - ok\n1 Queue count=5 five waiting\nP Load load=1;5;9\n";
        let reading = read_agent_output("192.0.2.1", output);
        assert_eq!(reading.version.as_deref(), Some("2.4.0"));
        let found: Vec<_> = reading
            .problems
            .iter()
            .map(|p| {
                (
                    p.object.as_str(),
                    p.check.as_str(),
                    p.severity,
                    p.message.as_str(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                (
                    "db-01",
                    "Backup of today",
                    AlertSeverity::Critical,
                    "no file since 30 h"
                ),
                (
                    "db-01",
                    "Filesystem /var/lib/my data",
                    AlertSeverity::Critical,
                    "93% used"
                ),
                ("db-01", "Memory", AlertSeverity::Warning, "92% used"),
                ("db-01", "Queue", AlertSeverity::Warning, "five waiting"),
            ]
        );
    }

    #[test]
    fn hosts_down_are_critical_and_handled_ones_are_marked() {
        let host = |name: &str, state, state_type, acknowledged| Host {
            name: name.into(),
            state,
            state_type,
            acknowledged,
            scheduled_downtime_depth: 0,
            plugin_output: String::new(),
            last_state_change: 1_700_000_000,
        };
        let hosts = [
            host("up", 0, 1, 0),
            host("down", 1, 1, 0),
            host("maybe", 1, 0, 0),
            host("known", 1, 1, 1),
        ];
        let service = Service {
            host_name: "up".into(),
            description: "CPU".into(),
            state: 3,
            acknowledged: 0,
            scheduled_downtime_depth: 0,
            host_scheduled_downtime_depth: 1,
            plugin_output: String::new(),
            last_state_change: 0,
        };
        let reading = reading(None, &hosts, vec![service]);
        assert_eq!((reading.objects, reading.objects_down), (Some(4), Some(2)));
        let found: Vec<_> = reading
            .problems
            .iter()
            .map(|p| (p.object.as_str(), p.severity, p.handled, p.since.is_some()))
            .collect();
        assert_eq!(
            found,
            [
                ("down", AlertSeverity::Critical, false, true),
                ("known", AlertSeverity::Critical, true, true),
                ("up", AlertSeverity::Warning, true, false),
            ]
        );
    }
}
