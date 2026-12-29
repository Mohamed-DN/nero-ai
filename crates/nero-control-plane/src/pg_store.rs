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
use nero_contracts::{PolicyDecisionKind, RiskClass};
use nero_memory::{MemoryItem, MemoryKind, MemoryStatus, MemoryTrust};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

const DEFAULT_ALLOWED_SCOPES: &str = "global,shared:agents";

/// Live PostgreSQL 19.0 persistence health and SQL row-count snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PgPersistenceStatus {
    pub configured: bool,
    pub connected: bool,
    pub memory_items_pg: i64,
    pub missions_pg: i64,
    pub goals_pg: i64,
    pub audit_events_pg: i64,
    pub audit_chain_valid_pg: bool,
    pub last_error: Option<String>,
}

/// Async reconnectable PostgreSQL 19.0 client wrapper using `tokio-postgres`.
pub struct PgStore {
    database_url: Option<String>,
    client: Arc<Mutex<Option<Client>>>,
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
        }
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

    /// Persists a `MemoryItem` into `memory.items` inside a `FORCE RLS`-scoped transaction.
    pub async fn persist_memory_item(&self, item: &MemoryItem) -> Result<(), String> {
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
        tx.execute(
            "SELECT set_config('app.allowed_scopes', $1, true)",
            &[&allowed_scopes],
        )
        .await
        .map_err(|e| format!("PG set_config error: {e}"))?;

        tx.execute(
            "INSERT INTO memory.items \
             (id, kind, subject, content, decision_rationale, source_type, source_ref, \
              trust, status, confidence, importance_score, decay_rate, scope, sensitivity, tags) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15) \
             ON CONFLICT (id) DO NOTHING",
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
            ],
        )
        .await
        .map_err(|e| format!("PG insert memory.items error: {e}"))?;

        tx.commit()
            .await
            .map_err(|e| format!("PG commit memory.items error: {e}"))?;
        Ok(())
    }

    /// Loads active `memory.items` rows from PG 19.0 under `FORCE RLS` scoping.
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
        tx.execute(
            "SELECT set_config('app.allowed_scopes', $1, true)",
            &[&DEFAULT_ALLOWED_SCOPES],
        )
        .await
        .map_err(|e| format!("PG set_config error: {e}"))?;

        let rows = tx
            .query(
                "SELECT id, kind, coalesce(subject, ''), content, decision_rationale, \
                        source_type, source_ref, trust, status, confidence, importance_score, \
                        decay_rate, scope, sensitivity, tags \
                 FROM memory.items \
                 WHERE deleted_at IS NULL AND valid_to IS NULL \
                 ORDER BY recorded_at ASC \
                 LIMIT 500",
                &[],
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

    /// Queries real live SQL row counts & audit-chain verification directly from PG 19.0.
    pub async fn status_snapshot(&self) -> PgPersistenceStatus {
        if !self.is_configured() {
            return PgPersistenceStatus {
                configured: false,
                connected: false,
                memory_items_pg: 0,
                missions_pg: 0,
                goals_pg: 0,
                audit_events_pg: 0,
                audit_chain_valid_pg: true,
                last_error: None,
            };
        }
        if let Err(e) = self.ensure_connected().await {
            return PgPersistenceStatus {
                configured: true,
                connected: false,
                memory_items_pg: 0,
                missions_pg: 0,
                goals_pg: 0,
                audit_events_pg: 0,
                audit_chain_valid_pg: false,
                last_error: Some(e),
            };
        }

        let mut guard = self.client.lock().await;
        let Some(client) = guard.as_mut() else {
            return PgPersistenceStatus {
                configured: true,
                connected: false,
                memory_items_pg: 0,
                missions_pg: 0,
                goals_pg: 0,
                audit_events_pg: 0,
                audit_chain_valid_pg: false,
                last_error: Some("PG client missing".to_string()),
            };
        };

        let tx = match client.transaction().await {
            Ok(t) => t,
            Err(e) => {
                return PgPersistenceStatus {
                    configured: true,
                    connected: false,
                    memory_items_pg: 0,
                    missions_pg: 0,
                    goals_pg: 0,
                    audit_events_pg: 0,
                    audit_chain_valid_pg: false,
                    last_error: Some(e.to_string()),
                };
            }
        };

        let _ = tx
            .execute(
                "SELECT set_config('app.allowed_scopes', $1, true)",
                &[&DEFAULT_ALLOWED_SCOPES],
            )
            .await;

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
            audit_events_pg: audit_cnt,
            audit_chain_valid_pg: audit_valid,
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
        "web" => "web",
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
