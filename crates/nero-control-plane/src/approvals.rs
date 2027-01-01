//! Changes that a conversation asked for and that wait for the operator.
//!
//! A request holds one typed change. What runs after the yes is that change, not a text that
//! could be read in another way. Only the admin token can answer.

use crate::pg_store::PgStore;
use crate::sentinel_inventory::{require_admin, ApiError};
use crate::NeroControlPlane;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use jiff::{Timestamp, ToSpan};
use nero_harness::Asker;
use nero_sentinel::{notes::Note, script_run::BoundStatement, NeroSentinelEngine};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use uuid::Uuid;

const VALID_HOURS: i64 = 24;
const MAX_PENDING: usize = 50;
const MAX_KEPT: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Change {
    AcknowledgeAlert {
        alert_id: String,
    },
    ResolveAlert {
        alert_id: String,
    },
    CheckDatabase {
        name: String,
    },
    RemoveDatabase {
        name: String,
    },
    SaveNote {
        note: Note,
    },
    /// The exact statements with their values. Only the server writes it, from a stored script.
    RunScript {
        source: String,
        database: String,
        statements: Vec<BoundStatement>,
    },
}

impl Change {
    fn action(&self) -> &'static str {
        match self {
            Self::AcknowledgeAlert { .. } => "acknowledge_alert",
            Self::ResolveAlert { .. } => "resolve_alert",
            Self::CheckDatabase { .. } => "check_database",
            Self::RemoveDatabase { .. } => "remove_database",
            Self::SaveNote { .. } => "save_note",
            Self::RunScript { .. } => "run_script",
        }
    }

    /// R4 is what cannot be taken back: a database goes with its history, and a script does what it says.
    fn risk_class(&self) -> &'static str {
        match self {
            Self::RemoveDatabase { .. } | Self::RunScript { .. } => "R4",
            _ => "R3",
        }
    }

    /// What it touches, or why it cannot be asked for.
    fn subject(&self, sentinel: &NeroSentinelEngine) -> Result<String, String> {
        match self {
            Self::AcknowledgeAlert { alert_id } | Self::ResolveAlert { alert_id } => sentinel
                .alerts
                .active()
                .into_iter()
                .find(|a| a.id == *alert_id)
                .map(|a| format!("{} / {}", a.target, a.code))
                .ok_or_else(|| format!("there is no open alert '{alert_id}'")),
            Self::CheckDatabase { name } | Self::RemoveDatabase { name } => sentinel
                .fleet
                .get(name)
                .map(|_| name.clone())
                .ok_or_else(|| format!("database '{name}' is not registered")),
            Self::SaveNote { note } => sentinel
                .notes
                .accepts(note)
                .map(|()| format!("{} ({})", note.title, note.name))
                .map_err(|e| e.to_string()),
            Self::RunScript {
                source, database, ..
            } => match sentinel.fleet.get(database) {
                None => Err(format!("database '{database}' is not registered")),
                Some(asset) if asset.config.for_changes().is_none() => Err(format!(
                    "database '{database}' has no account for changes: the operator can add one \
                     in the inventory"
                )),
                Some(_) => Ok(format!("{source} ({database})")),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ApprovalStatus {
    Pending,
    Approved,
    Rejected,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Approval {
    pub(crate) id: String,
    pub(crate) run_id: String,
    pub(crate) agent: String,
    pub(crate) change: Change,
    pub(crate) subject: String,
    /// The conversation had read text from outside, which could have asked for this.
    pub(crate) tainted: bool,
    pub(crate) status: ApprovalStatus,
    pub(crate) requested_at: Timestamp,
    pub(crate) expires_at: Timestamp,
    pub(crate) decided_at: Option<Timestamp>,
    pub(crate) outcome: Option<String>,
}

impl Approval {
    fn is_pending(&self, now: Timestamp) -> bool {
        self.status == ApprovalStatus::Pending && self.expires_at > now
    }
}

/// The requests, newest first.
#[derive(Default)]
pub(crate) struct ApprovalDesk {
    requests: tokio::sync::Mutex<VecDeque<Approval>>,
}

impl ApprovalDesk {
    /// Files a request, or returns the same one if it is already waiting.
    pub(crate) async fn propose(
        &self,
        pg: &PgStore,
        sentinel: &NeroSentinelEngine,
        change: Change,
        asker: &Asker,
    ) -> Result<Approval, String> {
        let subject = change.subject(sentinel)?;
        let now = Timestamp::now();
        let mut requests = self.requests.lock().await;
        if let Some(same) = requests
            .iter()
            .find(|a| a.is_pending(now) && a.change == change)
        {
            return Ok(same.clone());
        }
        if requests.iter().filter(|a| a.is_pending(now)).count() >= MAX_PENDING {
            return Err("too many requests are already waiting for the operator".to_string());
        }
        let approval = Approval {
            id: Uuid::new_v4().to_string(),
            run_id: asker.run_id.clone(),
            agent: asker.agent.clone(),
            change,
            subject,
            tainted: asker.tainted,
            status: ApprovalStatus::Pending,
            requested_at: now,
            expires_at: now
                .checked_add(VALID_HOURS.hours())
                .map_err(|e| e.to_string())?,
            decided_at: None,
            outcome: None,
        };
        pg.record_write("approvals.propose", pg.save_approval(&approval).await)?;
        requests.push_front(approval.clone());
        // The oldest go, but never one that still waits.
        while requests.len() > MAX_KEPT {
            let Some(oldest) = requests.iter().rposition(|a| !a.is_pending(now)) else {
                break;
            };
            requests.remove(oldest);
        }
        Ok(approval)
    }

    pub(crate) async fn list(&self) -> Vec<Approval> {
        let now = Timestamp::now();
        let mut all: Vec<Approval> = self.requests.lock().await.iter().cloned().collect();
        for approval in &mut all {
            if approval.status == ApprovalStatus::Pending && !approval.is_pending(now) {
                approval.status = ApprovalStatus::Expired;
            }
        }
        all
    }

    pub(crate) async fn restore(&self, approvals: Vec<Approval>) {
        *self.requests.lock().await = approvals.into();
    }

    /// Takes a waiting request, once. It is stored before anything runs.
    async fn decide(&self, pg: &PgStore, id: &str, approve: bool) -> Result<Approval, ApiError> {
        let now = Timestamp::now();
        let mut requests = self.requests.lock().await;
        let waiting = requests
            .iter_mut()
            .find(|a| a.id == id && a.is_pending(now))
            .ok_or_else(|| {
                (
                    StatusCode::NOT_FOUND,
                    "no such request is waiting".to_string(),
                )
            })?;
        let mut decided = waiting.clone();
        decided.status = if approve {
            ApprovalStatus::Approved
        } else {
            ApprovalStatus::Rejected
        };
        decided.decided_at = Some(now);
        pg.record_write("approvals.decide", pg.save_approval(&decided).await)
            .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
        *waiting = decided.clone();
        Ok(decided)
    }

    async fn note_outcome(&self, pg: &PgStore, id: &str, outcome: String) -> Option<Approval> {
        let mut requests = self.requests.lock().await;
        let approval = requests.iter_mut().find(|a| a.id == id)?;
        approval.outcome = Some(outcome);
        let _ = pg.record_write("approvals.outcome", pg.save_approval(approval).await);
        Some(approval.clone())
    }
}

impl PgStore {
    async fn save_approval(&self, approval: &Approval) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        let json = serde_json::to_value(approval).map_err(|e| e.to_string())?;
        self.rows(
            "save security.approvals",
            "INSERT INTO security.approvals (id, run_id, agent_name, tool_name, risk_class, \
               summary, status, decided_by, requested_at, decided_at, expires_at, arguments, \
               tainted, outcome) \
             SELECT (a->>'id')::uuid, a->>'run_id', a->>'agent', $2, $3, a->>'subject', \
               a->>'status', CASE WHEN a->>'decided_at' IS NOT NULL THEN 'admin' END, \
               (a->>'requested_at')::timestamptz, (a->>'decided_at')::timestamptz, \
               (a->>'expires_at')::timestamptz, a->'change', (a->>'tainted')::boolean, \
               a->>'outcome' \
             FROM (SELECT $1::jsonb AS a) AS request \
             ON CONFLICT (id) DO UPDATE SET status = EXCLUDED.status, \
               decided_by = EXCLUDED.decided_by, decided_at = EXCLUDED.decided_at, \
               outcome = EXCLUDED.outcome",
            &[
                &json,
                &approval.change.action(),
                &approval.change.risk_class(),
            ],
        )
        .await
        .map(|_| ())
    }

    /// The latest requests, newest first.
    pub(crate) async fn load_approvals(&self) -> Result<Vec<Approval>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        let rows = self
            .rows(
                "load security.approvals",
                "SELECT jsonb_build_object('id', id, 'run_id', run_id, 'agent', agent_name, \
                   'change', arguments, 'subject', summary, 'tainted', tainted, \
                   'status', status, 'requested_at', requested_at, 'expires_at', expires_at, \
                   'decided_at', decided_at, 'outcome', outcome) \
                 FROM security.approvals WHERE temporal_workflow_id IS NULL \
                 ORDER BY requested_at DESC LIMIT $1",
                &[&(MAX_KEPT as i64)],
            )
            .await?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                serde_json::from_value(row.get(0))
                    .map_err(|e| eprintln!("[pg_store] security.approvals row skipped: {e}"))
                    .ok()
            })
            .collect())
    }
}

