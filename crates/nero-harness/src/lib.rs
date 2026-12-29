//! NERO AI v0.8.0 — Native Rust Autonomous Agent Harness, Real Tools,
//! Lifecycle Hooks, Disk-Backed Skills, MCP JSON-RPC 2.0 & Non-Stop `/goal` Engine.
//!
//! Architecture:
//! - **9 Lifecycle Hooks** (`SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`,
//!   `OnError`, `PreCompact`, `Stop` anti-premature-stop gate, `SubagentStop`, `SessionEnd`)
//!   including `BuiltinMemoryIsolationGuard` for `Standard`, `SecretReadOnly` ("Ghost"), and `Detached` ("Blackbox").
//! - **Real Built-in Tool Executor** (`web_search` via SearXNG + fallback, `web_fetch` with Anti-SSRF,
//!   `memory_search`, `memory_write`, `skills_list`, `skills_load`, `mcp_list_tools`, `mcp_call`,
//!   `sql_inspect`, `workspace_list`, `workspace_read`).
//! - **Real ReAct / OpenAI Tool-Calling Loop** (`run_agent_turn`) wired into `/api/v1/chat` & `/goal`.
//! - **Disk-Backed `SkillCatalog`** loading real `skills/**/skill.yaml` & `SKILL.md` manifests.
//! - **Non-Stop Checkpointed `/goal` Loop** with UC Berkeley MAST anti-stall pivoting.

pub mod agent_loop;
pub mod goal_loop;
pub mod hooks;
pub mod mcp_bridge;
pub mod skills_loader;
pub mod tools;

pub use agent_loop::{
    run_agent_turn, AgentTurnInput, AgentTurnOutput, EphemeralTurn, ToolTraceEntry,
};
pub use goal_loop::{
    AcceptanceCriterion, GoalCheckpoint, GoalHarnessEngine, GoalRun, GoalRunStatus,
    StartGoalRequest,
};
pub use hooks::{
    HookEngine, HookEvaluation, HookEvent, HookHandler, HookInvocation, HookSpec, HookVerdictKind,
};
pub use mcp_bridge::{
    dispatch_and_execute_tool, dispatch_tool_with_hooks, ToolDispatchRequest, ToolDispatchResult,
};
pub use skills_loader::{LoadedSkill, SkillCatalog};
pub use tools::{compute_descriptor_sha256, McpServerConfig, ToolDescriptor, ToolExecutor};

/// Unified facade combining Lifecycle Hooks, Real Tool Executor, Disk-Backed Skills & `/goal` Engine.
pub struct NeroHarness {
    pub hooks: HookEngine,
    pub goals: GoalHarnessEngine,
    pub tools: ToolExecutor,
    pub skills: SkillCatalog,
}

impl NeroHarness {
    #[must_use]
    pub fn new() -> Self {
        Self {
            hooks: HookEngine::new(),
            goals: GoalHarnessEngine::new(),
            tools: ToolExecutor::from_env(),
            skills: SkillCatalog::from_env_or_default(),
        }
    }
}

impl Default for NeroHarness {
    fn default() -> Self {
        Self::new()
    }
}
