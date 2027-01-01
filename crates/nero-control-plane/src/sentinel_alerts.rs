//! Sentinel alerts: the API for the operator, Telegram messages and the daily report.
//!
//! Only names of targets, findings and owners leave the server. Hosts and log lines stay in
//! the console.

use crate::sentinel_inventory::{require_admin, ApiError};
use crate::NeroControlPlane;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use jiff::{civil::Time, tz::TimeZone, Timestamp, ToSpan, Zoned};
use nero_sentinel::{
    alerts::{Alert, AlertError, AlertSeverity, AlertSource, Notice, RECENT_RESOLVED},
    fleet::{is_valid_target_name, TargetState},
    watcher::ForensicIncident,
};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::sync::{Arc, RwLock};
use std::time::Duration;

const TICK: Duration = Duration::from_secs(10);
const REPORT_DELAY: Duration = Duration::from_secs(60);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const MAX_RETRY: Duration = Duration::from_secs(900);
/// Keeps a message well under Telegram's limit of 4096 characters.
const MAX_LINES: usize = 20;
const MAX_LINE_CHARS: usize = 180;
const MAX_LOG_LINES: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    En,
    It,
}

impl Lang {
    fn pick(self, en: &'static str, it: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::It => it,
        }
    }
}

/// Findings that open alerts, in the words of the console.
const LABELS: &[(&str, &str, &str)] = &[
    ("unreachable", "Unreachable", "Non raggiungibile"),
    (
        "blocked_sessions",
        "{} sessions waiting on a lock",
        "{} sessioni in attesa di un lock",
    ),
    (
        "idle_in_transaction",
        "Transaction idle for {} s",
        "Transazione inattiva da {} s",
    ),
    ("storage", "Storage at {}%", "Spazio al {}%"),
    ("tablespace", "Tablespace at {}%", "Tablespace al {}%"),
    ("connections", "Connections at {}%", "Connessioni al {}%"),
    (
        "wraparound",
        "Transaction IDs at {}%",
        "ID di transazione al {}%",
    ),
    ("replication_down", "Replication down", "Replica interrotta"),
    (
        "replication_lag",
        "Replication lag {} s",
        "Ritardo di replica {} s",
    ),
    (
        "archiving_failing",
        "Log archiving failing",
        "Archiviazione dei log non riuscita",
    ),
];

fn describe(alert: &Alert, lang: Lang) -> String {
    if alert.source == AlertSource::Log {
        return format!("{} {}", alert.code, lang.pick("in the log", "nel log"));
    }
    // The text of the other system stays in the console: it can name addresses and paths.
    if alert.source == AlertSource::Monitor {
        return alert.code.clone();
    }
    let Some((_, en, it)) = LABELS.iter().find(|(code, ..)| *code == alert.code) else {
        return alert.message.clone();
    };
    let value = alert.value.map(|v| format!("{v:.0}")).unwrap_or_default();
    lang.pick(en, it).replace("{}", &value)
}

fn severity_word(severity: AlertSeverity, lang: Lang) -> &'static str {
    match severity {
        AlertSeverity::Critical => lang.pick("Critical", "Critico"),
        AlertSeverity::Warning => lang.pick("Warning", "Attenzione"),
    }
}

/// One line of a message, without line breaks that would let a name imitate another line.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_LINE_CHARS)
        .collect()
}

/// `HH:MM` and an IANA time zone, such as `08:00 Europe/Rome`.
#[derive(Debug, Clone)]
struct ReportSchedule {
    at: Time,
    zone: TimeZone,
}

impl ReportSchedule {
    fn parse(text: &str) -> Result<Self, String> {
        let (at, zone) = text.trim().split_once(' ').unwrap_or((text.trim(), "UTC"));
        Ok(Self {
            at: Time::strptime("%H:%M", at).map_err(|e| format!("'{at}': {e}"))?,
            zone: TimeZone::get(zone.trim()).map_err(|e| format!("'{zone}': {e}"))?,
        })
    }

    /// The day whose report is due, if its hour has come.
    fn due_day(&self, now: Timestamp) -> Option<String> {
        let local = now.to_zoned(self.zone.clone());
        (local.time() >= self.at).then(|| local.date().to_string())
    }
}

struct Telegram {
    http: reqwest::Client,
    /// Holds the bot token: never log it.
    url: String,
    chat_id: String,
}

