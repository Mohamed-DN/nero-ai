//! NERO AI v4.0 — 100% Rust Axum Control Plane & Mission Control Server (`nero-apid`).
//!
//! Unifies the entire NERO OS into a single compiled, memory-safe, zero-GC Rust workspace:
//! - Mission Control v4.0 HTML UI + REST + SSE + Prometheus `/metrics` + W3C `traceparent`
//! - Live Zero-Trust Tool & MCP 2026-07-28 Gateway (OPA v1 + Valkey 9 + Anti-SSRF + CaMeL)
//! - Single-GPU RTX 5070 Ti 16 GB Lease Manager + OpenAI-Compatible Model Router
//! - 10D Bi-Temporal Memory + HippoRAG 2 PPR + JetBrains Observation Masking + Claim-Check
//! - World Model + Persistent Goals + Bounded Spawner + MAST Guard + 11-Stage RSI + Dreaming + Arenas

pub mod observability;

use crate::observability::{
    AiTelemetryPoint, ObservabilityEngine, OpenInferenceSpan, PortalEndpointStatus,
    VectorSearchReq, VectorSyncReport,
};
use axum::{
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, patch, post, put},
    Json, Router,
};
use jiff::Timestamp;
use nero_cognitive::{
    AgentSpawner, EphemeralAgentSpec, Goal, GoalHorizon, GoalManager, GoalStatus, InitiativePolicy,
    MastRuntimeGuard, MissionBudget, ReflexDecision, ReflexRouter, SpawnParams, WorldModel,
    WorldNode, WorldNodeType,
};
use nero_contracts::{AutonomyLevel, McpToolPin, PersistentGrant, RiskClass};
use nero_evolution::{
    DreamingEngine, DreamingSession, DreamingTrigger, IndependentEvaluator, ModelArena,
    RecursiveSelfImprovementEngine, SkillFactory,
};
use nero_gpu_manager::{probe_nvidia_smi, GpuResourceManager, HardwareGpuSample};
use nero_harness::{
    dispatch_tool_with_hooks, GoalRun, HookEvaluation, HookInvocation, HookSpec, HookVerdictKind,
    NeroHarness, StartGoalRequest, ToolDispatchRequest, ToolDispatchResult,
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
    watcher::ForensicIncident,
    NeroSentinelEngine,
};
use nero_tool_gateway::{egress::EgressDecision, AuditVerification, ToolGateway};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, RwLock,
};
use uuid::Uuid;

const MISSION_CONTROL_HTML: &str = include_str!("static/index.html");
const PUBLIC_SITE_HTML: &str = include_str!("../../../site/index.html");
pub const VERSION: &str = "0.7.0";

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
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Unified Rust runtime state powering `nero-apid`.
pub struct NeroControlPlane {
    pub gateway: Arc<ToolGateway>,
    pub gpu: Arc<GpuResourceManager>,
    pub router: Arc<ModelRouter>,
    pub memory: PermanentMemoryEngine,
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
    pub sentinel: NeroSentinelEngine,
    pub harness: NeroHarness,
    pub observability: ObservabilityEngine,
    database_addr: Option<String>,
    missions: RwLock<HashMap<String, Mission>>,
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
        let state = Self {
            gateway,
            gpu,
            router,
            memory: PermanentMemoryEngine::new(true),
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
            sentinel: NeroSentinelEngine::new(),
            harness: NeroHarness::new(),
            observability: ObservabilityEngine::from_env(),
            database_addr,
            missions: RwLock::new(HashMap::new()),
            http_requests_total: AtomicU64::new(0),
        };
        state.seed_bootstrap_state();
        state
    }

    /// Checks live TCP reachability of the configured PostgreSQL 18 datastore.
    pub async fn check_postgres_reachable(&self) -> bool {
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

        for (key, ntype, name) in [
            ("host:proxmox", WorldNodeType::Server, "Proxmox VE"),
            ("vm:vm-data", WorldNodeType::Vm, "vm-data (PG18 + Valkey 9)"),
            ("vm:vm-control", WorldNodeType::Vm, "vm-control (Rust OS)"),
            ("db:nero-pg18", WorldNodeType::Database, "PostgreSQL 18"),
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
                status: "healthy".to_string(),
            });
        }
        self.world.link("vm:vm-data", "runs_on", "host:proxmox");
        self.world.link("db:nero-pg18", "runs_on", "vm:vm-data");
        self.world
            .link("vm:vm-control", "depends_on", "db:nero-pg18");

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
            "nero:v4-rust-launch",
            "NERO AI v4.0 launched as a 100% Rust-First Autonomous Intelligence OS with Valkey 9, PG18 FORCE RLS, OPA v1, CaMeL, MCP 2026-07-28, and Observation Masking.",
            MemoryTrust::User,
        );
        milestone.source_type = "manual".to_string();
        milestone.source_ref = "bootstrap:v4-rust".to_string();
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

