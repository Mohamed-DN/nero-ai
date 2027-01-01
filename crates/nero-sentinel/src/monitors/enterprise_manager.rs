//! Oracle Enterprise Manager 13.5 or later through its REST API, with `GET` requests only.

use super::http::{Api, Login};
use super::{Failure, MonitorConfig, MonitorKind, MonitorProblem, MonitorReading};
use crate::alerts::AlertSeverity;
use jiff::Timestamp;
use reqwest::Url;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Enterprise Manager answers in pages. The rest of a longer list is reported as missing.
const MAX_PAGES: usize = 10;
/// Without this the server returns only the last 31 days.
const INCIDENT_AGE_HOURS: &str = "87600";
const TARGET_TYPES: [&str; 5] = [
    "oracle_database",
    "rac_database",
    "oracle_pdb",
    "oracle_listener",
    "host",
];

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
    #[serde(default)]
    links: Links,
}

#[derive(Default, Deserialize)]
struct Links {
    next: Option<Link>,
}

#[derive(Deserialize)]
struct Link {
    href: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    id: String,
    name: String,
    type_name: String,
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Incident {
    display_id: i64,
    is_open: bool,
    message: String,
    severity: String,
    time_created: Option<Timestamp>,
    status: Option<String>,
    suppression_status: Option<Suppression>,
    #[serde(default)]
    targets: Vec<IncidentTarget>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suppression {
    is_suppressed: bool,
}

/// The reference names these fields in two ways.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IncidentTarget {
    #[serde(alias = "targetName")]
    name: Option<String>,
}

/// Follows `next` only on the same server. True means that more pages were left out.
async fn pages<T: DeserializeOwned>(api: &Api, first: Url) -> Result<(Vec<T>, bool), Failure> {
    let mut items = Vec::new();
    let mut url = first;
    for _ in 0..MAX_PAGES {
        let page: Page<T> = api.read(api.get(url.clone())).await?;
        items.extend(page.items);
        let Some(next) = page.links.next else {
            return Ok((items, false));
        };
        let next = url
            .join(&next.href)
            .map_err(|e| Failure::Unreachable(format!("next page: {e}")))?;
        if next.origin() != url.origin() {
            return Err(Failure::Unreachable(
                "the next page is on another server".into(),
            ));
        }
        if next == url {
            return Ok((items, false));
        }
        url = next;
    }
    Ok((items, true))
}

fn address(url: &Url, path: &[&str]) -> Result<Url, Failure> {
    let mut url = url.clone();
    url.path_segments_mut()
        .map_err(|()| Failure::NotRead("the address has no path".into()))?
        .clear()
        .extend(["em", "api"])
        .extend(path);
    Ok(url)
}

pub(super) async fn read(config: &MonitorConfig, url: &Url) -> Result<MonitorReading, Failure> {
    let api = Api::new(config, Login::Basic)?;
    let mut incidents = address(url, &["incidents"])?;
    incidents
        .query_pairs_mut()
        .append_pair("ageInHoursLessThanOrEqualTo", INCIDENT_AGE_HOURS)
        .append_pair("sort", "timeUpdated:DESC")
        .append_pair("limit", "200");
    let mut targets = address(url, &["targets"])?;
    targets
        .query_pairs_mut()
        .append_pair("include", "targetStatus")
        .append_pair("limit", "2000")
        .extend_pairs(TARGET_TYPES.map(|t| ("typeName", t)));
    let (incidents, more_incidents) = pages::<Incident>(&api, incidents).await?;
    let (targets, more_targets) = pages::<Target>(&api, targets).await?;
    let mut reading = reading(&targets, incidents);
    reading.truncated |= more_incidents || more_targets;
    Ok(reading)
}

fn reading(targets: &[Target], incidents: Vec<Incident>) -> MonitorReading {
    let mut problems: Vec<MonitorProblem> = incidents
        .into_iter()
        .filter(|i| i.is_open)
        .filter_map(|i| {
            let severity = match i.severity.as_str() {
                "FATAL" | "CRITICAL" => AlertSeverity::Critical,
                "WARNING" | "MINOR_WARNING" => AlertSeverity::Warning,
                _ => return None,
            };
            let name = i.targets.into_iter().find_map(|t| t.name);
            Some(MonitorProblem {
                object: name.unwrap_or_else(|| "Enterprise Manager".into()),
                check: format!("#{}", i.display_id),
                severity,
                message: i.message,
                since: i.time_created,
                handled: i.suppression_status.is_some_and(|s| s.is_suppressed)
                    || i.status
                        .is_some_and(|s| s.eq_ignore_ascii_case("acknowledged")),
            })
        })
        .collect();
    let down: Vec<&Target> = targets
        .iter()
        .filter(|t| t.status.as_deref() == Some("DOWN"))
        .collect();
    // A target that is down normally has an incident, unless its rules were changed.
    let explained: HashSet<String> = problems
        .iter()
        .filter(|p| p.severity == AlertSeverity::Critical)
        .map(|p| p.object.clone())
        .collect();
    problems.extend(
        down.iter()
            .filter(|t| !explained.contains(&t.name))
            .map(|t| MonitorProblem {
                object: t.name.clone(),
                check: String::new(),
                severity: AlertSeverity::Critical,
                message: t.type_name.clone(),
                since: None,
                handled: false,
            }),
    );
    MonitorReading {
        objects: Some(targets.len()),
        objects_down: Some(down.len()),
        ..MonitorReading::default()
    }
    .with_problems(problems)
}

/// The latest values of one metric group, as Enterprise Manager collected them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct MetricRows {
    pub target_name: String,
    pub metric_group_name: String,
    pub time_collected: Option<String>,
    pub items: Vec<BTreeMap<String, Option<String>>>,
}

/// Reads one metric group of one target, such as `problemTbsp` of a database.
pub async fn latest_metrics(
    config: &MonitorConfig,
    target: &str,
    group: &str,
) -> Result<MetricRows, Failure> {
    let (_, url) = config
        .parse()
        .map_err(|e| Failure::NotRead(e.to_string()))?;
    if config.kind != MonitorKind::EnterpriseManager {
        return Err(Failure::NotRead(
            "only Enterprise Manager has metric groups".into(),
        ));
    }
    let api = Api::new(config, Login::Basic)?;
    let mut search = address(&url, &["targets"])?;
    search.query_pairs_mut().append_pair("name", target);
    let found: Page<Target> = api.read(api.get(search)).await?;
    let found = match found.items.as_slice() {
        [one] => one.id.clone(),
        [] => return Err(Failure::NotRead(format!("no target is called '{target}'"))),
        // An instance and its host can share a name.
        many => many
            .iter()
            .find(|t| TARGET_TYPES.contains(&t.type_name.as_str()))
            .map(|t| t.id.clone())
            .ok_or_else(|| Failure::NotRead(format!("several targets are called '{target}'")))?,
    };
    let mut rows = address(
        &url,
        &["targets", &found, "metricGroups", group, "latestData"],
    )?;
    rows.query_pairs_mut().append_pair("limit", "500");
    api.read(api.get(rows)).await
}
