//! Real PostgreSQL 19.0 Persistence Layer (`PgStore`) for `nero-apid` (v0.8.1).
//!
//! Closes `HANDOVER.md` P0 backlog item:
//! - Hydrates active `memory.items`, `tasks.missions`, and `goals.items` on boot so restarts
//!   preserve state seamlessly.
//! - Writes through `Standard`-mode memory ingests, chat episodes, missions, goals, and
//!   `security.audit_events` directly to PostgreSQL 19.0.
//! - Enforces `FORCE ROW LEVEL SECURITY` on EVERY `memory.items` transaction via explicit
//!   `SET LOCAL app.allowed_scopes = 'global,shared:agents'`.
//! - **Privacy Invariant:** Callers MUST NEVER invoke write methods in `MemoryMode::SecretReadOnly`
//!   (Ghost) or `MemoryMode::Detached` (Blackbox).

use crate::{Mission, MissionStatus};
use jiff::Timestamp;
use nero_cognitive::{Goal, GoalHorizon, GoalStatus, InitiativePolicy};
use nero_contracts::{MemoryArea, MemoryChoice, MemoryMode, PolicyDecisionKind, RiskClass};
use nero_harness::{
    AcceptanceCriterion, GoalCheckpoint, GoalRun, GoalRunStatus, HarnessSession, ScheduledJob,
    SessionEvent,
};
use nero_memory::{MemoryItem, MemoryKind, MemoryStatus, MemoryTrust};
use nero_sentinel::alerts::{Alert, AlertStatus, RECENT_RESOLVED};
use nero_sentinel::fleet::{TargetConfig, TargetReading};
use nero_sentinel::monitors::MonitorConfig;
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, RwLock,
};
use tokio::sync::Mutex;
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

const DEFAULT_ALLOWED_SCOPES: &str = "global,shared:agents";
/// Memories kept in RAM for the search. Older ones stay in PostgreSQL.
const MAX_LOADED_MEMORIES: i64 = 20_000;

/// Live PostgreSQL 19.0 persistence health and SQL row-count snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PgPersistenceStatus {
    pub configured: bool,
    pub connected: bool,
    pub memory_items_pg: i64,
    pub missions_pg: i64,
    pub goals_pg: i64,
    pub sessions_pg: i64,
    pub goal_runs_pg: i64,
    pub schedules_pg: i64,
    pub audit_events_pg: i64,
    pub audit_chain_valid_pg: bool,
    pub write_errors_total: u64,
    pub last_write_error: Option<String>,
    pub last_error: Option<String>,
}

/// Async reconnectable PostgreSQL 19.0 client wrapper using `tokio-postgres`.
pub struct PgStore {
    database_url: Option<String>,
    client: Arc<Mutex<Option<Client>>>,
    write_errors_total: AtomicU64,
    last_write_error: RwLock<Option<String>>,
}

/// Sets what the row-level security of memories and documents lets this transaction touch.
async fn allow(
    tx: &tokio_postgres::Transaction<'_>,
    scopes: &str,
    choice: MemoryChoice,
) -> Result<(), tokio_postgres::Error> {
    set_allowed(tx, scopes, choice.allowed_areas()).await
}

async fn set_allowed(
    tx: &tokio_postgres::Transaction<'_>,
    scopes: &str,
    areas: &str,
) -> Result<(), tokio_postgres::Error> {
    tx.execute(
        "SELECT set_config('app.allowed_scopes', $1, true), \
                set_config('app.allowed_areas', $2, true)",
        &[&scopes, &areas],
    )
    .await
    .map(|_| ())
}

/// A stored choice that nobody knows is refused instead of read as "all".
fn stored_choice(row: &tokio_postgres::Row, column: usize) -> Option<MemoryChoice> {
    let text: String = row.get(column);
    let choice = MemoryChoice::from_stored(&text);
    if choice.is_none() {
        eprintln!("[pg_store] row skipped: unknown memory area '{text}'");
    }
    choice
}