impl Telegram {
    fn new(api: &str, token: &str, chat_id: &str) -> Result<Self, String> {
        // The token becomes part of the address.
        if token.is_empty()
            || !token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-'))
        {
            return Err("the Telegram bot token is not valid".to_string());
        }
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|e| format!("HTTP client: {e}"))?,
            url: format!("{}/bot{token}/sendMessage", api.trim_end_matches('/')),
            chat_id: chat_id.to_string(),
        })
    }

    async fn send(&self, text: &str) -> Result<(), String> {
        // No parse_mode: names are shown as they are and never read as markup.
        let response = self
            .http
            .post(&self.url)
            .json(&serde_json::json!({
                "chat_id": self.chat_id,
                "text": text,
                "link_preview_options": { "is_disabled": true },
            }))
            .send()
            .await
            .map_err(|e| format!("Telegram: {}", e.without_url()))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let reason = response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|body| body["description"].as_str().map(one_line))
            .unwrap_or_default();
        Err(format!("Telegram answered {status} {reason}"))
    }
}

/// How the operator is told, and whether it worked.
pub(crate) struct Notices {
    telegram: Option<Telegram>,
    report: Option<ReportSchedule>,
    lang: Lang,
    last_error: RwLock<Option<String>>,
    /// Last day whose report was sent.
    reported: RwLock<Option<String>>,
}

impl Notices {
    /// `NERO_TELEGRAM_BOT_TOKEN` or `NERO_TELEGRAM_BOT_TOKEN_FILE`, `NERO_TELEGRAM_CHAT_ID`,
    /// `NERO_SENTINEL_REPORT_AT` and `NERO_NOTIFY_LANG` (`en` or `it`).
    pub(crate) fn from_env() -> Self {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let mut problem = None;
        let token = read("NERO_TELEGRAM_BOT_TOKEN").or_else(|| {
            let path = read("NERO_TELEGRAM_BOT_TOKEN_FILE")?;
            match std::fs::read_to_string(&path) {
                Ok(token) => Some(token.trim().to_string()),
                Err(e) => {
                    problem = Some(format!("the Telegram bot token file: {e}"));
                    None
                }
            }
        });
        let telegram = match (token, read("NERO_TELEGRAM_CHAT_ID")) {
            (Some(token), Some(chat)) => {
                let api = read("NERO_TELEGRAM_API_URL")
                    .unwrap_or_else(|| "https://api.telegram.org".to_string());
                Telegram::new(&api, &token, &chat)
                    .map_err(|e| problem = Some(e))
                    .ok()
            }
            (Some(_), None) => {
                problem = Some("NERO_TELEGRAM_CHAT_ID is not set".to_string());
                None
            }
            _ => None,
        };
        let report = read("NERO_SENTINEL_REPORT_AT").and_then(|text| {
            ReportSchedule::parse(&text)
                .map_err(|e| problem = Some(format!("NERO_SENTINEL_REPORT_AT {e}")))
                .ok()
        });
        if let Some(problem) = &problem {
            eprintln!("[sentinel] notifications: {problem}");
        }
        Self {
            telegram,
            report,
            lang: if read("NERO_NOTIFY_LANG").as_deref() == Some("it") {
                Lang::It
            } else {
                Lang::En
            },
            last_error: RwLock::new(problem),
            reported: RwLock::new(None),
        }
    }

    async fn send(&self, text: &str) -> Result<(), String> {
        let Some(telegram) = &self.telegram else {
            return Err("Telegram is not configured".to_string());
        };
        let sent = telegram.send(text).await;
        *self.last_error.write().unwrap_or_else(|e| e.into_inner()) = sent.clone().err();
        sent
    }
}

/// Growing pauses after a failure.
struct Retry {
    at: tokio::time::Instant,
    wait: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            at: tokio::time::Instant::now(),
            wait: FIRST_RETRY,
        }
    }
}

impl Retry {
    fn is_due(&self) -> bool {
        tokio::time::Instant::now() >= self.at
    }

