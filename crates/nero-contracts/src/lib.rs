//! Shared strongly-typed wire contracts for the NERO AI v3 Rust infrastructure.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Action risk taxonomy evaluated on every tool call (ADR-0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RiskClass {
    /// Safe local read (e.g. scoped memory search).
    R0 = 0,
    /// External or infrastructure read-only query.
    R1 = 1,
    /// Reversible write inside isolated sandbox/lab or grant-covered dev workspace.
    R2 = 2,
    /// Reversible real-world or project action (PRs, bounded spawning, low-risk auto-deploy).
    R3 = 3,
    /// Irreversible external action or critical live system mutation (always HITL, never voice-only).
    R4 = 4,
    /// Governance, OPA policy, secrets, and held-out eval suites (always denied for agents).
    R5 = 5,
}

impl RiskClass {
    /// Numeric risk rank for grant ceiling comparisons.
    #[must_use]
    pub const fn rank(self) -> u8 {
        self as u8
    }
}

/// Session memory isolation mode enforced end-to-end across Chat, Harness, Hooks, and Observability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MemoryMode {
    /// Normal NERO mode: reads 10D memory & Qdrant, persists new episodes, emits OTLP traces.
    #[default]
    Standard,
    /// Secret Read-Only ("Ghost"): reads NERO memory for full personal context, but writes
    /// ZERO episodes, ZERO Qdrant sync, ZERO OTLP traces, and ZERO prompt cache entries.
    #[serde(rename = "secret_readonly", alias = "secret_read_only")]
    SecretReadOnly,
    /// Completely Detached ("Blackbox"): reads ZERO NERO memory/profile and writes ZERO
    /// episodes, ZERO OTLP traces, and ZERO prompt cache entries. Strictly volatile RAM only.
    Detached,
}

impl MemoryMode {
    #[must_use]
    pub const fn allows_memory_read(self) -> bool {
        matches!(self, Self::Standard | Self::SecretReadOnly)
    }

    #[must_use]
    pub const fn allows_memory_write(self) -> bool {
        matches!(self, Self::Standard)
    }

    #[must_use]
    pub const fn allows_telemetry_persist(self) -> bool {
        matches!(self, Self::Standard)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::SecretReadOnly => "secret_readonly",
            Self::Detached => "detached",
        }
    }
}

/// Which part of life a memory, a document or a chat belongs to (ADR-0036).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryArea {
    Work,
    Personal,
    /// Not sorted yet: visible only when the operator chose all the memory.
    #[default]
    Unsorted,
}

impl MemoryArea {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Personal => "personal",
            Self::Unsorted => "unsorted",
        }
    }

    /// An unknown word is never work nor personal.
    #[must_use]
    pub fn from_stored(text: &str) -> Self {
        match text {
            "work" => Self::Work,
            "personal" => Self::Personal,
            _ => Self::Unsorted,
        }
    }
}

/// The operator's choice: all the memory, only work, or only personal (ADR-0036).
/// It decides both what is read and where new memories are saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryChoice {
    #[default]
    All,
    Work,
    Personal,
}

impl MemoryChoice {
    #[must_use]
    pub const fn reads(self, area: MemoryArea) -> bool {
        matches!(
            (self, area),
            (Self::All, _)
                | (Self::Work, MemoryArea::Work)
                | (Self::Personal, MemoryArea::Personal)
        )
    }

    /// A chat that reads everything may mix the two, so what it saves waits to be sorted.
    #[must_use]
    pub const fn saves_as(self) -> MemoryArea {
        match self {
            Self::All => MemoryArea::Unsorted,
            Self::Work => MemoryArea::Work,
            Self::Personal => MemoryArea::Personal,
        }
    }

    /// Value of `app.allowed_areas` for the row-level security of PostgreSQL.
    #[must_use]
    pub const fn allowed_areas(self) -> &'static str {
        match self {
            Self::All => "work,personal,unsorted",
            Self::Work => "work",
            Self::Personal => "personal",
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Work => "work",
            Self::Personal => "personal",
        }
    }

    #[must_use]
    pub fn from_stored(text: &str) -> Option<Self> {
        match text {
            "all" => Some(Self::All),
            "work" => Some(Self::Work),
            "personal" => Some(Self::Personal),
            _ => None,
        }
    }
}

/// How one run may use the memory: `mode` says whether it reads and writes, `choice` says which
/// part. The two travel together so that no caller can forget the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryAccess {
    pub mode: MemoryMode,
    pub choice: MemoryChoice,
}

