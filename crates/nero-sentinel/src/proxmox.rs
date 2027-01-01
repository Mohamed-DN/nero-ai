//! One read of a Proxmox VE cluster: its nodes, virtual machines and containers.
//!
//! The address is in `NERO_PVE_URL`. The key, `user@realm!name=secret`, is in `NERO_PVE_TOKEN`
//! or is the server secret `PROXMOX`. A private certificate authority goes in
//! `NERO_SENTINEL_CA_FILE`. Only one GET request exists here, so nothing can be changed.

use crate::collector::{resolve_secret, tls_client_config};
use crate::monitors::describe;
use reqwest::{header, redirect, Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const SECRET_REFERENCE: &str = "PROXMOX";

/// What Proxmox says about one node or guest. What it left out stays empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProxmoxItem {
    /// `node`, `qemu` or `lxc`.
    #[serde(rename = "type")]
    pub kind: String,
    pub node: Option<String>,
    pub vmid: Option<u32>,
    pub name: Option<String>,
    pub status: Option<String>,
    /// Share of `maxcpu` in use, from 0 to 1.
    pub cpu: Option<f64>,
    pub maxcpu: Option<f64>,
    pub mem: Option<u64>,
    pub maxmem: Option<u64>,
    /// Seconds.
    pub uptime: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProxmoxClusterSnapshot {
    pub configured: bool,
    pub reachable: bool,
    pub nodes: Vec<ProxmoxItem>,
    pub guests: Vec<ProxmoxItem>,
    /// Why there is no reading, or what is missing from it.
    pub problem: Option<String>,
}

#[derive(Deserialize)]
struct Answer {
    data: Vec<serde_json::Value>,
}

/// Reads the cluster once. Never fails: what goes wrong becomes part of the reading.
pub async fn read_cluster() -> ProxmoxClusterSnapshot {
    let url = std::env::var("NERO_PVE_URL").unwrap_or_default();
    if url.trim().is_empty() {
        return ProxmoxClusterSnapshot::default();
    }
    let token = std::env::var("NERO_PVE_TOKEN")
        .ok()
        .filter(|token| !token.trim().is_empty())
        .map_or_else(|| resolve_secret(SECRET_REFERENCE), Ok);
    let reading = match token {
        Ok(token) => read_from(url.trim(), token.trim()).await,
        Err(problem) => Err(problem),
    };
    reading.unwrap_or_else(|problem| ProxmoxClusterSnapshot {
        configured: true,
        problem: Some(problem),
        ..ProxmoxClusterSnapshot::default()
    })
}

async fn read_from(address: &str, token: &str) -> Result<ProxmoxClusterSnapshot, String> {
    let mut url = Url::parse(address).map_err(|_| "NERO_PVE_URL is not an address".to_string())?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if url.scheme() != "https" && !local {
        return Err("NERO_PVE_URL must start with https, or the key would travel in clear".into());
    }
    url.set_path("/api2/json/cluster/resources");
    url.set_query(None);
    let mut authorization = header::HeaderValue::from_str(&format!("PVEAPIToken={token}"))
        .map_err(|_| "the Proxmox key holds characters that are not allowed".to_string())?;
    authorization.set_sensitive(true);

    // A redirect could carry the key to another machine.
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .redirect(redirect::Policy::none())
        .no_proxy()
        .use_preconfigured_tls(tls_client_config()?)
        .build()
        .map_err(|e| format!("HTTP client: {e}"))?;
    let response = client
        .get(url)
        .header(header::AUTHORIZATION, authorization)
        .send()
        .await
        .map_err(|e| describe(&e.without_url()))?;
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            return Err(format!("the key was refused ({})", response.status()));
        }
        status if !status.is_success() => return Err(format!("Proxmox answered {status}")),
        _ => {}
    }
    let answer: Answer = response
        .json()
        .await
        .map_err(|e| format!("the answer was not understood: {}", e.without_url()))?;
    Ok(sort_out(answer))
}

fn sort_out(answer: Answer) -> ProxmoxClusterSnapshot {
    let mut snapshot = ProxmoxClusterSnapshot {
        configured: true,
        reachable: true,
        ..ProxmoxClusterSnapshot::default()
    };
    let mut unread = 0_usize;
    for value in answer.data {
        // Storage, pools and networks are in the same answer.
        let kind = value.get("type").and_then(serde_json::Value::as_str);
        let list = match kind {
            Some("node") => &mut snapshot.nodes,
            Some("qemu" | "lxc") => &mut snapshot.guests,
            _ => continue,
        };
        match serde_json::from_value(value) {
            Ok(item) => list.push(item),
            Err(_) => unread += 1,
        }
    }
    snapshot.guests.sort_by_key(|guest| guest.vmid);
    snapshot.problem = if unread > 0 {
        Some(format!("{unread} items were not understood"))
    } else if snapshot.guests.is_empty() {
        Some("the key sees no virtual machine: it needs the role PVEAuditor on /".to_string())
    } else {
        None
    };
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Answers one request and gives back what was asked.
    async fn serve(status: &str, body: &str) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = format!("http://{}", listener.local_addr().expect("address"));
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let asked = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut buffer = vec![0; 4096];
            let read = stream.read(&mut buffer).await.expect("read");
            stream.write_all(answer.as_bytes()).await.expect("write");
            String::from_utf8_lossy(&buffer[..read]).into_owned()
        });
        (address, asked)
    }

    #[tokio::test]
    async fn one_request_reads_nodes_and_guests_and_invents_nothing() {
        let body = r#"{"data":[
            {"type":"lxc","vmid":202,"name":"web","node":"one","status":"stopped"},
            {"type":"qemu","vmid":201,"name":"db","node":"one","status":"running",
             "cpu":0.25,"maxcpu":4,"mem":1024,"maxmem":4096,"uptime":60},
            {"type":"storage","storage":"local","node":"one"},
            {"type":"node","node":"one","status":"online","maxcpu":16}]}"#;
        let (address, asked) = serve("200 OK", body).await;
        let snapshot = read_from(&address, "nero@pve!read=key")
            .await
            .expect("read");
        assert_eq!(snapshot.problem, None);
        assert_eq!(snapshot.nodes.len(), 1);
        assert_eq!(snapshot.nodes[0].mem, None, "not measured is not zero");
        let ids: Vec<_> = snapshot.guests.iter().map(|guest| guest.vmid).collect();
        assert_eq!(ids, [Some(201), Some(202)]);
        assert_eq!(snapshot.guests[0].cpu, Some(0.25));

        let asked = asked.await.expect("server");
        assert!(asked.starts_with("GET /api2/json/cluster/resources HTTP/1.1"));
        assert!(asked.contains("PVEAPIToken=nero@pve!read=key"));
    }

    #[tokio::test]
    async fn a_refusal_and_a_blind_key_say_what_to_do() {
        let (address, _) = serve("401 No ticket", "").await;
        let problem = read_from(&address, "wrong").await.expect_err("refused");
        assert!(problem.contains("refused"), "{problem}");
        assert!(!problem.contains("wrong"), "{problem}");

        let (address, _) = serve("200 OK", r#"{"data":[]}"#).await;
        let snapshot = read_from(&address, "blind").await.expect("read");
        assert!(snapshot.problem.is_some_and(|p| p.contains("PVEAuditor")));
    }

    #[tokio::test]
    async fn the_key_never_travels_in_clear() {
        let problem = read_from("http://pve.example.com:8006", "key").await;
        assert!(problem.is_err_and(|p| p.contains("https")));
    }
}