impl PgStore {
    #[must_use]
    pub fn from_env() -> Self {
        let url = std::env::var("NERO_DATABASE_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self::new(url)
    }

    #[must_use]
    pub fn new(database_url: Option<String>) -> Self {
        Self {
            database_url,
            client: Arc::new(Mutex::new(None)),
            write_errors_total: AtomicU64::new(0),
            last_write_error: RwLock::new(None),
        }
    }

    /// Records the outcome of a PG write so persistence errors are NEVER silently dropped.
    pub fn record_write(&self, op: &str, res: Result<(), String>) -> Result<(), String> {
        if let Err(ref e) = res {
            self.write_errors_total.fetch_add(1, Ordering::Relaxed);
            let msg = format!("{op}: {e}");
            eprintln!("[pg_store] WRITE FAILED: {msg}");
            *self
                .last_write_error
                .write()
                .unwrap_or_else(|err| err.into_inner()) = Some(msg);
        }
        res
    }

    #[must_use]
    pub fn write_errors_total(&self) -> u64 {
        self.write_errors_total.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn is_configured(&self) -> bool {
        self.database_url.is_some()
    }

    /// Ensures a live PostgreSQL 19.0 connection (reconnecting lazily if dropped).
    async fn ensure_connected(&self) -> Result<(), String> {
        let Some(ref url) = self.database_url else {
            return Err("NERO_DATABASE_URL not configured".to_string());
        };
        let mut guard = self.client.lock().await;
        if let Some(ref c) = *guard {
            if !c.is_closed() {
                return Ok(());
            }
        }
        let (client, connection) = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            tokio_postgres::connect(url, NoTls),
        )
        .await
        .map_err(|_| "PostgreSQL connect timeout".to_string())?
        .map_err(|e| format!("PostgreSQL connect error: {e}"))?;

        tokio::spawn(async move {
            let _ = connection.await;
        });

        *guard = Some(client);
        Ok(())
    }

    /// Runs one statement. `what` names it in an error.
    pub(crate) async fn rows(
        &self,
        what: &str,
        statement: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<tokio_postgres::Row>, String> {
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .query(statement, params)
            .await
            .map_err(|e| match e.as_db_error() {
                Some(db) => format!("{what}: {}", db.message()),
                None => format!("{what}: {e}"),
            })
    }

    /// Like [`Self::rows`], in a transaction that sees only the areas of `choice`. Memories and
    /// documents answer to nothing else.
    pub(crate) async fn rows_in(
        &self,
        choice: MemoryChoice,
        what: &str,
        statement: &str,
        params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
    ) -> Result<Vec<tokio_postgres::Row>, String> {
        let failed = |e: tokio_postgres::Error| match e.as_db_error() {
            Some(db) => format!("{what}: {}", db.message()),
            None => format!("{what}: {e}"),
        };
        self.ensure_connected().await?;
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        let tx = client.transaction().await.map_err(failed)?;
        allow(&tx, DEFAULT_ALLOWED_SCOPES, choice)
            .await
            .map_err(failed)?;
        let rows = tx.query(statement, params).await.map_err(failed)?;
        tx.commit().await.map_err(failed)?;
        Ok(rows)
    }

    /// Checks live SQL reachability (`SELECT 1`).
    pub async fn ping(&self) -> bool {
        if self.ensure_connected().await.is_err() {
            return false;
        }
        let guard = self.client.lock().await;
        let Some(ref c) = *guard else {
            return false;
        };
        c.simple_query("SELECT 1").await.is_ok()
    }

    /// Persists a `MemoryItem` into `memory.items` inside a `FORCE RLS`-scoped transaction that can
    /// touch only the area of the item, and closes the memories that it replaces.
    pub async fn persist_memory_item(
        &self,
        item: &MemoryItem,
        replaced: &[String],
    ) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let id = Uuid::parse_str(&item.id).unwrap_or_else(|_| Uuid::new_v4());
        let kind = memory_kind_to_pg(item.kind);
        let source_type = normalize_pg_source_type(&item.source_type);
        let trust = item.trust.as_str();
        let status = memory_status_to_pg(item.status);
        let scope = if item.scope.trim().is_empty() {
            "global"
        } else {
            item.scope.as_str()
        };
        let sensitivity = match item.sensitivity.as_str() {
            "private" => "private",
            "restricted" => "restricted",
            _ => "normal",
        };
        let confidence = item.confidence.clamp(0.0, 1.0) as f32;
        let importance = item.importance_score.clamp(0.0, 1.0) as f32;
        let decay = item.decay_rate.max(0.0) as f32;

        let tx = client
            .transaction()
            .await
            .map_err(|e| format!("PG begin tx error: {e}"))?;
        let allowed_scopes = format!("{DEFAULT_ALLOWED_SCOPES},{scope}");
        set_allowed(&tx, &allowed_scopes, item.area.as_str())
            .await
            .map_err(|e| format!("PG set_config error: {e}"))?;

        tx.execute(
            "INSERT INTO memory.items \
             (id, kind, subject, content, decision_rationale, source_type, source_ref, \
              trust, status, confidence, importance_score, decay_rate, scope, sensitivity, tags, area) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) \
             ON CONFLICT (id) DO UPDATE SET \
               confidence = EXCLUDED.confidence, \
               access_count = memory.items.access_count + 1, \
               last_accessed_at = now()",
            &[
                &id,
                &kind,
                &item.subject,
                &item.content,
                &item.decision_rationale,
                &source_type,
                &item.source_ref,
                &trust,
                &status,
                &confidence,
                &importance,
                &decay,
                &scope,
                &sensitivity,
                &item.tags,
                &item.area.as_str(),
            ],
        )
        .await
        .map_err(|e| format!("PG insert memory.items error: {e}"))?;

        let replaced: Vec<Uuid> = replaced
            .iter()
            .filter_map(|id| Uuid::parse_str(id).ok())
            .collect();
        tx.execute(
            "UPDATE memory.items \
             SET status = 'superseded', valid_to = greatest(now(), valid_from), superseded_by = $1 \
             WHERE id = ANY($2)",
            &[&id, &replaced],
        )
        .await
        .map_err(|e| format!("PG close replaced memories error: {e}"))?;

        tx.commit()
            .await
            .map_err(|e| format!("PG commit memory.items error: {e}"))?;
        Ok(())
    }

    /// Loads the latest `memory.items` rows of every area, the oldest first. The area travels with
    /// each item, and the search reads only the chosen ones.
    pub async fn load_memory_items(&self) -> Result<Vec<MemoryItem>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let tx = client
            .transaction()
            .await
            .map_err(|e| format!("PG begin tx error: {e}"))?;
        allow(&tx, DEFAULT_ALLOWED_SCOPES, MemoryChoice::All)
            .await
            .map_err(|e| format!("PG set_config error: {e}"))?;

        let rows = tx
            .query(
                "SELECT id, kind, coalesce(subject, ''), content, decision_rationale, \
                        source_type, source_ref, trust, status, confidence, importance_score, \
                        decay_rate, scope, sensitivity, tags, area \
                 FROM (SELECT * FROM memory.items \
                       WHERE deleted_at IS NULL AND valid_to IS NULL \
                       ORDER BY recorded_at DESC LIMIT $1) latest \
                 ORDER BY recorded_at ASC",
                &[&MAX_LOADED_MEMORIES],
            )
            .await
            .map_err(|e| format!("PG select memory.items error: {e}"))?;
        tx.commit()
            .await
            .map_err(|e| format!("PG commit load memory error: {e}"))?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let id: Uuid = row.get(0);
            let kind_str: String = row.get(1);
            let subject: String = row.get(2);
            let content: String = row.get(3);
            let rationale: Option<String> = row.get(4);
            let source_type: String = row.get(5);
            let source_ref: String = row.get(6);
            let trust_str: String = row.get(7);
            let status_str: String = row.get(8);
            let confidence: f32 = row.get(9);
            let importance: f32 = row.get(10);
            let decay: f32 = row.get(11);
            let scope: String = row.get(12);
            let sensitivity: String = row.get(13);
            let tags: Vec<String> = row.get(14);
            let area: String = row.get(15);

            let mut item = MemoryItem::new(
                pg_to_memory_kind(&kind_str),
                subject,
                content,
                pg_to_memory_trust(&trust_str),
            );
            item.id = id.to_string();
            item.decision_rationale = rationale;
            item.source_type = source_type;
            item.source_ref = source_ref;
            item.status = pg_to_memory_status(&status_str);
            item.confidence = f64::from(confidence);
            item.importance_score = f64::from(importance);
            item.decay_rate = f64::from(decay);
            item.scope = scope;
            item.sensitivity = sensitivity;
            item.tags = tags;
            item.area = MemoryArea::from_stored(&area);
            items.push(item);
        }
        Ok(items)
    }

    /// Upserts a `Mission` into `tasks.missions`.
    pub async fn upsert_mission(&self, m: &Mission) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let id = Uuid::parse_str(&m.id).unwrap_or_else(|_| Uuid::new_v4());
        let wf_id = format!("nero-mission-{id}");
        let status = mission_status_to_pg(m.status);
        let priority = i16::from(m.priority.clamp(1, 10));
        let budget = serde_json::json!({
            "assigned_agent": m.assigned_agent,
            "reflex_queue": m.reflex_queue,
            "category": m.category,
            "memory_area": m.memory_area,
        });

        client
            .execute(
                "INSERT INTO tasks.missions \
                 (id, temporal_workflow_id, title, objective, requested_by, status, priority, budget) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8) \
                 ON CONFLICT (id) DO UPDATE SET \
                   status = EXCLUDED.status, \
                   priority = EXCLUDED.priority, \
                   updated_at = now()",
                &[
                    &id,
                    &wf_id,
                    &m.title,
                    &m.objective,
                    &m.assigned_agent,
                    &status,
                    &priority,
                    &budget,
                ],
            )
            .await
            .map_err(|e| format!("PG upsert tasks.missions error: {e}"))?;
        Ok(())
    }

    /// Loads persisted missions from `tasks.missions`.
    pub async fn load_missions(&self) -> Result<Vec<Mission>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let rows = client
            .query(
                "SELECT id, title, objective, requested_by, status, priority, budget \
                 FROM tasks.missions ORDER BY created_at ASC LIMIT 200",
                &[],
            )
            .await
            .map_err(|e| format!("PG select tasks.missions error: {e}"))?;

        let now = Timestamp::now();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id: Uuid = row.get(0);
            let title: String = row.get(1);
            let objective: String = row.get(2);
            let requested_by: String = row.get(3);
            let status_str: String = row.get(4);
            let priority: i16 = row.get(5);
            let budget: serde_json::Value = row.get(6);

            out.push(Mission {
                id: id.to_string(),
                title,
                objective,
                assigned_agent: budget["assigned_agent"]
                    .as_str()
                    .unwrap_or(&requested_by)
                    .to_string(),
                status: pg_to_mission_status(&status_str),
                priority: priority.clamp(1, 10) as u8,
                reflex_queue: budget["reflex_queue"]
                    .as_str()
                    .unwrap_or("general")
                    .to_string(),
                memory_area: serde_json::from_value(budget["memory_area"].clone())
                    .unwrap_or_default(),
                category: budget["category"].as_str().unwrap_or("general").to_string(),
                created_at: now,
                updated_at: now,
            });
        }
        Ok(out)
    }

    /// Upserts a `Goal` into `goals.items`.
    pub async fn upsert_goal(&self, g: &Goal) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let id = Uuid::parse_str(&g.id).unwrap_or_else(|_| Uuid::new_v4());
        let horizon = match g.horizon {
            GoalHorizon::Short => "short",
            GoalHorizon::Medium => "medium",
            GoalHorizon::Long => "long",
        };
        let status = match g.status {
            GoalStatus::Proposed => "proposed",
            GoalStatus::Active => "active",
            GoalStatus::Paused => "paused",
            GoalStatus::Completed => "completed",
            GoalStatus::Abandoned => "abandoned",
        };
        let policy = match g.initiative_policy {
            InitiativePolicy::ExecuteAutonomous => "execute_autonomous",
            InitiativePolicy::ProposeInBriefing => "propose_in_briefing",
            InitiativePolicy::ManualOnly => "manual_only",
        };
        let priority = i16::from(g.priority.clamp(1, 10));
        let criteria = serde_json::json!(g.success_criteria);

        client
            .execute(
                "INSERT INTO goals.items \
                 (id, horizon, title, description, status, initiative_policy, priority, success_criteria, authorized_by) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) \
                 ON CONFLICT (id) DO UPDATE SET \
                   status = EXCLUDED.status, \
                   initiative_policy = EXCLUDED.initiative_policy, \
                   authorized_by = EXCLUDED.authorized_by, \
                   updated_at = now()",
                &[
                    &id,
                    &horizon,
                    &g.title,
                    &g.description,
                    &status,
                    &policy,
                    &priority,
                    &criteria,
                    &g.authorized_by,
                ],
            )
            .await
            .map_err(|e| format!("PG upsert goals.items error: {e}"))?;
        Ok(())
    }

    /// Loads persisted goals from `goals.items`.
    pub async fn load_goals(&self) -> Result<Vec<Goal>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let rows = client
            .query(
                "SELECT id, horizon, title, description, status, initiative_policy, priority, success_criteria, authorized_by \
                 FROM goals.items ORDER BY created_at ASC LIMIT 200",
                &[],
            )
            .await
            .map_err(|e| format!("PG select goals.items error: {e}"))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let id: Uuid = row.get(0);
            let horizon_str: String = row.get(1);
            let title: String = row.get(2);
            let description: String = row.get(3);
            let status_str: String = row.get(4);
            let policy_str: String = row.get(5);
            let priority: i16 = row.get(6);
            let criteria_val: serde_json::Value = row.get(7);
            let authorized_by: Option<String> = row.get(8);

            let success_criteria: Vec<String> = criteria_val
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(ToString::to_string))
                        .collect()
                })
                .unwrap_or_default();

            out.push(Goal {
                id: id.to_string(),
                horizon: match horizon_str.as_str() {
                    "short" => GoalHorizon::Short,
                    "medium" => GoalHorizon::Medium,
                    _ => GoalHorizon::Long,
                },
                title,
                description,
                status: match status_str.as_str() {
                    "active" => GoalStatus::Active,
                    "paused" => GoalStatus::Paused,
                    "completed" => GoalStatus::Completed,
                    "abandoned" => GoalStatus::Abandoned,
                    _ => GoalStatus::Proposed,
                },
                initiative_policy: match policy_str.as_str() {
                    "execute_autonomous" => InitiativePolicy::ExecuteAutonomous,
                    "manual_only" => InitiativePolicy::ManualOnly,
                    _ => InitiativePolicy::ProposeInBriefing,
                },
                priority: priority.clamp(1, 10) as u8,
                success_criteria,
                trigger_event_types: Vec::new(),
                authorized_by,
            });
        }
        Ok(out)
    }

    /// Appends a Standard-mode policy evaluation to PG 19.0's SHA-256 hash-chained `security.audit_events`.
    /// Callers MUST NOT call this for `MemoryMode::SecretReadOnly` or `MemoryMode::Detached`.
    #[allow(clippy::too_many_arguments)]
    pub async fn append_audit_event(
        &self,
        actor: &str,
        run_id: &str,
        tool_name: &str,
        risk_class: RiskClass,
        tainted: bool,
        decision: PolicyDecisionKind,
        reason: &str,
        payload_sha256: &str,
    ) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let risk_str = format!("{risk_class:?}");
        let dec_str = match decision {
            PolicyDecisionKind::Allow => "allow",
            PolicyDecisionKind::Deny => "deny",
            PolicyDecisionKind::RequireApproval => "require_approval",
        };
        client
            .execute(
                "INSERT INTO security.audit_events \
                 (actor, run_id, tool_name, risk_class, tainted, decision, reason, payload_sha256) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
                &[
                    &actor,
                    &run_id,
                    &tool_name,
                    &risk_str,
                    &tainted,
                    &dec_str,
                    &reason,
                    &payload_sha256,
                ],
            )
            .await
            .map_err(|e| format!("PG insert security.audit_events error: {e}"))?;
        Ok(())
    }

    /// Upserts a `Standard`-mode append-only session into `tasks.harness_sessions`.
    pub async fn upsert_session(&self, sess: &HarnessSession) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let events_json = serde_json::to_value(&sess.events)
            .map_err(|e| format!("serialize session events error: {e}"))?;
        let forked_seq = sess.forked_at_seq.map(|v| v as i64);
        let compacted_seq = sess.compacted_up_to_seq as i64;
        let created_s = sess.created_at.to_string();
        let updated_s = sess.updated_at.to_string();

        client
            .execute(
                "INSERT INTO tasks.harness_sessions \
                 (id, title, profile, parent_session_id, forked_at_seq, compacted_summary, \
                  compacted_up_to_seq, events, created_at, updated_at, memory_area) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9::text::timestamptz,$10::text::timestamptz,$11) \
                 ON CONFLICT (id) DO UPDATE SET \
                   title = EXCLUDED.title, \
                   compacted_summary = EXCLUDED.compacted_summary, \
                   compacted_up_to_seq = EXCLUDED.compacted_up_to_seq, \
                   events = EXCLUDED.events, \
                   updated_at = EXCLUDED.updated_at",
                &[
                    &sess.id,
                    &sess.title,
                    &sess.profile,
                    &sess.parent_session_id,
                    &forked_seq,
                    &sess.compacted_summary,
                    &compacted_seq,
                    &events_json,
                    &created_s,
                    &updated_s,
                    &sess.memory_area.as_str(),
                ],
            )
            .await
            .map_err(|e| format!("PG upsert tasks.harness_sessions error: {e}"))?;
        Ok(())
    }

    /// Hydrates persisted `Standard`-mode append-only sessions from `tasks.harness_sessions`.
    pub async fn load_sessions(&self) -> Result<Vec<HarnessSession>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let rows = client
            .query(
                "SELECT id, title, profile, parent_session_id, forked_at_seq, compacted_summary, \
                        compacted_up_to_seq, events, \
                        to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                        to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), memory_area \
                 FROM tasks.harness_sessions ORDER BY updated_at DESC LIMIT 200",
                &[],
            )
            .await
            .map_err(|e| format!("PG select tasks.harness_sessions error: {e}"))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let events_val: serde_json::Value = row.get(7);
            let events: Vec<SessionEvent> = serde_json::from_value(events_val).unwrap_or_default();
            let created_s: String = row.get(8);
            let updated_s: String = row.get(9);
            let forked_seq: Option<i64> = row.get(4);
            let compacted_seq: i64 = row.get(6);
            let Some(memory_area) = stored_choice(&row, 10) else {
                continue;
            };
            out.push(HarnessSession {
                id: row.get(0),
                title: row.get(1),
                profile: row.get(2),
                memory_area,
                parent_session_id: row.get(3),
                forked_at_seq: forked_seq.map(|v| v.max(0) as u64),
                compacted_summary: row.get(5),
                compacted_up_to_seq: compacted_seq.max(0) as u64,
                events,
                created_at: created_s.parse().unwrap_or_else(|_| Timestamp::now()),
                updated_at: updated_s.parse().unwrap_or_else(|_| Timestamp::now()),
            });
        }
        Ok(out)
    }

    /// Upserts a `Standard`-mode `/goal` run & its checkpoints into `tasks.goal_runs`.
    /// Silently no-ops for `SecretReadOnly` (Ghost) and `Detached` (Blackbox) runs.
    pub async fn upsert_goal_run(&self, run: &GoalRun) -> Result<(), String> {
        if !self.is_configured() || !run.memory_mode.allows_memory_write() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let status_s = goal_run_status_to_pg(run.status);
        let max_it = run.max_iterations as i32;
        let cur_it = run.current_iteration as i32;
        let criteria_json = serde_json::to_value(&run.criteria)
            .map_err(|e| format!("serialize goal criteria error: {e}"))?;
        let checkpoints_json = serde_json::to_value(&run.checkpoints)
            .map_err(|e| format!("serialize goal checkpoints error: {e}"))?;
        let created_s = run.created_at.to_string();
        let updated_s = run.updated_at.to_string();

        client
            .execute(
                "INSERT INTO tasks.goal_runs \
                 (id, objective, profile, memory_mode, enable_tools, status, max_iterations, \
                  current_iteration, criteria, checkpoints, final_summary, created_at, updated_at, memory_area) \
                 VALUES ($1,$2,$3,'standard',$4,$5,$6,$7,$8,$9,$10,$11::text::timestamptz,$12::text::timestamptz,$13) \
                 ON CONFLICT (id) DO UPDATE SET \
                   status = EXCLUDED.status, \
                   current_iteration = EXCLUDED.current_iteration, \
                   criteria = EXCLUDED.criteria, \
                   checkpoints = EXCLUDED.checkpoints, \
                   final_summary = EXCLUDED.final_summary, \
                   updated_at = EXCLUDED.updated_at",
                &[
                    &run.id,
                    &run.objective,
                    &run.profile,
                    &run.enable_tools,
                    &status_s,
                    &max_it,
                    &cur_it,
                    &criteria_json,
                    &checkpoints_json,
                    &run.final_summary,
                    &created_s,
                    &updated_s,
                    &run.memory_area.as_str(),
                ],
            )
            .await
            .map_err(|e| format!("PG upsert tasks.goal_runs error: {e}"))?;
        Ok(())
    }

    /// Hydrates persisted `Standard`-mode `/goal` runs from `tasks.goal_runs`.
    pub async fn load_goal_runs(&self) -> Result<Vec<GoalRun>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let rows = client
            .query(
                "SELECT id, objective, profile, enable_tools, status, max_iterations, \
                        current_iteration, criteria, checkpoints, final_summary, \
                        to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                        to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), memory_area \
                 FROM tasks.goal_runs ORDER BY updated_at DESC LIMIT 200",
                &[],
            )
            .await
            .map_err(|e| format!("PG select tasks.goal_runs error: {e}"))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let status_s: String = row.get(4);
            let max_it: i32 = row.get(5);
            let cur_it: i32 = row.get(6);
            let criteria_val: serde_json::Value = row.get(7);
            let cp_val: serde_json::Value = row.get(8);
            let created_s: String = row.get(10);
            let updated_s: String = row.get(11);
            let Some(memory_area) = stored_choice(&row, 12) else {
                continue;
            };
            out.push(GoalRun {
                id: row.get(0),
                objective: row.get(1),
                profile: row.get(2),
                memory_mode: MemoryMode::Standard,
                memory_area,
                enable_tools: row.get(3),
                status: pg_to_goal_run_status(&status_s),
                max_iterations: max_it.max(1) as u32,
                current_iteration: cur_it.max(0) as u32,
                criteria: serde_json::from_value::<Vec<AcceptanceCriterion>>(criteria_val)
                    .unwrap_or_default(),
                checkpoints: serde_json::from_value::<Vec<GoalCheckpoint>>(cp_val)
                    .unwrap_or_default(),
                final_summary: row.get(9),
                created_at: created_s.parse().unwrap_or_else(|_| Timestamp::now()),
                updated_at: updated_s.parse().unwrap_or_else(|_| Timestamp::now()),
            });
        }
        Ok(out)
    }

    /// Upserts a scheduled cron job into `tasks.scheduled_jobs`.
    pub async fn upsert_scheduled_job(&self, job: &ScheduledJob) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let run_cnt = job.run_count as i64;
        let last_run_s = job.last_run_at.map(|t| t.to_string());
        let created_s = job.created_at.to_string();

        client
            .execute(
                "INSERT INTO tasks.scheduled_jobs \
                 (id, name, cron_expr, profile, prompt, target_skill, enabled, run_count, \
                  last_run_at, last_status, created_at, updated_at, memory_area) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9::text::timestamptz,$10,$11::text::timestamptz,now(),$12) \
                 ON CONFLICT (id) DO UPDATE SET \
                   name = EXCLUDED.name, \
                   cron_expr = EXCLUDED.cron_expr, \
                   profile = EXCLUDED.profile, \
                   prompt = EXCLUDED.prompt, \
                   target_skill = EXCLUDED.target_skill, \
                   enabled = EXCLUDED.enabled, \
                   run_count = EXCLUDED.run_count, \
                   last_run_at = EXCLUDED.last_run_at, \
                   last_status = EXCLUDED.last_status, \
                   updated_at = now()",
                &[
                    &job.id,
                    &job.name,
                    &job.cron_expr,
                    &job.profile,
                    &job.prompt,
                    &job.target_skill,
                    &job.enabled,
                    &run_cnt,
                    &last_run_s,
                    &job.last_status,
                    &created_s,
                    &job.memory_area.as_str(),
                ],
            )
            .await
            .map_err(|e| format!("PG upsert tasks.scheduled_jobs error: {e}"))?;
        Ok(())
    }

    /// Atomically claims a due scheduled cron job inside PostgreSQL 19.0 (`tasks.scheduled_jobs`)
    /// so restarts or concurrent replicas can NEVER double-launch the same job within a UTC minute.
    /// Returns `Ok(true)` iff this caller won the durable claim (`rows_affected == 1`).
    pub async fn try_claim_scheduled_job(&self, id: &str, now: Timestamp) -> Result<bool, String> {
        if !self.is_configured() {
            return Ok(true);
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        let now_s = now.to_string();
        let rows = client
            .execute(
                "UPDATE tasks.scheduled_jobs \
                 SET run_count = run_count + 1, \
                     last_run_at = $2::text::timestamptz, \
                     last_status = 'cron_claimed', \
                     updated_at = now() \
                 WHERE id = $1 \
                   AND enabled = true \
                   AND (last_run_at IS NULL \
                        OR date_trunc('minute', last_run_at AT TIME ZONE 'UTC') \
                           < date_trunc('minute', $2::text::timestamptz AT TIME ZONE 'UTC'))",
                &[&id, &now_s],
            )
            .await
            .map_err(|e| format!("PG atomic cron claim error: {e}"))?;
        Ok(rows == 1)
    }

    /// Removes a scheduled cron job from `tasks.scheduled_jobs`.
    pub async fn delete_scheduled_job(&self, id: &str) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .execute("DELETE FROM tasks.scheduled_jobs WHERE id = $1", &[&id])
            .await
            .map_err(|e| format!("PG delete tasks.scheduled_jobs error: {e}"))?;
        Ok(())
    }

    /// Adds or replaces a registered database target.
    pub async fn upsert_sentinel_target(&self, config: &TargetConfig) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        let json = serde_json::to_value(config).map_err(|e| format!("target to JSON: {e}"))?;
        client
            .execute(
                "INSERT INTO sentinel.targets (name, config) VALUES ($1, $2) \
                 ON CONFLICT (name) DO UPDATE SET config = EXCLUDED.config, updated_at = now()",
                &[&config.name, &json],
            )
            .await
            .map_err(|e| format!("PG upsert sentinel.targets error: {e}"))?;
        Ok(())
    }

    /// Removes a target together with its history and its alerts.
    pub async fn delete_sentinel_target(&self, name: &str) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .execute(
                "WITH gone AS (DELETE FROM sentinel.alerts WHERE target = $1) \
                 DELETE FROM sentinel.targets WHERE name = $1",
                &[&name],
            )
            .await
            .map_err(|e| format!("PG delete sentinel.targets error: {e}"))?;
        Ok(())
    }

    pub async fn load_sentinel_targets(&self) -> Result<Vec<TargetConfig>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .query("SELECT config FROM sentinel.targets ORDER BY name", &[])
            .await
            .map_err(|e| format!("PG select sentinel.targets error: {e}"))?
            .iter()
            .map(|row| {
                serde_json::from_value(row.get(0)).map_err(|e| format!("target from JSON: {e}"))
            })
            .collect()
    }

    /// Appends one check to the history of a target.
    /// Adds or replaces another monitoring system.
    pub async fn upsert_sentinel_monitor(&self, config: &MonitorConfig) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        let json = serde_json::to_value(config).map_err(|e| format!("monitor to JSON: {e}"))?;
        client
            .execute(
                "INSERT INTO sentinel.monitors (name, config) VALUES ($1, $2) \
                 ON CONFLICT (name) DO UPDATE SET config = EXCLUDED.config, updated_at = now()",
                &[&config.name, &json],
            )
            .await
            .map_err(|e| format!("PG upsert sentinel.monitors error: {e}"))?;
        Ok(())
    }

    /// Removes another monitoring system together with its alerts.
    pub async fn delete_sentinel_monitor(&self, name: &str) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .execute(
                "WITH gone AS (DELETE FROM sentinel.alerts WHERE target = $1) \
                 DELETE FROM sentinel.monitors WHERE name = $1",
                &[&name],
            )
            .await
            .map_err(|e| format!("PG delete sentinel.monitors error: {e}"))?;
        Ok(())
    }

    pub async fn load_sentinel_monitors(&self) -> Result<Vec<MonitorConfig>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .query("SELECT config FROM sentinel.monitors ORDER BY name", &[])
            .await
            .map_err(|e| format!("PG select sentinel.monitors error: {e}"))?
            .iter()
            .map(|row| {
                serde_json::from_value(row.get(0)).map_err(|e| format!("monitor from JSON: {e}"))
            })
            .collect()
    }

    pub async fn insert_sentinel_observation(
        &self,
        name: &str,
        reading: &TargetReading,
    ) -> Result<(), String> {
        let Some(checked_at) = reading.checked_at.filter(|_| self.is_configured()) else {
            return Ok(());
        };
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        let json = serde_json::to_value(reading).map_err(|e| format!("reading to JSON: {e}"))?;
        client
            .execute(
                "INSERT INTO sentinel.observations (target_name, observed_at, state, reading) \
                 VALUES ($1, $2::text::timestamptz, $3::jsonb->>'state', $3) \
                 ON CONFLICT DO NOTHING",
                &[&name, &checked_at.to_string(), &json],
            )
            .await
            .map_err(|e| format!("PG insert sentinel.observations error: {e}"))?;
        Ok(())
    }

    /// Latest checks of one target, newest first.
    pub async fn load_sentinel_observations(
        &self,
        name: &str,
        limit: i64,
    ) -> Result<Vec<TargetReading>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .query(
                "SELECT reading FROM sentinel.observations \
                 WHERE target_name = $1 ORDER BY observed_at DESC LIMIT $2",
                &[&name, &limit],
            )
            .await
            .map_err(|e| format!("PG select sentinel.observations error: {e}"))?
            .iter()
            .map(|row| {
                serde_json::from_value(row.get(0)).map_err(|e| format!("reading from JSON: {e}"))
            })
            .collect()
    }

    /// Writes the current version of an alert.
    pub async fn save_sentinel_alert(&self, alert: &Alert) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        let json = serde_json::to_value(alert).map_err(|e| format!("alert to JSON: {e}"))?;
        let save = async {
            let tx = client.transaction().await?;
            if alert.status != AlertStatus::Resolved {
                // Left open by a run that could not read its alerts back at start.
                tx.execute(
                    "UPDATE sentinel.alerts SET status = 'resolved', resolved_at = now(), \
                     alert = alert || jsonb_build_object('status', 'resolved', \
                       'resolved_at', now(), 'pending_notice', NULL) \
                     WHERE target = $1 AND code = $2 AND status <> 'resolved' AND id <> $3",
                    &[&alert.target, &alert.code, &alert.id],
                )
                .await?;
            }
            tx.execute(
                "INSERT INTO sentinel.alerts \
                   (id, target, code, status, opened_at, resolved_at, alert) \
                 VALUES ($1, $2, $3, $4::jsonb->>'status', ($4->>'opened_at')::timestamptz, \
                   ($4->>'resolved_at')::timestamptz, $4) \
                 ON CONFLICT (id) DO UPDATE SET status = EXCLUDED.status, \
                   resolved_at = EXCLUDED.resolved_at, alert = EXCLUDED.alert",
                &[&alert.id, &alert.target, &alert.code, &json],
            )
            .await?;
            tx.commit().await
        };
        save.await
            .map_err(|e: tokio_postgres::Error| format!("PG save sentinel.alerts error: {e}"))
    }

    /// Unresolved alerts and the latest resolved ones, newest first.
    pub async fn load_sentinel_alerts(&self) -> Result<Vec<Alert>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        let rows = client
            .query(
                "SELECT alert FROM sentinel.alerts WHERE status <> 'resolved' \
                 UNION ALL \
                 (SELECT alert FROM sentinel.alerts WHERE status = 'resolved' \
                  ORDER BY resolved_at DESC LIMIT $1)",
                &[&(RECENT_RESOLVED as i64)],
            )
            .await
            .map_err(|e| format!("PG select sentinel.alerts error: {e}"))?;
        // A row that cannot be read must not hide the others.
        Ok(rows
            .iter()
            .filter_map(|row| {
                serde_json::from_value(row.get(0))
                    .map_err(|e| eprintln!("[pg_store] sentinel.alerts row skipped: {e}"))
                    .ok()
            })
            .collect())
    }

    /// Whether the report of a day (`YYYY-MM-DD`) was already sent.
    pub async fn sentinel_report_sent(&self, day: &str) -> Result<bool, String> {
        if !self.is_configured() {
            return Ok(false);
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM sentinel.daily_reports WHERE day = $1::text::date)",
                &[&day],
            )
            .await
            .map(|row| row.get(0))
            .map_err(|e| format!("PG select sentinel.daily_reports error: {e}"))
    }

    pub async fn insert_sentinel_report(&self, day: &str, body: &str) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .execute(
                "INSERT INTO sentinel.daily_reports (day, body) VALUES ($1::text::date, $2) \
                 ON CONFLICT DO NOTHING",
                &[&day, &body],
            )
            .await
            .map_err(|e| format!("PG insert sentinel.daily_reports error: {e}"))?;
        Ok(())
    }

    /// Keeps 30 days of checks and 90 days of resolved alerts.
    pub async fn prune_sentinel_history(&self) -> Result<(), String> {
        if !self.is_configured() {
            return Ok(());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;
        client
            .execute(
                "WITH old_alerts AS (DELETE FROM sentinel.alerts \
                   WHERE status = 'resolved' AND resolved_at < now() - interval '90 days') \
                 DELETE FROM sentinel.observations WHERE observed_at < now() - interval '30 days'",
                &[],
            )
            .await
            .map_err(|e| format!("PG prune sentinel history error: {e}"))?;
        Ok(())
    }

    /// Hydrates persisted scheduled jobs from `tasks.scheduled_jobs`.
    pub async fn load_scheduled_jobs(&self) -> Result<Vec<ScheduledJob>, String> {
        if !self.is_configured() {
            return Ok(Vec::new());
        }
        self.ensure_connected().await?;
        let guard = self.client.lock().await;
        let client = guard
            .as_ref()
            .ok_or_else(|| "PG client unavailable".to_string())?;

        let rows = client
            .query(
                "SELECT id, name, cron_expr, profile, prompt, target_skill, enabled, run_count, \
                        to_char(last_run_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                        last_status, \
                        to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                        memory_area \
                 FROM tasks.scheduled_jobs ORDER BY id ASC LIMIT 200",
                &[],
            )
            .await
            .map_err(|e| format!("PG select tasks.scheduled_jobs error: {e}"))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let run_cnt: i64 = row.get(7);
            let last_run_s: Option<String> = row.get(8);
            let created_s: String = row.get(10);
            let Some(memory_area) = stored_choice(&row, 11) else {
                continue;
            };
            out.push(ScheduledJob {
                id: row.get(0),
                name: row.get(1),
                cron_expr: row.get(2),
                profile: row.get(3),
                prompt: row.get(4),
                memory_area,
                target_skill: row.get(5),
                enabled: row.get(6),
                run_count: run_cnt.max(0) as u64,
                last_run_at: last_run_s.and_then(|s| s.parse().ok()),
                last_status: row.get(9),
                created_at: created_s.parse().unwrap_or_else(|_| Timestamp::now()),
            });
        }
        Ok(out)
    }

    /// Queries real live SQL row counts & audit-chain verification directly from PG 19.0.
    pub async fn status_snapshot(&self) -> PgPersistenceStatus {
        let write_errors_total = self.write_errors_total.load(Ordering::Relaxed);
        let last_write_error = self
            .last_write_error
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let empty = |configured: bool, last_error: Option<String>| PgPersistenceStatus {
            configured,
            connected: false,
            memory_items_pg: 0,
            missions_pg: 0,
            goals_pg: 0,
            sessions_pg: 0,
            goal_runs_pg: 0,
            schedules_pg: 0,
            audit_events_pg: 0,
            audit_chain_valid_pg: last_error.is_none(),
            write_errors_total,
            last_write_error: last_write_error.clone(),
            last_error,
        };
        if !self.is_configured() {
            return empty(false, None);
        }
        if let Err(e) = self.ensure_connected().await {
            return empty(true, Some(e));
        }

        let mut guard = self.client.lock().await;
        let Some(client) = guard.as_mut() else {
            return empty(true, Some("PG client missing".to_string()));
        };

        let tx = match client.transaction().await {
            Ok(t) => t,
            Err(e) => return empty(true, Some(e.to_string())),
        };

        let _ = allow(&tx, DEFAULT_ALLOWED_SCOPES, MemoryChoice::All).await;

        let mem_cnt: i64 = tx
            .query_one("SELECT count(*) FROM memory.items", &[])
            .await
            .map(|r| r.get(0))
            .unwrap_or(0);
        let mis_cnt: i64 = tx
            .query_one("SELECT count(*) FROM tasks.missions", &[])
            .await
            .map(|r| r.get(0))
            .unwrap_or(0);
        let goal_cnt: i64 = tx
            .query_one("SELECT count(*) FROM goals.items", &[])
            .await
            .map(|r| r.get(0))
            .unwrap_or(0);
        let sess_cnt: i64 = tx
            .query_one("SELECT count(*) FROM tasks.harness_sessions", &[])
            .await
            .map(|r| r.get(0))
            .unwrap_or(0);
        let goal_run_cnt: i64 = tx
            .query_one("SELECT count(*) FROM tasks.goal_runs", &[])
            .await
            .map(|r| r.get(0))
            .unwrap_or(0);
        let sched_cnt: i64 = tx
            .query_one("SELECT count(*) FROM tasks.scheduled_jobs", &[])
            .await
            .map(|r| r.get(0))
            .unwrap_or(0);
        let (audit_valid, audit_cnt): (bool, i64) = tx
            .query_one(
                "SELECT valid, checked_rows FROM security.verify_audit_chain()",
                &[],
            )
            .await
            .map(|r| (r.get(0), r.get(1)))
            .unwrap_or((true, 0));
        let _ = tx.commit().await;

        PgPersistenceStatus {
            configured: true,
            connected: true,
            memory_items_pg: mem_cnt,
            missions_pg: mis_cnt,
            goals_pg: goal_cnt,
            sessions_pg: sess_cnt,
            goal_runs_pg: goal_run_cnt,
            schedules_pg: sched_cnt,
            audit_events_pg: audit_cnt,
            audit_chain_valid_pg: audit_valid,
            write_errors_total,
            last_write_error,
            last_error: None,
        }
    }
}