    fn note(&mut self, what: &str, outcome: Result<(), String>) {
        let Err(e) = outcome else {
            self.wait = FIRST_RETRY;
            return;
        };
        eprintln!(
            "[sentinel] {what} not sent, next try in {:?}: {e}",
            self.wait
        );
        self.at = tokio::time::Instant::now() + self.wait;
        self.wait = (self.wait * 2).min(MAX_RETRY);
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct WatchLogReq {
    target: String,
    lines: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct AlertList {
    active: Vec<Alert>,
    resolved: Vec<Alert>,
    notifications: NotificationStatus,
}

#[derive(Debug, Serialize)]
struct NotificationStatus {
    telegram: bool,
    daily_report: bool,
    last_error: Option<String>,
}

/// Reads log lines for known signatures. Needs the admin token, as a match can reach the
/// operator's phone.
pub(crate) async fn watch_log(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<WatchLogReq>,
) -> Result<Json<Vec<ForensicIncident>>, ApiError> {
    require_admin(&st, &headers)?;
    if !is_valid_target_name(&req.target) || req.lines.len() > MAX_LOG_LINES {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("a valid target name and at most {MAX_LOG_LINES} lines are required"),
        ));
    }
    let incidents = st.sentinel.watch_logs(&req.target, &req.lines);
    if !incidents.is_empty() {
        st.save_alerts().await;
    }
    Ok(Json(incidents))
}

pub(crate) async fn list_alerts(State(st): State<Arc<NeroControlPlane>>) -> Json<AlertList> {
    let last_error = st
        .notices
        .last_error
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    Json(AlertList {
        active: st.sentinel.alerts.active(),
        resolved: st.sentinel.alerts.recent_resolved(),
        notifications: NotificationStatus {
            telegram: st.notices.telegram.is_some(),
            daily_report: st.notices.telegram.is_some() && st.notices.report.is_some(),
            last_error,
        },
    })
}

fn refused(error: AlertError) -> ApiError {
    let status = match error {
        AlertError::NotOpen(_) => StatusCode::NOT_FOUND,
        AlertError::ClosesItself => StatusCode::CONFLICT,
    };
    (status, error.to_string())
}

pub(crate) async fn acknowledge_alert(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    require_admin(&st, &headers)?;
    st.acknowledge(&id).await.map(Json)
}

pub(crate) async fn resolve_alert(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&st, &headers)?;
    st.resolve(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn test_notification(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    require_admin(&st, &headers)?;
    let text = st.notices.lang.pick(
        "NERO: notifications work.",
        "NERO: le notifiche funzionano.",
    );
    match st.notices.send(text).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(e) if st.notices.telegram.is_none() => Err((StatusCode::CONFLICT, e)),
        Err(e) => Err((StatusCode::BAD_GATEWAY, e)),
    }
}

impl NeroControlPlane {
    pub(crate) async fn acknowledge(&self, id: &str) -> Result<Alert, ApiError> {
        let alert = self.sentinel.alerts.acknowledge(id).map_err(refused)?;
        self.save_alerts().await;
        Ok(alert)
    }

    pub(crate) async fn resolve(&self, id: &str) -> Result<(), ApiError> {
        self.sentinel.alerts.resolve(id).map_err(refused)?;
        self.save_alerts().await;
        Ok(())
    }

    /// Writes changed alerts to PostgreSQL. What fails is tried again at the next round.
    pub(crate) async fn save_alerts(&self) {
        // Shared with the removal of a target, so a removed alert is not written again.
        let _changes = self.inventory_lock.lock().await;
        for alert in self.sentinel.alerts.unsaved() {
            let saved = self.pg.save_sentinel_alert(&alert).await;
            if self.pg.record_write("sentinel.save_alert", saved).is_err() {
                break;
            }
            self.sentinel.alerts.mark_saved(&alert);
        }
    }

    /// Sends the waiting messages, grouped in one.
    async fn deliver_notices(&self) -> Result<(), String> {
        let mut waiting = self.sentinel.alerts.pending_notices();
        waiting.truncate(MAX_LINES);
        if waiting.is_empty() || self.notices.telegram.is_none() {
            return Ok(());
        }
        let lang = self.notices.lang;
        let lines: Vec<String> = waiting
            .iter()
            .map(|alert| {
                let state = match alert.pending_notice {
                    Some(Notice::Resolved) => lang.pick("Resolved", "Risolto"),
                    _ => severity_word(alert.severity, lang),
                };
                let owner = self
                    .sentinel
                    .fleet
                    .get(&alert.target)
                    .and_then(|asset| asset.config.owner_contact)
                    .map(|owner| format!(" ({owner})"))
                    .unwrap_or_default();
                one_line(&format!(
                    "{state} · {}: {}{owner}",
                    alert.target,
                    describe(alert, lang)
                ))
            })
            .collect();
        self.notices.send(&lines.join("\n")).await?;
        self.sentinel.alerts.mark_delivered(&waiting);
        Ok(())
    }