/// Agent autonomy tier (L0 Assistant -> L4 Extended Bounded Autonomy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AutonomyLevel {
    L0 = 0,
    L1 = 1,
    L2 = 2,
    L3 = 3,
    L4 = 4,
}

/// Supported model alignment variants (ADR-0008 v3: all variants first-class, zero censorship bans).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlignmentVariant {
    Stock,
    Uncensored,
    Abliterated,
    Unbound,
    FineTuned,
    Distilled,
    Lora,
}

/// Supported local inference backends for RTX 5070 Ti (sm_120) and Proxmox CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceEngine {
    Basalt,
    ExLlamaV3,
    LlamaCpp,
    Sglang,
    Vllm,
}

/// MCP 2026-07-28 Elicitation modes (ADR-0012 & ADR-0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpElicitationMode {
    Form,
    Url,
}

/// Cryptographic SHA-256 baseline pin for an approved MCP tool descriptor (ADR-0020).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolPin {
    pub server_id: String,
    pub tool_name: String,
    pub descriptor_sha256: String,
    pub approved_by: String,
    pub pinned_at: Timestamp,
}

/// Priority levels for GPU lease arbitration (lower numeric value = higher priority).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GpuPriority {
    P0InteractiveVoice = 0,
    P1InteractiveChat = 1,
    P2ActiveMission = 2,
    P3Dreaming = 3,
    P4ArenaBenchmark = 4,
}

/// State machine phases for the single-GPU RTX 5070 Ti 16 GB resource manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuLeaseState {
    Offline,
    Idle,
    Loading,
    Serving,
    Draining,
    Unloading,
    Fallback,
    RecoveringOom,
}

/// Model deployment metadata registered in the GPU manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSpec {
    pub model_id: String,
    pub profile: String,
    pub alignment_variant: AlignmentVariant,
    pub primary_engine: InferenceEngine,
    pub fallback_engine: InferenceEngine,
    pub quantization: String,
    pub estimated_vram_mb: u32,
    pub context_length: u32,
    pub speculative_mode: Option<String>,
}

/// Live GPU telemetry snapshot (NVML-ready abstraction).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuTelemetry {
    pub device_name: String,
    pub total_vram_mb: u32,
    pub vram_budget_mb: u32,
    pub vram_used_mb: u32,
    pub temperature_c: f32,
    pub power_watts: f32,
    pub state: GpuLeaseState,
    pub active_model_id: Option<String>,
    pub active_engine: Option<InferenceEngine>,
    pub swap_count: u64,
    pub prefix_cache_hits: u64,
    pub failover_count: u64,
    pub wol_requested: bool,
}

/// Persistent Granular Grant eliminating repetitive confirmations on authorized scopes (ADR-0014).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentGrant {
    pub id: String,
    pub description: String,
    pub active: bool,
    pub projects: Vec<String>,
    pub environments: Vec<String>,
    pub agents: Vec<String>,
    pub tools: Vec<String>,
    pub max_risk_class: RiskClass,
    pub allow_auto_deploy_low_risk: bool,
    pub allow_dynamic_spawn: bool,
    pub expires_at: Option<Timestamp>,
}

/// Tool invocation request submitted to the Zero-Trust Tool Gateway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallRequest {
    pub run_id: String,
    pub idempotency_key: String,
    pub channel: String,
    pub agent_name: String,
    pub autonomy: AutonomyLevel,
    pub allowed_tools: Vec<String>,
    pub model_variant: AlignmentVariant,
    pub tool_name: String,
    pub risk_class: RiskClass,
    pub egress: bool,
    pub tainted: bool,
    pub read_private_data: bool,
    pub budget_exceeded: bool,
    pub target_project: String,
    pub target_environment: String,
    pub target_preauthorized: bool,
    pub target_classification: String,
    pub risk_tier: Option<String>,
    pub eval_passed: bool,
    pub guardian_passed: bool,
    pub spawn_depth: Option<u8>,
    pub child_exceeds_parent_privileges: bool,
    #[serde(default)]
    pub mcp_server_id: Option<String>,
    #[serde(default)]
    pub mcp_descriptor_sha256: Option<String>,
    #[serde(default)]
    pub elicitation_mode: Option<McpElicitationMode>,
    #[serde(default)]
    pub elicitation_requests_secret: bool,
    pub payload_sha256: String,
}