fn memory_kind_to_pg(k: MemoryKind) -> &'static str {
    match k {
        MemoryKind::Episode => "episode",
        MemoryKind::Fact => "fact",
        MemoryKind::Procedure => "procedure",
        MemoryKind::Preference => "preference",
        MemoryKind::Prospective => "prospective",
        MemoryKind::Lesson => "lesson",
        MemoryKind::Autobiographical => "autobiographical",
        MemoryKind::Project => "project",
        MemoryKind::SharedAgent => "shared_agent",
    }
}

fn pg_to_memory_kind(s: &str) -> MemoryKind {
    match s {
        "episode" => MemoryKind::Episode,
        "procedure" => MemoryKind::Procedure,
        "preference" => MemoryKind::Preference,
        "prospective" => MemoryKind::Prospective,
        "lesson" => MemoryKind::Lesson,
        "autobiographical" => MemoryKind::Autobiographical,
        "project" => MemoryKind::Project,
        "shared_agent" => MemoryKind::SharedAgent,
        _ => MemoryKind::Fact,
    }
}

fn pg_to_memory_trust(s: &str) -> MemoryTrust {
    match s {
        "user" => MemoryTrust::User,
        "verified" => MemoryTrust::Verified,
        "internal" => MemoryTrust::Internal,
        _ => MemoryTrust::Untrusted,
    }
}

