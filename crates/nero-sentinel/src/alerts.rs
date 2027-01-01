//! Alert lifecycle: one alert per target and finding, from the first sighting to its end.
//!
//! Alerts come from the audit of a reading, and close on their own once the same check passes,
//! from a log signature, and close when the operator says so, or from another monitoring
//! system, and follow what it says. Census and best-practice
//! findings are advice, not events, and stay in the audit.

use crate::fleet::{ComplianceStatus, DatabaseComplianceReport, Finding, TargetState};
use crate::monitors::{MonitorProblem, MonitorReading};
use crate::watcher::{ForensicIncident, ForensicSeverity};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{RwLock, RwLockWriteGuard};
use thiserror::Error;
use uuid::Uuid;

/// Closed alerts kept in memory for the console; PostgreSQL keeps the rest.
pub const RECENT_RESOLVED: usize = 200;
/// Open log alerts kept at once, so a noisy caller cannot fill the memory.
const MAX_LOG_ALERTS: usize = 500;
const MAX_LINE_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Warning,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertStatus {
    Open,
    Acknowledged,
    Resolved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSource {
    Check,
    Log,
    /// A problem that another monitoring system reports.
    Monitor,
}

/// A message the operator has not received yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notice {
    Opened,
    Resolved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    pub id: String,
    pub target: String,
    pub source: AlertSource,
    pub code: String,
    pub severity: AlertSeverity,
    pub status: AlertStatus,
    pub value: Option<f64>,
    pub message: String,
    /// Log lines around the signature, with anything that looks like a secret removed.
    #[serde(default)]
    pub context: Vec<String>,
    pub occurrences: u64,
    pub opened_at: Timestamp,
    pub last_seen_at: Timestamp,
    pub acknowledged_at: Option<Timestamp>,
    pub resolved_at: Option<Timestamp>,
    pub pending_notice: Option<Notice>,
    /// The operator has been told about the opening, so the end is worth a message too.
    #[serde(default)]
    pub announced: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AlertError {
    #[error("alert '{0}' is not open")]
    NotOpen(String),
    #[error("this alert closes on its own when the check passes")]
    ClosesItself,
}

#[derive(Default)]
struct Book {
    /// Unresolved alerts by target and code.
    active: HashMap<(String, String), Alert>,
    resolved: VecDeque<Alert>,
    /// Latest version of each alert that PostgreSQL does not have yet.
    unsaved: HashMap<String, Alert>,
}

impl Book {
    fn changed(&mut self, alert: &Alert) {
        self.unsaved.insert(alert.id.clone(), alert.clone());
    }

    fn close(&mut self, key: &(String, String), now: Timestamp, tell: bool) {
        let Some(mut alert) = self.active.remove(key) else {
            return;
        };
        alert.status = AlertStatus::Resolved;
        alert.resolved_at = Some(now);
        // An opening nobody heard about needs no message about its end.
        alert.pending_notice = (tell && alert.announced).then_some(Notice::Resolved);
        self.changed(&alert);
        self.resolved.push_front(alert);
        self.resolved.truncate(RECENT_RESOLVED);
    }
}

#[derive(Default)]
pub struct AlertBook {
    book: RwLock<Book>,
}

impl AlertBook {
    fn write(&self) -> RwLockWriteGuard<'_, Book> {
        self.book.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Applies the audit of one check: opens what is new, refreshes what is still there, and
    /// closes what was measured again and is fine. A check that could not measure something
    /// says nothing about it, so its alert stays.
    pub fn reconcile(&self, report: &DatabaseComplianceReport, state: TargetState) {
        if state == TargetState::Unknown {
            return;
        }
        let pillars = [&report.performance, &report.capacity, &report.replication];
        let mut book = self.write();
        let now = Timestamp::now();

        let closed: Vec<(String, String)> = book
            .active
            .iter()
            .filter(|((target, code), alert)| {
                *target == report.database
                    && alert.source == AlertSource::Check
                    && !pillars.iter().any(|p| {
                        p.not_measured.contains(code) || p.issues.iter().any(|f| f.code == *code)
                    })
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in closed {
            book.close(&key, now, true);
        }
        for finding in pillars.iter().flat_map(|p| &p.issues) {
            see_finding(
                &mut book,
                &report.database,
                AlertSource::Check,
                finding,
                now,
            );
        }
    }

    /// Applies what another monitoring system reports. A problem that is handled over there
    /// opens nothing here, and acknowledges the alert it already has.
    pub fn reconcile_monitor(&self, monitor: &str, reading: &MonitorReading) {
        if reading.state == TargetState::Unknown {
            return;
        }
        let mut book = self.write();
        let now = Timestamp::now();
        let unreachable = (monitor.to_string(), "unreachable".to_string());
        if reading.state == TargetState::Offline {
            let finding = Finding {
                code: unreachable.1,
                status: ComplianceStatus::Critical,
                value: None,
                message: "Monitoring system is unreachable".to_string(),
            };
            see_finding(&mut book, monitor, AlertSource::Check, &finding, now);
            return;
        }
        book.close(&unreachable, now, true);
        let codes: HashSet<String> = reading.problems.iter().map(problem_code).collect();
        let ended: Vec<(String, String)> = book
            .active
            .iter()
            .filter(|((target, code), alert)| {
                target == monitor && alert.source == AlertSource::Monitor && !codes.contains(code)
            })
            .map(|(key, _)| key.clone())
            .collect();
        // What is missing from a shortened list may still be there.
        if !reading.truncated {
            for key in ended {
                book.close(&key, now, true);
            }
        }
        for problem in &reading.problems {
            let code = problem_code(problem);
            let key = (monitor.to_string(), code.clone());
            if problem.handled {
                if let Some(alert) = book.active.get_mut(&key) {
                    if alert.status == AlertStatus::Open {
                        acknowledge(alert, now);
                        let alert = alert.clone();
                        book.changed(&alert);
                    }
                }
                continue;
            }
            let status = match problem.severity {
                AlertSeverity::Critical => ComplianceStatus::Critical,
                AlertSeverity::Warning => ComplianceStatus::Warning,
            };
            let finding = Finding {
                code,
                status,
                value: None,
                message: redact_line(&problem.message),
            };
            see_finding(&mut book, monitor, AlertSource::Monitor, &finding, now);
        }
    }

    /// Records a log signature. Repeats of an open one only raise its count.
    pub fn record_incident(&self, incident: &ForensicIncident) {
        let mut book = self.write();
        let key = (incident.target.clone(), incident.matched_signature.clone());
        if let Some(alert) = book.active.get_mut(&key) {
            alert.occurrences += 1;
            alert.last_seen_at = incident.detected_at;
            let alert = alert.clone();
            book.changed(&alert);
            return;
        }
        let open_log_alerts = book
            .active
            .values()
            .filter(|a| a.source == AlertSource::Log)
            .count();
        if open_log_alerts >= MAX_LOG_ALERTS {
            return;
        }
        let severity = match incident.severity {
            ForensicSeverity::Critical => AlertSeverity::Critical,
            ForensicSeverity::Warning => AlertSeverity::Warning,
        };
        let mut alert = new_alert(
            &incident.target,
            AlertSource::Log,
            &incident.matched_signature,
            severity,
            incident.detected_at,
        );
        alert.message = redact_line(&incident.trigger_line);
        alert.context = incident
            .context_lines
            .iter()
            .map(|l| redact_line(l))
            .collect();
        book.changed(&alert);
        book.active.insert(key, alert);
    }

    /// The operator is on it: the alert stays open and sends no more messages.
    pub fn acknowledge(&self, id: &str) -> Result<Alert, AlertError> {
        let mut book = self.write();
        let alert = book
            .active
            .values_mut()
            .find(|a| a.id == id)
            .ok_or_else(|| AlertError::NotOpen(id.to_string()))?;
        if alert.status == AlertStatus::Open {
            acknowledge(alert, Timestamp::now());
        }
        let alert = alert.clone();
        book.changed(&alert);
        Ok(alert)
    }

    /// Closes a log alert. A failing check would reopen its own alert at once.
    pub fn resolve(&self, id: &str) -> Result<(), AlertError> {
        let mut book = self.write();
        let (key, source) = book
            .active
            .iter()
            .find(|(_, a)| a.id == id)
            .map(|(k, a)| (k.clone(), a.source))
            .ok_or_else(|| AlertError::NotOpen(id.to_string()))?;
        if source != AlertSource::Log {
            return Err(AlertError::ClosesItself);
        }
        book.close(&key, Timestamp::now(), false);
        Ok(())
    }

    /// Drops every alert of a target that was removed together with its history.
    pub fn forget_target(&self, target: &str) {
        let mut book = self.write();
        book.active.retain(|(t, _), _| t != target);
        book.resolved.retain(|a| a.target != target);
        book.unsaved.retain(|_, a| a.target != target);
    }

    /// Unresolved alerts, the worst and newest first.
    #[must_use]
    pub fn active(&self) -> Vec<Alert> {
        let book = self.book.read().unwrap_or_else(|e| e.into_inner());
        let mut alerts: Vec<Alert> = book.active.values().cloned().collect();
        alerts.sort_by_key(|a| std::cmp::Reverse((a.severity, a.opened_at)));
        alerts
    }

    /// Recently closed alerts, newest first.
    #[must_use]
    pub fn recent_resolved(&self) -> Vec<Alert> {
        let book = self.book.read().unwrap_or_else(|e| e.into_inner());
        book.resolved.iter().cloned().collect()
    }

    /// Puts stored alerts back at start. Resolved ones are expected newest first.
    pub fn restore(&self, alerts: Vec<Alert>) {
        let mut book = self.write();
        for alert in alerts {
            if alert.status == AlertStatus::Resolved {
                if book.resolved.len() < RECENT_RESOLVED {
                    book.resolved.push_back(alert);
                }
            } else {
                book.active
                    .insert((alert.target.clone(), alert.code.clone()), alert);
            }
        }
    }

    /// What PostgreSQL does not have yet. It stays listed until `mark_saved`, so a write that
    /// fails or is interrupted is tried again.
    #[must_use]
    pub fn unsaved(&self) -> Vec<Alert> {
        let book = self.book.read().unwrap_or_else(|e| e.into_inner());
        book.unsaved.values().cloned().collect()
    }

    /// A version that changed while it was written stays listed.
    pub fn mark_saved(&self, alert: &Alert) {
        let mut book = self.write();
        if book.unsaved.get(&alert.id) == Some(alert) {
            book.unsaved.remove(&alert.id);
        }
    }

    /// Alerts with a message to send, oldest first.
    #[must_use]
    pub fn pending_notices(&self) -> Vec<Alert> {
        let book = self.book.read().unwrap_or_else(|e| e.into_inner());
        let mut alerts: Vec<Alert> = book
            .active
            .values()
            .chain(&book.resolved)
            .filter(|a| a.pending_notice.is_some())
            .cloned()
            .collect();
        alerts.sort_by_key(|a| a.last_seen_at);
        alerts
    }

    /// Marks messages as delivered, as they were when they were read.
    pub fn mark_delivered(&self, delivered: &[Alert]) {
        let mut guard = self.write();
        let book = &mut *guard;
        for sent in delivered {
            let current = book
                .active
                .values_mut()
                .chain(book.resolved.iter_mut())
                .find(|a| a.id == sent.id);
            let Some(alert) = current else { continue };
            if sent.pending_notice == Some(Notice::Opened) {
                alert.announced = true;
                // It ended while the message about its opening was on its way.
                if alert.status == AlertStatus::Resolved {
                    alert.pending_notice = Some(Notice::Resolved);
                }
            }
            if alert.pending_notice == sent.pending_notice {
                alert.pending_notice = None;
            }
            book.unsaved.insert(alert.id.clone(), alert.clone());
        }
    }
}

/// The object and its check, which is how the operator finds the problem in the other system.
fn problem_code(problem: &MonitorProblem) -> String {
    if problem.check.is_empty() {
        problem.object.clone()
    } else {
        format!("{} · {}", problem.object, problem.check)
    }
}

fn acknowledge(alert: &mut Alert, now: Timestamp) {
    alert.status = AlertStatus::Acknowledged;
    alert.acknowledged_at = Some(now);
    alert.pending_notice = None;
}

fn see_finding(
    book: &mut Book,
    target: &str,
    source: AlertSource,
    finding: &Finding,
    now: Timestamp,
) {
    let severity = match finding.status {
        ComplianceStatus::Critical => AlertSeverity::Critical,
        _ => AlertSeverity::Warning,
    };
    let key = (target.to_string(), finding.code.clone());
    let mut alert = book.active.remove(&key).unwrap_or_else(|| Alert {
        occurrences: 0,
        ..new_alert(target, source, &finding.code, severity, now)
    });
    if severity > alert.severity {
        // Worse than what the operator was told or acknowledged: start over.
        alert.status = AlertStatus::Open;
        alert.acknowledged_at = None;
        alert.pending_notice = Some(Notice::Opened);
    }
    alert.severity = severity;
    alert.value = finding.value;
    alert.message.clone_from(&finding.message);
    alert.occurrences += 1;
    alert.last_seen_at = now;
    book.changed(&alert);
    book.active.insert(key, alert);
}

fn new_alert(
    target: &str,
    source: AlertSource,
    code: &str,
    severity: AlertSeverity,
    now: Timestamp,
) -> Alert {
    Alert {
        id: Uuid::new_v4().to_string(),
        target: target.to_string(),
        source,
        code: code.to_string(),
        severity,
        status: AlertStatus::Open,
        value: None,
        message: String::new(),
        context: Vec::new(),
        occurrences: 1,
        opened_at: now,
        last_seen_at: now,
        acknowledged_at: None,
        resolved_at: None,
        // Warnings wait for the daily report.
        pending_notice: (severity == AlertSeverity::Critical).then_some(Notice::Opened),
        announced: false,
    }
}

/// Cuts a log line at the first word that usually introduces a secret.
#[must_use]
pub fn redact_line(line: &str) -> String {
    const MARKERS: &[&str] = &[
        "password",
        "passwd",
        "pwd=",
        "identified by",
        "secret",
        "token",
        "bearer ",
        "authorization",
        "api_key",
        "apikey",
        "private key",
    ];
    // ASCII lowering keeps byte positions, so the cut falls on a character boundary.
    let lower = line.to_ascii_lowercase();
    let mut cut = MARKERS
        .iter()
        .filter_map(|m| lower.find(m).map(|at| at + m.len()))
        .min();
    // Credentials inside a URL: scheme://user:password@host
    if let Some(scheme) = lower.find("://") {
        if lower[scheme..].contains('@') {
            cut = Some(cut.map_or(scheme + 3, |c| c.min(scheme + 3)));
        }
    }
    let kept: String = line[..cut.unwrap_or(line.len())]
        .chars()
        .take(MAX_LINE_CHARS)
        .collect();
    if cut.is_some() {
        format!("{kept} [redacted]")
    } else {
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::{
        audit_database_5_pillars, DatabaseAsset, DbEngine, ReplicationMode, TargetConfig,
        TargetReading, TlsMode,
    };
    use crate::watcher::LogForensicsWatcher;

    fn check(book: &AlertBook, reading: TargetReading) {
        let asset = DatabaseAsset {
            config: TargetConfig {
                name: "orders".to_string(),
                engine: DbEngine::Postgresql,
                host: "127.0.0.1".to_string(),
                port: 5432,
                environment: "lab".to_string(),
                database: None,
                username: Some("m".to_string()),
                credential_ref: None,
                tls: TlsMode::Disable,
                change_username: None,
                change_credential_ref: None,
                gateway_ref: None,
                owner_contact: None,
            },
            reading,
        };
        book.reconcile(&audit_database_5_pillars(&asset), asset.reading.state);
    }

    fn online(connections: f64) -> TargetReading {
        TargetReading {
            state: TargetState::Online,
            connections_used_percent: Some(connections),
            replication_mode: Some(ReplicationMode::PgStreaming),
            replication_up: Some(true),
            ..TargetReading::default()
        }
    }

    fn codes(alerts: &[Alert]) -> Vec<&str> {
        alerts.iter().map(|a| a.code.as_str()).collect()
    }

    #[test]
    fn one_alert_per_finding_from_opening_to_its_own_end() {
        let book = AlertBook::default();
        check(&book, online(50.0));
        // "No owner" is advice, not an event.
        assert!(book.active().is_empty());

        check(&book, online(85.0));
        check(&book, online(86.0));
        let warning = book.active();
        assert_eq!(codes(&warning), ["connections"]);
        assert_eq!((warning[0].occurrences, warning[0].value), (2, Some(86.0)));
        assert!(
            book.pending_notices().is_empty(),
            "warnings wait for the report"
        );

        book.acknowledge(&warning[0].id).expect("open alert");
        check(&book, online(96.0));
        let worse = &book.active()[0];
        assert_eq!(worse.id, warning[0].id);
        assert_eq!(worse.status, AlertStatus::Open, "getting worse reopens it");
        assert_eq!(codes(&book.pending_notices()), ["connections"]);

        book.mark_delivered(&book.pending_notices());
        assert!(book.pending_notices().is_empty());
        check(&book, online(40.0));
        assert!(book.active().is_empty());
        assert_eq!(
            book.pending_notices()[0].pending_notice,
            Some(Notice::Resolved)
        );
    }

    #[test]
    fn an_unmeasured_check_never_closes_an_alert() {
        let book = AlertBook::default();
        let mut replica_down = online(96.0);
        replica_down.replication_up = Some(false);
        check(&book, replica_down);
        assert_eq!(book.active().len(), 2);

        check(&book, TargetReading::offline("connection refused"));
        let mut open = codes(&book.active())
            .iter()
            .map(|c| c.to_string())
            .collect::<Vec<_>>();
        open.sort();
        assert_eq!(open, ["connections", "replication_down", "unreachable"]);

        check(&book, TargetReading::not_checked("secret is missing"));
        assert_eq!(book.active().len(), 3);

        check(&book, online(10.0));
        assert!(book.active().is_empty());
    }

    #[test]
    fn a_short_fault_nobody_heard_about_stays_silent() {
        let book = AlertBook::default();
        check(&book, TargetReading::offline("x"));
        let on_its_way = book.pending_notices();
        check(&book, online(10.0));
        assert!(book.pending_notices().is_empty());
        // Had the first message left just before, the end must follow it.
        book.mark_delivered(&on_its_way);
        assert_eq!(
            book.pending_notices()[0].pending_notice,
            Some(Notice::Resolved)
        );
        book.mark_delivered(&book.pending_notices());
        assert!(book.pending_notices().is_empty());
    }

    #[test]
    fn log_alerts_count_repeats_and_close_by_hand() {
        let book = AlertBook::default();
        let watcher = LogForensicsWatcher::new(100, 0);
        let line = "ORA-04031: unable to allocate shared memory".to_string();
        for incident in watcher.ingest_lines("orders", &[line.clone(), line]) {
            book.record_incident(&incident);
        }
        let alert = book.active().remove(0);
        assert_eq!((alert.source, alert.occurrences), (AlertSource::Log, 2));
        check(&book, online(10.0));
        assert_eq!(
            book.active().len(),
            1,
            "a good check says nothing about the log"
        );
        book.resolve(&alert.id).expect("log alert");
        assert!(book.active().is_empty());
        assert_eq!(
            book.resolve(&alert.id),
            Err(AlertError::NotOpen(alert.id.clone()))
        );

        check(&book, TargetReading::offline("x"));
        assert_eq!(
            book.resolve(&book.active()[0].id),
            Err(AlertError::ClosesItself)
        );

        book.forget_target("orders");
        assert!(book.active().is_empty() && book.recent_resolved().is_empty());
        assert!(book.unsaved().is_empty());
    }

    #[test]
    fn what_was_not_saved_is_offered_again_in_its_latest_version() {
        let book = AlertBook::default();
        check(&book, online(85.0));
        let first = book.unsaved().remove(0);
        check(&book, online(87.0));
        book.mark_saved(&first);
        let latest = book.unsaved().remove(0);
        assert_eq!(latest.value, Some(87.0));
        book.mark_saved(&latest);
        assert!(book.unsaved().is_empty());

        let restarted = AlertBook::default();
        restarted.restore(book.active());
        check(&restarted, online(88.0));
        assert_eq!(restarted.active()[0].id, first.id);
    }

    #[test]
    fn log_lines_lose_their_secrets() {
        for (line, gone) in [
            ("ALTER USER app IDENTIFIED BY hunter2", "hunter2"),
            ("FATAL: conn=postgres://app:hunter2@db/x", "hunter2"),
            ("perché Password = hunter2", "hunter2"),
        ] {
            let kept = redact_line(line);
            assert!(!kept.contains(gone), "{kept}");
            assert!(kept.ends_with("[redacted]"));
        }
        assert_eq!(redact_line("PANIC: disk full"), "PANIC: disk full");
    }

    #[test]
    fn another_monitoring_system_opens_acknowledges_and_closes_its_alerts() {
        let book = AlertBook::default();
        let problem = |check: &str, severity, handled| MonitorProblem {
            object: "db-01".into(),
            check: check.into(),
            severity,
            message: "login with password=abc failed".into(),
            since: None,
            handled,
        };
        let online = |problems: Vec<MonitorProblem>| MonitorReading {
            state: TargetState::Online,
            problems,
            ..MonitorReading::default()
        };
        let disk = |handled| problem("Filesystem /", AlertSeverity::Critical, handled);
        let known = problem("Backup", AlertSeverity::Critical, true);

        book.reconcile_monitor("office", &online(vec![disk(false), known.clone()]));
        let active = book.active();
        assert_eq!(
            active.len(),
            1,
            "a problem handled over there opens nothing"
        );
        assert_eq!(active[0].code, "db-01 · Filesystem /");
        assert_eq!(active[0].pending_notice, Some(Notice::Opened));
        assert!(!active[0].message.contains("abc"));
        assert_eq!(book.resolve(&active[0].id), Err(AlertError::ClosesItself));

        book.reconcile_monitor("office", &online(vec![disk(true), known]));
        assert_eq!(book.active()[0].status, AlertStatus::Acknowledged);
        assert!(book.pending_notices().is_empty());

        let offline = MonitorReading {
            state: TargetState::Offline,
            ..MonitorReading::default()
        };
        book.reconcile_monitor("office", &offline);
        assert_eq!(book.active().len(), 2, "silence does not close an alert");

        let shortened = MonitorReading {
            truncated: true,
            ..online(Vec::new())
        };
        book.reconcile_monitor("office", &shortened);
        assert_eq!(book.active().len(), 1, "only the missing answer is over");
        book.reconcile_monitor("office", &online(Vec::new()));
        assert!(book.active().is_empty());
    }
}