#[derive(Debug, Deserialize)]
struct CreateMissionReq {
    title: String,
    objective: String,
    assigned_agent: Option<String>,
    priority: Option<u8>,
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
struct WatchLogReq {
    target: String,
    lines: Vec<String>,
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
}

#[derive(Debug, Deserialize)]
struct NeroChatReq {
    message: String,
    /// `"auto"` uses ReflexRouter; or explicit `"general"`, `"coder"`, `"reflex"`.
    #[serde(default = "default_chat_profile")]
    profile: String,
    #[serde(default)]
    temperature: Option<f64>,
    #[serde(default)]
    max_tokens: Option<u32>,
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
        .route("/metrics", get(metrics_handler))
        .route("/api/v1/health", get(health_handler))
        .route("/api/v1/overview", get(overview_handler))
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
        .route("/api/v1/memory/items", get(list_memory).post(ingest_memory))
        .route("/api/v1/memory/search", post(search_memory))
        .route("/api/v1/memory/ppr-search", post(ppr_search_memory))
        .route("/api/v1/context/mask-observations", post(mask_observations))
        .route("/api/v1/artifacts/claim-check", post(pack_claim_check))
        .route("/api/v1/agents/reflex", post(classify_reflex))
        .route("/api/v1/agents/spawn", post(spawn_specialist))
        .route("/api/v1/chat", post(autonomous_chat))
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
        .route("/api/v1/sentinel/forecast", post(sentinel_forecast))
        .route("/api/v1/sentinel/watch-log", post(sentinel_watch_log))
        .route("/api/v1/sentinel/sql-guard", post(sentinel_sql_guard))
        .route("/api/v1/sentinel/hypopg-evaluate", post(sentinel_hypopg))
        .route("/api/v1/sentinel/ralph/decide", post(sentinel_ralph))
        .route("/api/v1/sentinel/sql-packs", get(sentinel_sql_packs))
        .route("/api/v1/sentinel/chaos/plan", post(sentinel_chaos_plan))
        .route("/api/v1/sentinel/proxmox/status", get(sentinel_proxmox))
        .route(
            "/api/v1/harness/hooks",
            get(harness_list_hooks).post(harness_register_hook),
        )
        .route("/api/v1/harness/hooks/fire", post(harness_fire_hook))
        .route(
            "/api/v1/harness/tools/dispatch",
            post(harness_dispatch_tool),
        )
        .route(
            "/api/v1/harness/goals",
            get(harness_list_goals).post(harness_start_goal),
        )
        .route("/api/v1/harness/goals/{id}", get(harness_get_goal))
        .route("/api/v1/harness/goals/{id}/step", post(harness_step_goal))
        .route("/api/v1/harness/goals/{id}/stop", post(harness_stop_goal))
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

async fn metrics_handler(State(st): State<Arc<NeroControlPlane>>) -> String {
    let gw_metrics = st.gateway.prometheus_metrics().await;
    let gpu_metrics = st.gpu.prometheus_metrics().await;
    let rtr_metrics = st.router.prometheus_metrics();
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
         {gw_metrics}{gpu_metrics}{rtr_metrics}",
        st.http_requests_total.load(Ordering::Relaxed),
        st.list_missions().len(),
        st.artifacts.count(),
        st.sentinel.watcher.list_incidents().len(),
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
            "admin_auth_enabled": !st.gateway.verify_admin_headers(&HeaderMap::new()),
        },
        "gpu": gpu,
        "counts": {
            "missions": missions.len(),
            "goals": goals.len(),
            "world_nodes": st.world.list_nodes().len(),
            "memories": memories_len,
            "skills": st.skills.list_skills().len(),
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
            "hooks_registered": st.harness.hooks.list().len(),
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
    Json(req): Json<CreateMissionReq>,
) -> (StatusCode, Json<Mission>) {
    let routed = ReflexRouter::classify(&req.objective);
    let now = Timestamp::now();
    let mission = Mission {
        id: Uuid::new_v4().to_string(),
        title: req.title,
        objective: req.objective,
        assigned_agent: req.assigned_agent.unwrap_or(routed.target_agent),
        status: MissionStatus::Running,
        priority: req.priority.unwrap_or(5).clamp(1, 10),
        reflex_queue: routed.target_queue,
        category: routed.category,
        created_at: now,
        updated_at: now,
    };
    st.missions
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(mission.id.clone(), mission.clone());
    (StatusCode::CREATED, Json(mission))
}

async fn control_mission(
    State(st): State<Arc<NeroControlPlane>>,
    Path((id, action)): Path<(String, String)>,
) -> Result<Json<Mission>, StatusCode> {
    let next_status = match action.as_str() {
        "pause" => MissionStatus::Paused,
        "resume" => MissionStatus::Running,
        "cancel" => MissionStatus::Cancelled,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let mut g = st.missions.write().unwrap_or_else(|e| e.into_inner());
    let m = g.get_mut(&id).ok_or(StatusCode::NOT_FOUND)?;
    m.status = next_status;
    m.updated_at = Timestamp::now();
    Ok(Json(m.clone()))
}

async fn reprioritize_mission(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
    Json(req): Json<PriorityReq>,
) -> Result<Json<Mission>, StatusCode> {
    let mut g = st.missions.write().unwrap_or_else(|e| e.into_inner());
    let m = g.get_mut(&id).ok_or(StatusCode::NOT_FOUND)?;
    m.priority = req.priority.clamp(1, 10);
    m.updated_at = Timestamp::now();
    Ok(Json(m.clone()))
}

async fn list_goals(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<Goal>> {
    Json(st.goals.list_goals())
}

async fn create_goal(
    State(st): State<Arc<NeroControlPlane>>,
    Json(goal): Json<Goal>,
) -> (StatusCode, Json<Goal>) {
    (StatusCode::CREATED, Json(st.goals.create_goal(goal)))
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
    st.goals
        .authorize_goal(&id, "admin", req.initiative_policy)
        .map(Json)
        .map_err(|_| StatusCode::NOT_FOUND)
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

async fn list_memory(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<MemoryItem>> {
    Json(st.memory.list_items())
}

async fn ingest_memory(
    State(st): State<Arc<NeroControlPlane>>,
    Json(item): Json<MemoryItem>,
) -> (StatusCode, Json<MemoryItem>) {
    (StatusCode::CREATED, Json(st.memory.ingest(item)))
}

async fn search_memory(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<MemorySearchReq>,
) -> Json<Vec<MemorySearchResult>> {
    Json(st.memory.hybrid_search(
        &req.query,
        &req.allowed_scopes,
        req.allow_private,
        None,
        req.limit,
    ))
}

async fn ppr_search_memory(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<MemorySearchReq>,
) -> Json<Vec<MemorySearchResult>> {
    Json(st.memory.multi_hop_ppr_search(
        &req.query,
        &req.allowed_scopes,
        req.allow_private,
        req.limit,
    ))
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
    if let Some(sample) = probe_nvidia_smi().await {
        st.gpu
            .update_hardware_sensors(sample.temperature_c, sample.power_watts)
            .await;
        return Json(sample);
    }
    let tel = st.gpu.telemetry().await;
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
    })
}

async fn autonomous_chat(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<NeroChatReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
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

    let scopes = vec!["global".to_string(), "shared:agents".to_string()];
    let hits = st
        .memory
        .multi_hop_ppr_search(&req.message, &scopes, false, 3);
    let citations: Vec<String> = hits.iter().map(|h| h.citation.clone()).collect();
    let mem_context = if hits.is_empty() {
        "No prior memory hits.".to_string()
    } else {
        hits.iter()
            .map(|h| format!("- {} ({}): {}", h.item.subject, h.citation, h.item.content))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let system_prompt = format!(
        "You are NERO AI v{VERSION}, a personal autonomous Rust OS assistant (active agent: {}). \
         Ground answers concisely using retrieved memory when relevant:\n{mem_context}",
        reflex.target_agent
    );

    let completion_req = ChatCompletionRequest {
        model: profile.clone(),
        messages: vec![
            serde_json::json!({ "role": "system", "content": system_prompt }),
            serde_json::json!({ "role": "user", "content": req.message }),
        ],
        temperature: req.temperature.or(Some(0.2)),
        max_tokens: req.max_tokens.or(Some(2048)),
    };

    let raw = st
        .router
        .route_chat_completion(&completion_req)
        .await
        .map_err(|(code, msg)| (code, Json(serde_json::json!({ "error": msg }))))?;

    let raw_content = raw["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default();
    let reply = if !raw_content.trim().is_empty() {
        raw_content.to_string()
    } else {
        raw["choices"][0]["message"]["reasoning_content"]
            .as_str()
            .or_else(|| raw["choices"][0]["message"]["reasoning"].as_str())
            .unwrap_or_default()
            .to_string()
    };

    let mut episode = MemoryItem::new(
        MemoryKind::Episode,
        format!("chat:{profile}"),
        format!(
            "User: {} | NERO: {}",
            req.message,
            reply.chars().take(240).collect::<String>()
        ),
        MemoryTrust::User,
    );
    episode.source_type = "chat".to_string();
    episode.source_ref = format!("agent:{}", reflex.target_agent);
    let _ = st.memory.ingest(episode);

    let latency_ms = started.elapsed().as_millis() as u64;
    let prompt_tokens = raw["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
    let completion_tokens = raw["usage"]["completion_tokens"].as_u64().unwrap_or(0);
    let fallback_tps = if latency_ms > 0 {
        (completion_tokens as f64) / (latency_ms as f64 / 1000.0)
    } else {
        0.0
    };
    let tps = raw["timings"]["predicted_per_second"]
        .as_f64()
        .unwrap_or(fallback_tps);
    st.observability.record_ai_sample(AiTelemetryPoint {
        recorded_at: Timestamp::now(),
        event_kind: "chat".to_string(),
        profile: profile.clone(),
        routed_agent: reflex.target_agent.clone(),
        latency_ms,
        prompt_tokens,
        completion_tokens,
        tokens_per_sec: (tps * 100.0).round() / 100.0,
        memory_citations: citations.len(),
        success: true,
    });
    let span_name = format!("nero.chat.{profile}");
    st.observability
        .emit_openinference_span(OpenInferenceSpan {
            span_name: &span_name,
            openinference_kind: "LLM",
            model_name: &profile,
            input_preview: &req.message,
            output_preview: &reply,
            latency_ms,
            prompt_tokens,
            completion_tokens,
        })
        .await;

    Ok(Json(serde_json::json!({
        "reply": reply,
        "profile": profile,
        "routed_agent": reflex.target_agent,
        "memory_citations": citations,
        "latency_ms": latency_ms,
        "tokens_per_sec": (tps * 100.0).round() / 100.0,
        "usage": raw.get("usage").cloned().unwrap_or_else(|| serde_json::json!({})),
    })))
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
    Ok(Json(serde_json::json!({
        "kill_switch": st.gateway.kill_switch_enabled(),
        "reason": req.reason,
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

async fn sentinel_watch_log(
    State(st): State<Arc<NeroControlPlane>>,
    Json(req): Json<WatchLogReq>,
) -> Json<Vec<ForensicIncident>> {
    Json(st.sentinel.watch_logs(&req.target, &req.lines))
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
    Json(req): Json<ChaosPlanReq>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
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
    Json(req): Json<ToolDispatchRequest>,
) -> Json<ToolDispatchResult> {
    let res = dispatch_tool_with_hooks(&st.harness.hooks, &st.gateway, &req).await;
    st.observability.record_hook_eval(!res.allowed);
    let tool_span = format!("nero.tool.{}", req.tool_name);
    let args_str = req.arguments.to_string();
    st.observability
        .emit_openinference_span(OpenInferenceSpan {
            span_name: &tool_span,
            openinference_kind: "TOOL",
            model_name: &req.agent_name,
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
    Json(req): Json<StartGoalRequest>,
) -> (StatusCode, Json<GoalRun>) {
    (StatusCode::CREATED, Json(st.harness.goals.create_run(&req)))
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
    Path(id): Path<String>,
    Json(req): Json<GoalStepReq>,
) -> Result<Json<GoalRun>, StatusCode> {
    st.harness
        .goals
        .step_once(
            &id,
            &st.harness.hooks,
            &st.router,
            &st.memory,
            &req.satisfied_criterion_ids,
        )
        .await
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn harness_stop_goal(
    State(st): State<Arc<NeroControlPlane>>,
    Path(id): Path<String>,
) -> Result<Json<GoalRun>, StatusCode> {
    st.harness
        .goals
        .stop_run(&id)
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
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
) -> Json<serde_json::Value> {
    Json(st.observability.search_qdrant(&st.router, &req).await)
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
            .plan_sandbox_chaos("nero-pg18-core", ChaosScenario::CpuLoadSpike, 15)
            .is_err());
    }
}
