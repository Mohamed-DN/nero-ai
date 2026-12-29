//! NERO AI v6.0 — Autonomous Agent Harness, Lifecycle Hooks & Non-Stop `/goal` Engine.
//!
//! Unifies the strongest open-source 2026 agent harness architectures into pure Rust:
//! - **Claude Code–grade Lifecycle Hooks** (`SessionStart`, `PreToolUse`, `PostToolUse`,
//!   `OnError`, `PreCompact`, `Stop` anti-premature-stop gate, `SubagentStop`)
//! - **Goose-grade Native MCP Tool Dispatch** wired to `ToolGateway` (OPA v1 + SHA-256 Pinning)
//! - **OpenHands-grade Non-Stop Checkpointed `/goal` Loop** with MAST anti-stall pivoting

pub mod goal_loop;
pub mod hooks;
pub mod mcp_bridge;

pub use goal_loop::{
    AcceptanceCriterion, GoalCheckpoint, GoalHarnessEngine, GoalRun, GoalRunStatus,
    StartGoalRequest,
};
pub use hooks::{
    HookEngine, HookEvaluation, HookEvent, HookHandler, HookInvocation, HookSpec, HookVerdictKind,
};
pub use mcp_bridge::{dispatch_tool_with_hooks, ToolDispatchRequest, ToolDispatchResult};

/// Unified facade combining Lifecycle Hooks and the Non-Stop `/goal` Loop Engine.
pub struct NeroHarness {
    pub hooks: HookEngine,
    pub goals: GoalHarnessEngine,
}

impl NeroHarness {
    #[must_use]
    pub fn new() -> Self {
        Self {
            hooks: HookEngine::new(),
            goals: GoalHarnessEngine::new(),
        }
    }
}

impl Default for NeroHarness {
    fn default() -> Self {
        Self::new()
    }
}