    /// Sends the report of the day once, at its hour or as soon as the server is back.
    async fn deliver_report(&self, now: Timestamp) -> Result<(), String> {
        let Some(schedule) = &self.notices.report else {
            return Ok(());
        };
        let Some(day) = schedule.due_day(now) else {
            return Ok(());
        };
        let done = || {
            *self
                .notices
                .reported
                .write()
                .unwrap_or_else(|e| e.into_inner()) = Some(day.clone());
        };
        let known = self
            .notices
            .reported
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            == Some(&day);
        if known || self.notices.telegram.is_none() {
            return Ok(());
        }
        if self.pg.sentinel_report_sent(&day).await? {
            done();
            return Ok(());
        }
        let body = self.daily_report(&now.to_zoned(schedule.zone.clone()));
        self.notices.send(&body).await?;
        done();
        let saved = self.pg.insert_sentinel_report(&day, &body).await;
        let _ = self.pg.record_write("sentinel.insert_report", saved);
        Ok(())
    }

    fn daily_report(&self, now: &Zoned) -> String {
        let lang = self.notices.lang;
        let assets = self.sentinel.fleet.list();
        let count = |state| assets.iter().filter(|a| a.reading.state == state).count();
        let active = self.sentinel.alerts.active();
        let yesterday = now.timestamp() - 24.hours();
        let new = active.iter().filter(|a| a.opened_at >= yesterday).count();
        let resolved = self.sentinel.alerts.recent_resolved();
        let closed = resolved
            .iter()
            .filter(|a| a.resolved_at.is_some_and(|t| t >= yesterday))
            .count();
        let more = if closed == RECENT_RESOLVED { "+" } else { "" };

        let mut text = format!(
            "{} {}\n{}: {} online, {} offline, {} {}\n{}: {} ({new} {})\n{}: {closed}{more}",
            lang.pick("NERO daily report", "Rapporto giornaliero NERO"),
            now.date(),
            lang.pick("Databases", "Database"),
            count(TargetState::Online),
            count(TargetState::Offline),
            count(TargetState::Unknown),
            lang.pick("not checked", "non verificati"),
            lang.pick("Open alerts", "Avvisi aperti"),
            active.len(),
            lang.pick("in the last day", "nell’ultimo giorno"),
            lang.pick("Resolved in the last day", "Risolti nell’ultimo giorno"),
        );
        for alert in active.iter().take(MAX_LINES) {
            let line = format!(
                "{} · {}: {}",
                severity_word(alert.severity, lang),
                alert.target,
                describe(alert, lang)
            );
            let _ = write!(text, "\n{}", one_line(&line));
        }
        if active.len() > MAX_LINES {
            let _ = write!(text, "\n+{}", active.len() - MAX_LINES);
        }
        text
    }