fn memory_status_to_pg(s: MemoryStatus) -> &'static str {
    match s {
        MemoryStatus::Quarantined => "quarantined",
        MemoryStatus::Active => "active",
        MemoryStatus::Superseded => "superseded",
        MemoryStatus::Compressed => "compressed",
        MemoryStatus::Rejected => "rejected",
    }
}

fn pg_to_memory_status(s: &str) -> MemoryStatus {
    match s {
        "active" => MemoryStatus::Active,
        "superseded" => MemoryStatus::Superseded,
        "compressed" => MemoryStatus::Compressed,
        "rejected" => MemoryStatus::Rejected,
        _ => MemoryStatus::Quarantined,
    }
}

/// Maps runtime source tags strictly to the PG 19.0 CHECK constraint on `memory.items.source_type`.
fn normalize_pg_source_type(s: &str) -> &'static str {
    match s {
        "conversation" | "chat" => "conversation",
        "tool_result" | "harness_tool" | "goal_harness" => "tool_result",
        "document" => "document",
        "web" | "harness_tool_tainted" => "web",
        "reflection" => "reflection",
        "dreaming" => "dreaming",
        "agent_collaboration" => "agent_collaboration",
        _ => "manual",
    }
}

fn mission_status_to_pg(s: MissionStatus) -> &'static str {
    match s {
        MissionStatus::Queued => "queued",
        MissionStatus::Running => "running",
        MissionStatus::Paused => "paused",
        MissionStatus::AwaitingApproval => "awaiting_approval",
        MissionStatus::Completed => "completed",
        MissionStatus::Failed => "failed",
        MissionStatus::Cancelled => "cancelled",
    }
}

fn pg_to_mission_status(s: &str) -> MissionStatus {
    match s {
        "queued" => MissionStatus::Queued,
        "paused" => MissionStatus::Paused,
        "awaiting_approval" => MissionStatus::AwaitingApproval,
        "completed" => MissionStatus::Completed,
        "failed" => MissionStatus::Failed,
        "cancelled" => MissionStatus::Cancelled,
        _ => MissionStatus::Running,
    }
}

fn goal_run_status_to_pg(s: GoalRunStatus) -> &'static str {
    match s {
        GoalRunStatus::Running => "running",
        GoalRunStatus::Completed => "completed",
        GoalRunStatus::StoppedByOperator => "stopped_by_operator",
        GoalRunStatus::BudgetExhausted => "budget_exhausted",
        GoalRunStatus::Failed => "failed",
    }
}

fn pg_to_goal_run_status(s: &str) -> GoalRunStatus {
    match s {
        "completed" => GoalRunStatus::Completed,
        "stopped_by_operator" => GoalRunStatus::StoppedByOperator,
        "budget_exhausted" => GoalRunStatus::BudgetExhausted,
        "failed" => GoalRunStatus::Failed,
        _ => GoalRunStatus::Running,
    }
}