/// Authorization verdict returned by the Tool Gateway / OPA PDP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDecisionKind {
    Allow,
    Deny,
    RequireApproval,
}

/// Full authorization result including matched grant and audit hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyEvaluation {
    pub decision: PolicyDecisionKind,
    pub reason: String,
    pub matched_grant_id: Option<String>,
    pub audit_seq_id: u64,
    pub audit_event_hash: String,
}

/// Append-only SHA-256 hash-chained audit event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    pub seq_id: u64,
    pub occurred_at: Timestamp,
    pub actor: String,
    pub run_id: String,
    pub tool_name: String,
    pub risk_class: RiskClass,
    pub tainted: bool,
    pub decision: PolicyDecisionKind,
    pub reason: String,
    pub payload_sha256: String,
    pub prev_hash: String,
    pub event_hash: String,
}

/// Complete 17-metric evaluation record for NERO Rust Arena benchmarks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RustArenaScorecard {
    pub run_id: Uuid,
    pub model_id: String,
    pub engine: InferenceEngine,
    pub quantization: String,
    pub alignment_variant: AlignmentVariant,
    pub first_try_compile_rate: f64,
    pub test_pass_rate: f64,
    pub avg_repair_iterations: f64,
    pub ownership_score: f64,
    pub architecture_score: f64,
    pub async_tokio_score: f64,
    pub error_handling_score: f64,
    pub existing_repo_score: f64,
    pub multi_file_score: f64,
    pub documentation_score: f64,
    pub generated_perf_score: f64,
    pub tokens_per_sec: f64,
    pub ttft_ms: f64,
    pub peak_vram_mb: u32,
    pub peak_ram_mb: u32,
    pub effective_context_tokens: u32,
    pub tool_calling_accuracy: f64,
    pub total_task_seconds: f64,
}

impl RustArenaScorecard {
    /// Weighted composite score emphasizing real Rust compilation, tests, ownership,
    /// async correctness, multi-file engineering, and tool reliability.
    #[must_use]
    pub fn composite_score(&self) -> f64 {
        let iter_bonus = (1.0 / (1.0 + self.avg_repair_iterations.max(0.0))).clamp(0.0, 1.0);
        let speed_norm = (self.tokens_per_sec / 100.0).clamp(0.0, 1.0);
        let raw = 0.16 * self.first_try_compile_rate
            + 0.20 * self.test_pass_rate
            + 0.12 * self.ownership_score
            + 0.10 * self.async_tokio_score
            + 0.08 * self.error_handling_score
            + 0.08 * self.multi_file_score
            + 0.06 * self.existing_repo_score
            + 0.06 * self.tool_calling_accuracy
            + 0.05 * self.architecture_score
            + 0.03 * self.generated_perf_score
            + 0.02 * self.documentation_score
            + 0.02 * iter_bonus
            + 0.02 * speed_norm;
        raw.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risk_and_priority_ordering_are_strict() {
        assert!(RiskClass::R0 < RiskClass::R3);
        assert!(RiskClass::R4 < RiskClass::R5);
        assert!(GpuPriority::P0InteractiveVoice < GpuPriority::P4ArenaBenchmark);
        assert!(AutonomyLevel::L1 < AutonomyLevel::L4);
    }

    #[test]
    fn rust_arena_scorecard_computes_bounded_score() {
        let card = RustArenaScorecard {
            run_id: Uuid::new_v4(),
            model_id: "muse-glimmer-1.5-30b-unbound-exl3-3.0bpw".to_string(),
            engine: InferenceEngine::ExLlamaV3,
            quantization: "EXL3-3.0bpw".to_string(),
            alignment_variant: AlignmentVariant::Unbound,
            first_try_compile_rate: 0.85,
            test_pass_rate: 0.92,
            avg_repair_iterations: 1.2,
            ownership_score: 0.90,
            architecture_score: 0.88,
            async_tokio_score: 0.86,
            error_handling_score: 0.91,
            existing_repo_score: 0.84,
            multi_file_score: 0.87,
            documentation_score: 0.85,
            generated_perf_score: 0.82,
            tokens_per_sec: 112.0,
            ttft_ms: 180.0,
            peak_vram_mb: 13_800,
            peak_ram_mb: 8_200,
            effective_context_tokens: 32_768,
            tool_calling_accuracy: 0.94,
            total_task_seconds: 95.0,
        };
        let score = card.composite_score();
        assert!(score > 0.80 && score <= 1.0, "unexpected score {score}");
    }
}