pub(crate) async fn list_approvals(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<Approval>> {
    Json(st.approvals.list().await)
}

pub(crate) async fn approve(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Approval>, ApiError> {
    require_admin(&st, &headers)?;
    if st.gateway.kill_switch_enabled() {
        return Err((
            StatusCode::CONFLICT,
            "the kill switch is on: nothing is changed".to_string(),
        ));
    }
    let approval = st.approvals.decide(&st.pg, &id, true).await?;
    // On its own, so that a page closed in the middle does not stop it half done.
    let work = tokio::spawn(async move {
        let outcome = match st.apply_change(&approval.change).await {
            Ok(()) => "done".to_string(),
            Err((_, reason)) => reason,
        };
        st.approvals
            .note_outcome(&st.pg, &id, outcome)
            .await
            .unwrap_or(approval)
    });
    work.await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

pub(crate) async fn reject(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Approval>, ApiError> {
    require_admin(&st, &headers)?;
    st.approvals.decide(&st.pg, &id, false).await.map(Json)
}

impl NeroControlPlane {
    async fn apply_change(&self, change: &Change) -> Result<(), ApiError> {
        match change {
            Change::AcknowledgeAlert { alert_id } => self.acknowledge(alert_id).await.map(|_| ()),
            Change::ResolveAlert { alert_id } => self.resolve(alert_id).await,
            Change::CheckDatabase { name } => self.check_database(name).await.map(|_| ()),
            Change::RemoveDatabase { name } => self.remove_database(name).await,
            Change::SaveNote { note } => self.save_note(note.clone()).await,
            Change::RunScript {
                source,
                database,
                statements,
            } => self.run_approved_script(source, database, statements).await,
        }
    }
}
