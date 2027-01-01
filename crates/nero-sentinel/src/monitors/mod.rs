//! Other monitoring systems read by Sentinel: Checkmk and Oracle Enterprise Manager.
//!
//! Only what is wrong now is copied. History, graphs and every change stay in the system that
//! owns them, and nothing here can write to it.

mod checkmk;
mod enterprise_manager;
mod http;
pub(crate) use http::describe;

pub use enterprise_manager::{latest_metrics, MetricRows};

use crate::alerts::AlertSeverity;
use crate::fleet::{is_valid_credential_ref, is_valid_target_name, TargetState};
use jiff::Timestamp;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{RwLock, RwLockWriteGuard};
use std::time::Duration;
use thiserror::Error;

const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// Problems kept from one system, the worst first.
pub const MAX_PROBLEMS: usize = 200;
const MAX_TEXT_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorKind {
    Checkmk,
    EnterpriseManager,
}

/// What the operator registers. Holds the *name* of a secret, never the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorConfig {
    pub name: String,
    pub kind: MonitorKind,
    /// The way to read a Checkmk follows from its address, see [`Way`].
    pub address: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub credential_ref: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MonitorConfigError {
    #[error("name must be 1 to 63 characters: letters, digits, '.', '_' or '-'")]
    Name,
    #[error("the address must be a URL with a host, and without user, password, '?' or '#'")]
    Address,
    #[error(
        "Checkmk is reached at https://host/site, livestatus://host/site, \
         livestatus-plain://host or agent://host"
    )]
    Checkmk,
    #[error("Enterprise Manager is reached at https://host:port")]
    EnterpriseManager,
    #[error("this address needs a username and a credential_ref")]
    Account,
    #[error("credential_ref must be 1 to 64 uppercase letters, digits or '_'")]
    CredentialRef,
}

/// How a system is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// `https://host/site`: the REST API of Checkmk 2.0 or later.
    Rest,
    /// `livestatus://host/site`, or `livestatus-plain://host` without TLS.
    Livestatus,
    /// `agent://host`: the agent of one machine, without a Checkmk server.
    Agent,
    EnterpriseManager,
}

impl MonitorConfig {
    pub fn validate(&self) -> Result<(), MonitorConfigError> {
        self.parse().map(|_| ())
    }

    fn parse(&self) -> Result<(Way, Url), MonitorConfigError> {
        if !is_valid_target_name(&self.name) {
            return Err(MonitorConfigError::Name);
        }
        let url = Url::parse(self.address.trim()).map_err(|_| MonitorConfigError::Address)?;
        let plain = url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.host_str().is_some_and(|h| !h.is_empty())
            && self.address.len() <= 300;
        if !plain {
            return Err(MonitorConfigError::Address);
        }
        let way = match (self.kind, url.scheme()) {
            (MonitorKind::Checkmk, "http" | "https") if site(&url).is_some() => Way::Rest,
            (MonitorKind::Checkmk, "livestatus" | "livestatus-plain") => Way::Livestatus,
            (MonitorKind::Checkmk, "agent") => Way::Agent,
            (MonitorKind::Checkmk, _) => return Err(MonitorConfigError::Checkmk),
            (MonitorKind::EnterpriseManager, "http" | "https") => Way::EnterpriseManager,
            (MonitorKind::EnterpriseManager, _) => {
                return Err(MonitorConfigError::EnterpriseManager)
            }
        };
        if let Some(reference) = &self.credential_ref {
            if !is_valid_credential_ref(reference) {
                return Err(MonitorConfigError::CredentialRef);
            }
        }
        let user_ok = self.username.as_ref().is_some_and(|u| {
            (1..=200).contains(&u.len()) && !u.chars().any(|c| c.is_control() || c == ':')
        });
        let needs_account = matches!(way, Way::Rest | Way::EnterpriseManager);
        if needs_account && !(user_ok && self.credential_ref.is_some()) {
            return Err(MonitorConfigError::Account);
        }
        Ok((way, url))
    }
}