    /// Saves alerts and tells the operator. Messages wait while the kill switch is on.
    pub fn spawn_sentinel_notifier(cp: Arc<Self>) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(TICK);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // Apart, so that a report that cannot be sent never delays an alert.
            let (mut alerts, mut report) = (Retry::default(), Retry::default());
            // After a restart nothing is checked yet, and the report would say so.
            report.at += REPORT_DELAY;
            loop {
                ticker.tick().await;
                cp.save_alerts().await;
                if cp.gateway.kill_switch_enabled() {
                    continue;
                }
                if alerts.is_due() {
                    alerts.note("alerts", cp.deliver_notices().await);
                }
                if report.is_due() {
                    report.note("daily report", cp.deliver_report(Timestamp::now()).await);
                }
            }
        });
    }

    pub(crate) fn sentinel_alert_metrics(&self) -> String {
        let active = self.sentinel.alerts.active();
        let plain = |text: &str| text.replace(['"', '\\', '\n'], " ");
        let list: String = active
            .iter()
            .map(|a| {
                let severity = match a.severity {
                    AlertSeverity::Critical => "critical",
                    AlertSeverity::Warning => "warning",
                };
                let (target, code) = (plain(&a.target), plain(&a.code));
                format!(
                    "nero_sentinel_alert{{target=\"{target}\",code=\"{code}\",severity=\"{severity}\"}} {}\n",
                    a.opened_at.as_second()
                )
            })
            .collect();
        let count = |severity| active.iter().filter(|a| a.severity == severity).count();
        format!(
            "# HELP nero_sentinel_alerts_active Alerts not resolved yet.\n\
             # TYPE nero_sentinel_alerts_active gauge\n\
             nero_sentinel_alerts_active{{severity=\"critical\"}} {}\n\
             nero_sentinel_alerts_active{{severity=\"warning\"}} {}\n\
             # HELP nero_sentinel_notices_waiting Messages to the operator not delivered yet.\n\
             # TYPE nero_sentinel_notices_waiting gauge\n\
             nero_sentinel_notices_waiting {}\n\
             # HELP nero_sentinel_alert An alert not resolved yet, with the time it opened.\n\
             # TYPE nero_sentinel_alert gauge\n{list}",
            count(AlertSeverity::Critical),
            count(AlertSeverity::Warning),
            self.sentinel.alerts.pending_notices().len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuResourceManager, ModelRouter, ToolGateway, MISSION_CONTROL_HTML};
    use axum::{routing::post, Router};
    use nero_sentinel::fleet::{audit_database_5_pillars, TargetConfig, TargetReading};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct FakeTelegram {
        down: AtomicBool,
        texts: RwLock<Vec<String>>,
    }

    async fn receive(
        State(fake): State<Arc<FakeTelegram>>,
        Json(body): Json<serde_json::Value>,
    ) -> (StatusCode, Json<serde_json::Value>) {
        if fake.down.load(Ordering::Relaxed) || body["chat_id"] != "42" {
            let error = serde_json::json!({"ok": false, "description": "Bad Request"});
            return (StatusCode::BAD_REQUEST, Json(error));
        }
        fake.texts
            .write()
            .expect("lock")
            .push(body["text"].as_str().expect("text").to_string());
        (StatusCode::OK, Json(serde_json::json!({"ok": true})))
    }

    async fn plane(report: Option<&str>) -> (NeroControlPlane, Arc<FakeTelegram>) {
        let fake = Arc::new(FakeTelegram::default());
        let app = Router::new()
            .route("/bot1:abc/sendMessage", post(receive))
            .with_state(Arc::clone(&fake));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let api = format!("http://{}", listener.local_addr().expect("address"));
        tokio::spawn(async move { axum::serve(listener, app).await });
        let mut cp = NeroControlPlane::new(
            Arc::new(ToolGateway::new().with_admin_token("secret")),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(ModelRouter::from_env()),
        );
        cp.notices = Notices {
            telegram: Some(Telegram::new(&api, "1:abc", "42").expect("token")),
            report: report.map(|r| ReportSchedule::parse(r).expect("schedule")),
            lang: Lang::It,
            last_error: RwLock::new(None),
            reported: RwLock::new(None),
        };
        (cp, fake)
    }

    fn check(cp: &NeroControlPlane, reading: TargetReading) {
        let config: TargetConfig = serde_json::from_value(serde_json::json!({
            "name": "orders", "engine": "postgresql", "host": "db.example.com", "port": 5432,
            "environment": "lab", "username": "m", "owner_contact": "DBA team"
        }))
        .expect("target");
        cp.sentinel.fleet.register(config.clone()).expect("valid");
        assert!(cp.sentinel.fleet.apply_reading(&config, reading));
        let asset = cp.sentinel.fleet.get("orders").expect("registered");
        cp.sentinel
            .alerts
            .reconcile(&audit_database_5_pillars(&asset), asset.reading.state);
    }

    fn online(connections: f64) -> TargetReading {
        TargetReading {
            state: TargetState::Online,
            connections_used_percent: Some(connections),
            ..TargetReading::default()
        }
    }

    #[tokio::test]
    async fn a_message_is_sent_once_and_survives_a_telegram_outage() {
        let (cp, fake) = plane(None).await;
        check(
            &cp,
            TargetReading::offline("connection refused by db.example.com"),
        );
        fake.down.store(true, Ordering::Relaxed);
        let error = cp.deliver_notices().await.expect_err("down");
        assert!(
            error.contains("Bad Request") && !error.contains("1:abc"),
            "{error}"
        );

        fake.down.store(false, Ordering::Relaxed);
        cp.deliver_notices().await.expect("sent");
        cp.deliver_notices().await.expect("nothing to send");
        check(&cp, online(10.0));
        cp.deliver_notices().await.expect("sent");
        assert_eq!(
            *fake.texts.read().expect("lock"),
            [
                "Critico · orders: Non raggiungibile (DBA team)",
                "Risolto · orders: Non raggiungibile (DBA team)"
            ]
        );
    }

    #[tokio::test]
    async fn an_unreachable_telegram_does_not_reveal_the_token() {
        let telegram = Telegram::new("http://127.0.0.1:1", "1:abc", "42").expect("token");
        let error = telegram.send("x").await.expect_err("closed port");
        assert!(!error.contains("1:abc"), "{error}");
        assert!(Telegram::new("http://127.0.0.1:1", "1:abc/../x", "42").is_err());
    }

    #[tokio::test]
    async fn the_report_goes_out_once_a_day_at_local_time() {
        let (cp, fake) = plane(Some("08:00 Europe/Rome")).await;
        check(&cp, online(85.0));
        let at = |t: &str| t.parse::<Timestamp>().expect("time");
        cp.deliver_report(at("2027-07-01T05:59:00Z"))
            .await
            .expect("early");
        assert!(fake.texts.read().expect("lock").is_empty());
        for time in [
            "2027-07-01T06:00:00Z",
            "2027-07-01T20:00:00Z",
            "2027-07-02T06:10:00Z",
        ] {
            cp.deliver_report(at(time)).await.expect("report");
        }
        let texts = fake.texts.read().expect("lock");
        assert_eq!(texts.len(), 2);
        assert!(texts[0].starts_with(
            "Rapporto giornaliero NERO 2027-07-01\n\
             Database: 1 online, 0 offline, 0 non verificati\nAvvisi aperti: 1 ("
        ));
        assert!(texts[0].ends_with("Attenzione · orders: Connessioni al 85%"));
    }

    #[tokio::test]
    async fn alerts_reach_the_operator_only_from_callers_with_the_token() {
        let (cp, _) = plane(None).await;
        let st = Arc::new(cp);
        let request = |target: &str| {
            Json(WatchLogReq {
                target: target.to_string(),
                lines: vec!["ORA-04031: password=hunter2".to_string()],
            })
        };
        let refused = watch_log(State(Arc::clone(&st)), HeaderMap::new(), request("ora")).await;
        assert_eq!(refused.expect_err("no token").0, StatusCode::UNAUTHORIZED);

        let mut admin = HeaderMap::new();
        admin.insert("x-nero-admin-token", "secret".parse().expect("header"));
        let bad_name = watch_log(State(Arc::clone(&st)), admin.clone(), request("a\nb")).await;
        assert_eq!(
            bad_name.expect_err("name").0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let _ = watch_log(State(Arc::clone(&st)), admin.clone(), request("ora"))
            .await
            .expect("accepted");
        let list = list_alerts(State(Arc::clone(&st))).await.0;
        assert_eq!(list.active[0].code, "ORA-04031");
        assert!(!serde_json::to_string(&list)
            .expect("json")
            .contains("hunter2"));
        assert!(st
            .sentinel_alert_metrics()
            .contains("alerts_active{severity=\"critical\"} 1"));

        let id = list.active[0].id.clone();
        let _ = acknowledge_alert(State(Arc::clone(&st)), admin.clone(), Path(id.clone()))
            .await
            .expect("acknowledged");
        assert!(st.sentinel.alerts.pending_notices().is_empty());
        resolve_alert(State(Arc::clone(&st)), admin.clone(), Path(id.clone()))
            .await
            .expect("resolved");
        let again = resolve_alert(State(Arc::clone(&st)), admin, Path(id)).await;
        assert_eq!(again.expect_err("closed").0, StatusCode::NOT_FOUND);
    }

    #[test]
    fn messages_and_console_use_the_same_words() {
        for (code, en, it) in LABELS {
            for label in [en, it] {
                assert!(
                    MISSION_CONTROL_HTML.contains(&format!("f_{code}:'{label}'")),
                    "{code}: {label}"
                );
            }
        }
        assert!(ReportSchedule::parse("25:00").is_err());
        assert!(ReportSchedule::parse("08:00 Europe/Nowhere").is_err());
    }
}
