//! NERO AI v0.9.0 — Native Rust Autonomous Agent Harness
//! (Hermes × DeepSeek `dsh` × Best-of-Agent-Harnesses Pure-Rust Synthesis).
//!
//! Architecture:
//! - **3-Tier KV-Cacheable Prompt Compiler (`prompt_compiler.rs` + `SOUL.md`):**
//!   Stable prefix -> Skills Context -> Volatile Memory/Summary.
//! - **DeepSeek Thinking-in-Tool-Use + Parallel Read-Only Tool Fan-Out + Runaway Guard (`agent_loop.rs`):**
//!   Preserves exact `reasoning_content` + `tool_calls`, forwards `reasoning_effort`, runs read-only
//!   tools concurrently via `JoinSet`, and blocks duplicate-call runaway loops.
//! - **Append-Only Session Log, Fork, Compaction & ShareGPT Export (`session_log.rs`):**
//!   DeepSeek `dsh`-style session forking + Hermes middle-window compaction + LoRA trajectory export.
//! - **Built-in tools (`tools.rs`):** `web_search` (SearXNG + fallback), Anti-SSRF `web_fetch`,
//!   `memory_search`, `memory_write`, `skills_list`, `skills_load`, Hermes `skill_create`,
//!   `mcp_list_tools`, `mcp_call`, `sql_inspect`, `workspace_list`, `workspace_read`.
//! - **Database tools (`database_tools.rs`):** what Sentinel knows; a change is only proposed.
//! - **9 Lifecycle Hooks (`hooks.rs`):** including `BuiltinMemoryIsolationGuard` (Ghost & Blackbox).
//! - **Native Cron Scheduler (`scheduler.rs`)** + **Non-Stop `/goal` Engine (`goal_loop.rs`)**.

pub mod agent_loop;
pub mod database_tools;
pub mod goal_loop;
pub mod hooks;
pub mod mcp_bridge;
pub mod prompt_compiler;
pub mod scheduler;
pub mod session_log;
pub mod skills_loader;
pub mod tools;
pub mod wasm_sandbox;

pub use agent_loop::{
    recalls_outside_text, run_agent_turn, AgentTurnInput, AgentTurnOutput, EphemeralTurn,
    ToolTraceEntry,
};
pub use database_tools::{Asker, DatabaseTools};
pub use goal_loop::{
    AcceptanceCriterion, CriterionProof, GoalCheckpoint, GoalHarnessEngine, GoalRun, GoalRunStatus,
    StartGoalRequest,
};
pub use hooks::{
    HookEngine, HookEvaluation, HookEvent, HookHandler, HookInvocation, HookSpec, HookVerdictKind,
};
pub use mcp_bridge::{
    dispatch_and_execute_tool, dispatch_tool_with_hooks, ToolDispatchRequest, ToolDispatchResult,
};
pub use prompt_compiler::{CompiledPrompt, PromptCompiler};
pub use scheduler::{
    cron_matches_timestamp, next_matching_utc, validate_cron_expr, CreateScheduleRequest,
    HarnessScheduler, ScheduledJob,
};
pub use session_log::{
    CompactionReport, HarnessSession, SessionEvent, SessionEventInput, SessionLogStore,
    SessionSearchHit, SessionSummary,
};
pub use skills_loader::{LoadedSkill, SkillCatalog};
pub use tools::{compute_descriptor_sha256, McpServerConfig, ToolDescriptor, ToolExecutor};
pub use wasm_sandbox::{execute_wasm_sandbox, WasmExecRequest, WasmExecResult};

use std::sync::Arc;

/// Unified pure-Rust facade combining Hooks, Real Tool Executor, Disk/Learned Skills,
/// Session Fork/Compaction/ShareGPT Store, Cron Scheduler & `/goal` Engine.
pub struct NeroHarness {
    pub hooks: Arc<HookEngine>,
    pub goals: GoalHarnessEngine,
    pub tools: Arc<ToolExecutor>,
    pub skills: Arc<SkillCatalog>,
    pub sessions: Arc<SessionLogStore>,
    pub scheduler: HarnessScheduler,
}

impl NeroHarness {
    #[must_use]
    pub fn new() -> Self {
        let sessions = Arc::new(SessionLogStore::new());
        Self {
            hooks: Arc::new(HookEngine::new()),
            goals: GoalHarnessEngine::new(),
            tools: Arc::new(ToolExecutor::from_env_with_sessions(Arc::clone(&sessions))),
            skills: Arc::new(SkillCatalog::from_env_or_default()),
            sessions,
            scheduler: HarnessScheduler::new(),
        }
    }
}

impl Default for NeroHarness {
    fn default() -> Self {
        Self::new()
    }
}