/// The Checkmk site, the first part of the path.
fn site(url: &Url) -> Option<&str> {
    url.path()
        .split('/')
        .find(|part| !part.is_empty())
        .filter(|s| {
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorProblem {
    /// Host or target.
    pub object: String,
    /// Service or incident. Empty when the object itself is down.
    pub check: String,
    pub severity: AlertSeverity,
    pub message: String,
    pub since: Option<Timestamp>,
    /// Acknowledged, suppressed or in a planned downtime over there.
    pub handled: bool,
}

/// What one reading found. A system that was never read is `Unknown`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorReading {
    pub state: TargetState,
    pub checked_at: Option<Timestamp>,
    pub error: Option<String>,
    pub way: Option<Way>,
    pub version: Option<String>,
    /// Hosts or targets watched by the system.
    pub objects: Option<usize>,
    pub objects_down: Option<usize>,
    pub problems: Vec<MonitorProblem>,
    /// There are more problems than the ones listed.
    pub truncated: bool,
    /// The connection is not encrypted.
    pub plain_text: bool,
}

impl MonitorReading {
    fn failed(state: TargetState, error: String) -> Self {
        Self {
            state,
            checked_at: (state != TargetState::Unknown).then(Timestamp::now),
            error: Some(short(&error)),
            ..Self::default()
        }
    }

    /// Worst first, and no more than [`MAX_PROBLEMS`].
    fn with_problems(mut self, mut problems: Vec<MonitorProblem>) -> Self {
        problems.sort_by(|a, b| {
            (a.handled, b.severity, &a.object, &a.check)
                .cmp(&(b.handled, a.severity, &b.object, &b.check))
        });
        self.truncated |= problems.len() > MAX_PROBLEMS;
        problems.truncate(MAX_PROBLEMS);
        for problem in &mut problems {
            for text in [
                &mut problem.object,
                &mut problem.check,
                &mut problem.message,
            ] {
                *text = short(text);
            }
        }
        self.problems = problems;
        self
    }
}

/// One line of bounded length, as these texts come from other machines.
fn short(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TEXT_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Reads one system. Never fails: what goes wrong becomes part of the reading.
pub async fn collect(config: &MonitorConfig) -> MonitorReading {
    let (way, url) = match config.parse() {
        Ok(parsed) => parsed,
        Err(e) => return MonitorReading::failed(TargetState::Unknown, e.to_string()),
    };
    let read = async {
        match way {
            Way::Rest => checkmk::rest(config, &url).await,
            Way::Livestatus => checkmk::livestatus(&url).await,
            Way::Agent => checkmk::agent(&url).await,
            Way::EnterpriseManager => enterprise_manager::read(config, &url).await,
        }
    };
    let outcome = tokio::time::timeout(CHECK_TIMEOUT, read)
        .await
        .unwrap_or_else(|_| {
            Err(Failure::Unreachable(format!(
                "no answer within {} seconds",
                CHECK_TIMEOUT.as_secs()
            )))
        });
    let mut reading = match outcome {
        Ok(reading) => MonitorReading {
            state: TargetState::Online,
            checked_at: Some(Timestamp::now()),
            ..reading
        },
        Err(Failure::NotRead(e)) => MonitorReading::failed(TargetState::Unknown, e),
        Err(Failure::Unreachable(e)) => MonitorReading::failed(TargetState::Offline, e),
    };
    reading.way = Some(way);
    reading.plain_text = matches!(url.scheme(), "http" | "livestatus-plain" | "agent");
    reading
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Something is missing on this server, so nothing was asked.
    NotRead(String),
    Unreachable(String),
}

impl Failure {
    #[must_use]
    pub fn into_text(self) -> String {
        match self {
            Self::NotRead(text) | Self::Unreachable(text) => text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Monitor {
    #[serde(flatten)]
    pub config: MonitorConfig,
    #[serde(flatten)]
    pub reading: MonitorReading,
}

#[derive(Default)]
pub struct MonitorRegistry {
    monitors: RwLock<BTreeMap<String, Monitor>>,
}

impl MonitorRegistry {
    fn write(&self) -> RwLockWriteGuard<'_, BTreeMap<String, Monitor>> {
        self.monitors.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds or replaces a system. A changed one starts unread.
    pub fn register(&self, config: MonitorConfig) -> Result<(), MonitorConfigError> {
        config.validate()?;
        self.write().insert(
            config.name.clone(),
            Monitor {
                config,
                reading: MonitorReading::default(),
            },
        );
        Ok(())
    }

    pub fn remove(&self, name: &str) -> bool {
        self.write().remove(name).is_some()
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<Monitor> {
        let monitors = self.monitors.read().unwrap_or_else(|e| e.into_inner());
        monitors.get(name).cloned()
    }

    #[must_use]
    pub fn list(&self) -> Vec<Monitor> {
        let monitors = self.monitors.read().unwrap_or_else(|e| e.into_inner());
        monitors.values().cloned().collect()
    }

    /// Ignored when the system was changed or removed while it was being read.
    pub fn apply_reading(&self, config: &MonitorConfig, reading: MonitorReading) -> bool {
        match self.write().get_mut(&config.name) {
            Some(monitor) if monitor.config == *config => {
                monitor.reading = reading;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(kind: MonitorKind, address: &str) -> MonitorConfig {
        MonitorConfig {
            name: "office".into(),
            kind,
            address: address.into(),
            username: Some("automation".into()),
            credential_ref: Some("OFFICE".into()),
        }
    }

    #[test]
    fn the_address_decides_how_checkmk_is_read() {
        let way = |address| config(MonitorKind::Checkmk, address).parse().map(|p| p.0);
        assert_eq!(way("https://mon.example.com/prod"), Ok(Way::Rest));
        assert_eq!(way("livestatus://192.0.2.1:6557/prod"), Ok(Way::Livestatus));
        assert_eq!(way("agent://db.example.com"), Ok(Way::Agent));
        for bad in [
            "https://mon.example.com",
            "https://mon.example.com/a%2Fb",
            "ftp://mon.example.com/prod",
            "file:///etc/passwd",
        ] {
            assert!(way(bad).is_err(), "{bad}");
        }
        for bad in [
            "https://me:pw@mon.example.com/prod",
            "https://mon.example.com/prod?x=1",
            "mon.example.com",
        ] {
            assert_eq!(way(bad), Err(MonitorConfigError::Address), "{bad}");
        }
    }

    #[test]
    fn a_web_api_needs_an_account_and_unknown_fields_are_refused() {
        let mut em = config(
            MonitorKind::EnterpriseManager,
            "https://em.example.com:7803/em",
        );
        assert_eq!(em.validate(), Ok(()));
        em.credential_ref = None;
        assert_eq!(em.validate(), Err(MonitorConfigError::Account));
        let with_password = serde_json::json!({
            "name": "x", "kind": "checkmk", "address": "agent://h", "password": "p"
        });
        assert!(serde_json::from_value::<MonitorConfig>(with_password).is_err());
    }

    #[test]
    fn the_worst_problems_are_kept() {
        let problem = |n: usize, severity, handled| MonitorProblem {
            object: format!("host-{n:03}"),
            check: "CPU\nload".into(),
            severity,
            message: String::new(),
            since: None,
            handled,
        };
        let mut problems: Vec<_> = (0..MAX_PROBLEMS)
            .map(|n| problem(n, AlertSeverity::Warning, false))
            .collect();
        problems.push(problem(900, AlertSeverity::Critical, true));
        problems.push(problem(901, AlertSeverity::Critical, false));
        let reading = MonitorReading::default().with_problems(problems);
        assert!(reading.truncated);
        assert_eq!(reading.problems.len(), MAX_PROBLEMS);
        assert_eq!(reading.problems[0].object, "host-901");
        assert_eq!(reading.problems[0].check, "CPU load");
        assert!(reading.problems.iter().all(|p| !p.handled));
    }
}
