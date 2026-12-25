//! Pure-Rust NERO Cognitive OS:
//! - Digital Twin World Model & Blast-Radius Simulator
//! - Persistent Goal Manager & Attention Scheduler (bounded proactivity)
//! - NERO Reflex Router (CPU triage)
//! - Bounded Dynamic Specialist Spawner (ADR-0016)
//! - Mission Blackboard, Bounded Debate (<= 2 rounds) & Metacognition
//! - UC Berkeley MAST Multi-Agent Failure Countermeasures (ADR-0021)

use jiff::Timestamp;
use nero_contracts::AutonomyLevel;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::RwLock;
use thiserror::Error;
use uuid::Uuid;

// =============================================================================
// World Model (Digital Twin) & Blast Radius Simulator
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldNodeType {
    Project,
    Repository,
    Server,
    Vm,
    Container,
    Database,
    Service,
    Document,
    CalendarEvent,
    Hardware,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldNode {
    pub external_key: String,
    pub node_type: WorldNodeType,
    pub name: String,
    #[serde(default = "default_ok_status")]
    pub status: String,
}

fn default_ok_status() -> String {
    "healthy".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldEdge {
    pub src_key: String,
    pub relation: String,
    pub dst_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldEvent {
    #[serde(default = "new_id")]
    pub id: String,
    pub node_key: String,
    pub event_type: String,
    #[serde(default = "default_info")]
    pub severity: String,
    #[serde(default = "Timestamp::now")]
    pub occurred_at: Timestamp,
}

fn new_id() -> String {
    Uuid::new_v4().to_string()
}
fn default_info() -> String {
    "info".to_string()
}

#[derive(Debug, Default)]
struct InnerWorld {
    nodes: HashMap<String, WorldNode>,
    edges: Vec<WorldEdge>,
    events: Vec<WorldEvent>,
}

/// Thread-safe persistent Digital Twin of projects, Proxmox VMs, DBs, and hardware.
#[derive(Debug, Default)]
pub struct WorldModel {
    inner: RwLock<InnerWorld>,
}

impl WorldModel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn upsert_node(&self, node: WorldNode) -> WorldNode {
        let mut g = self.inner.write().unwrap_or_else(|e| e.into_inner());
        g.nodes.insert(node.external_key.clone(), node.clone());
        node
    }

    pub fn link(
        &self,
        src_key: impl Into<String>,
        relation: impl Into<String>,
        dst_key: impl Into<String>,
    ) {
        let mut g = self.inner.write().unwrap_or_else(|e| e.into_inner());
        g.edges.push(WorldEdge {
            src_key: src_key.into(),
            relation: relation.into(),
            dst_key: dst_key.into(),
        });
    }

    pub fn record_event(&self, event: WorldEvent) -> WorldEvent {
        let mut g = self.inner.write().unwrap_or_else(|e| e.into_inner());
        g.events.push(event.clone());
        event
    }

    /// Computes all downstream nodes transitively depending on `target_key` (reverse BFS).
    #[must_use]
    pub fn compute_blast_radius(&self, target_key: &str) -> Vec<String> {
        let g = self.inner.read().unwrap_or_else(|e| e.into_inner());
        let mut visited: HashSet<String> = HashSet::from([target_key.to_string()]);
        let mut queue: VecDeque<String> = VecDeque::from([target_key.to_string()]);
        let mut impacted = Vec::new();

        while let Some(curr) = queue.pop_front() {
            for edge in &g.edges {
                if edge.dst_key == curr && !visited.contains(&edge.src_key) {
                    visited.insert(edge.src_key.clone());
                    impacted.push(edge.src_key.clone());
                    queue.push_back(edge.src_key.clone());
                }
            }
        }
        impacted
    }

    #[must_use]
    pub fn list_nodes(&self) -> Vec<WorldNode> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .nodes
            .values()
            .cloned()
            .collect()
    }
}

// =============================================================================
// Persistent Goal Management & Bounded Proactivity
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalHorizon {
    Short,
    Medium,
    Long,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalStatus {
    Proposed,
    Active,
    Paused,
    Completed,
    Abandoned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InitiativePolicy {
    ExecuteAutonomous,
    ProposeInBriefing,
    ManualOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Goal {
    #[serde(default = "new_id")]
    pub id: String,
    pub horizon: GoalHorizon,
    pub title: String,
    pub description: String,
    #[serde(default = "default_goal_status")]
    pub status: GoalStatus,
    #[serde(default = "default_initiative")]
    pub initiative_policy: InitiativePolicy,
    #[serde(default = "default_priority")]
    pub priority: u8,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    #[serde(default)]
    pub trigger_event_types: Vec<String>,
    #[serde(default)]
    pub authorized_by: Option<String>,
}

const fn default_goal_status() -> GoalStatus {
    GoalStatus::Proposed
}
const fn default_initiative() -> InitiativePolicy {
    InitiativePolicy::ProposeInBriefing
}
const fn default_priority() -> u8 {
    5
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProactiveAction {
    pub goal_id: String,
    pub event_type: String,
    pub mode: String,
    pub recommended_agent: String,
}

/// Manages persistent multi-horizon goals; blocks autonomous execution until explicitly authorized.
#[derive(Debug, Default)]
pub struct GoalManager {
    goals: RwLock<HashMap<String, Goal>>,
}

impl GoalManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn create_goal(&self, mut goal: Goal) -> Goal {
        if goal.authorized_by.is_none() {
            goal.status = GoalStatus::Proposed;
        }
        let mut g = self.goals.write().unwrap_or_else(|e| e.into_inner());
        g.insert(goal.id.clone(), goal.clone());
        goal
    }

    pub fn authorize_goal(
        &self,
        goal_id: &str,
        authorized_by: impl Into<String>,
        policy: InitiativePolicy,
    ) -> Result<Goal, &'static str> {
        let mut g = self.goals.write().unwrap_or_else(|e| e.into_inner());
        let goal = g.get_mut(goal_id).ok_or("goal not found")?;
        goal.authorized_by = Some(authorized_by.into());
        goal.status = GoalStatus::Active;
        goal.initiative_policy = policy;
        Ok(goal.clone())
    }

    #[must_use]
    pub fn evaluate_proactive_triggers(&self, events: &[WorldEvent]) -> Vec<ProactiveAction> {
        let g = self.goals.read().unwrap_or_else(|e| e.into_inner());
        let mut actions = Vec::new();
        for ev in events {
            for goal in g.values() {
                if goal.status != GoalStatus::Active || goal.authorized_by.is_none() {
                    continue;
                }
                if !goal.trigger_event_types.contains(&ev.event_type) {
                    continue;
                }
                let mode = match goal.initiative_policy {
                    InitiativePolicy::ExecuteAutonomous => "execute_mission",
                    InitiativePolicy::ProposeInBriefing => "propose_in_briefing",
                    InitiativePolicy::ManualOnly => continue,
                };
                let agent = if ev.event_type.contains("rust") {
                    "nero-rust-engineer"
                } else if ev.event_type.contains("backup") || ev.event_type.contains("disk") {
                    "nero-ops"
                } else if ev.event_type.contains("model") {
                    "nero-evolution"
                } else {
                    "nero-core"
                };
                actions.push(ProactiveAction {
                    goal_id: goal.id.clone(),
                    event_type: ev.event_type.clone(),
                    mode: mode.to_string(),
                    recommended_agent: agent.to_string(),
                });
            }
        }
        actions
    }

    #[must_use]
    pub fn list_goals(&self) -> Vec<Goal> {
        self.goals
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }
}

// =============================================================================
// NERO Reflex (Always-On CPU Routing)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflexDecision {
    pub category: String,
    pub target_agent: String,
    pub target_queue: String,
    pub requires_gpu: bool,
}

pub struct ReflexRouter;

impl ReflexRouter {
    /// Deterministic fast triage classifier matching `nero-reflex` rules.
    #[must_use]
    pub fn classify(text: &str) -> ReflexDecision {
        let low = text.to_ascii_lowercase();
        if low.contains("ping") || low.contains("health") || low.contains("status") {
            return ReflexDecision {
                category: "status".to_string(),
                target_agent: "nero-reflex".to_string(),
                target_queue: "cpu".to_string(),
                requires_gpu: false,
            };
        }
        if low.contains("rust")
            || low.contains("cargo")
            || low.contains("tokio")
            || low.contains("clippy")
            || low.contains("borrow")
            || low.contains("e0382")
            || low.contains("crate")
        {
            return ReflexDecision {
                category: "rust_engineering".to_string(),
                target_agent: "nero-rust-engineer".to_string(),
                target_queue: "gpu-coder".to_string(),
                requires_gpu: true,
            };
        }
        if low.contains("proxmox")
            || low.contains("postgres")
            || low.contains("backup")
            || low.contains("autovacuum")
            || low.contains("valkey")
            || low.contains("oracle")
        {
            return ReflexDecision {
                category: "infrastructure_dba".to_string(),
                target_agent: "nero-ops".to_string(),
                target_queue: "gpu-general".to_string(),
                requires_gpu: true,
            };
        }
        if low.contains("paper") || low.contains("research") || low.contains("benchmark") {
            return ReflexDecision {
                category: "research".to_string(),
                target_agent: "nero-researcher".to_string(),
                target_queue: "gpu-general".to_string(),
                requires_gpu: true,
            };
        }
        ReflexDecision {
            category: "general".to_string(),
            target_agent: "nero-core".to_string(),
            target_queue: "gpu-interactive".to_string(),
            requires_gpu: true,
        }
    }
}

// =============================================================================
// Bounded Dynamic Specialist Spawner (ADR-0016)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissionBudget {
    pub max_wall_time_seconds: u64,
    pub max_llm_tokens: u64,
    pub max_tool_calls: u32,
}

impl Default for MissionBudget {
    fn default() -> Self {
        Self {
            max_wall_time_seconds: 7200,
            max_llm_tokens: 1_000_000,
            max_tool_calls: 200,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SpawnError {
    #[error("spawn depth {depth} exceeds hard limit 2")]
    DepthExceeded { depth: u8 },
    #[error("mission reached max concurrent ephemeral agents (6)")]
    FanOutExceeded,
    #[error("ephemeral specialist requires non-empty success_criteria")]
    MissingSuccessCriteria,
    #[error("ttl_seconds must be within 1..=7200")]
    InvalidTtl,
    #[error("child autonomy cannot exceed parent autonomy")]
    AutonomyEscalation,
    #[error("child tools exceed parent allowlist")]
    ToolEscalation,
    #[error("child memory scopes exceed parent scopes")]
    ScopeEscalation,
    #[error("child budget exceeds parent budget")]
    BudgetEscalation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EphemeralAgentSpec {
    pub id: String,
    pub mission_id: String,
    pub parent_agent: String,
    pub specialist_role: String,
    pub spawn_depth: u8,
    pub allowed_tools: Vec<String>,
    pub memory_scopes: Vec<String>,
    pub autonomy: AutonomyLevel,
    pub budget: MissionBudget,
    pub success_criteria: String,
    pub ttl_seconds: u64,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone)]
pub struct SpawnParams {
    pub mission_id: String,
    pub parent_agent: String,
    pub parent_depth: u8,
    pub parent_tools: Vec<String>,
    pub parent_scopes: Vec<String>,
    pub parent_autonomy: AutonomyLevel,
    pub parent_budget: MissionBudget,
    pub specialist_role: String,
    pub requested_tools: Vec<String>,
    pub requested_scopes: Vec<String>,
    pub requested_autonomy: AutonomyLevel,
    pub requested_budget: MissionBudget,
    pub success_criteria: String,
    pub ttl_seconds: u64,
}

/// Spawns bounded temporary specialists enforcing depth <= 2, fan-out <= 6, and privilege monotonicity.
#[derive(Debug, Default)]
pub struct AgentSpawner {
    active: RwLock<HashMap<String, EphemeralAgentSpec>>,
}

impl AgentSpawner {
    pub const MAX_DEPTH: u8 = 2;
    pub const MAX_ACTIVE_PER_MISSION: usize = 6;
    pub const MAX_TTL_SECONDS: u64 = 7200;

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn(&self, p: SpawnParams) -> Result<EphemeralAgentSpec, SpawnError> {
        let next_depth = p.parent_depth.saturating_add(1);
        if next_depth > Self::MAX_DEPTH {
            return Err(SpawnError::DepthExceeded { depth: next_depth });
        }
        if p.success_criteria.trim().is_empty() {
            return Err(SpawnError::MissingSuccessCriteria);
        }
        if p.ttl_seconds == 0 || p.ttl_seconds > Self::MAX_TTL_SECONDS {
            return Err(SpawnError::InvalidTtl);
        }
        if p.requested_autonomy > p.parent_autonomy {
            return Err(SpawnError::AutonomyEscalation);
        }
        if !tools_subset(&p.requested_tools, &p.parent_tools) {
            return Err(SpawnError::ToolEscalation);
        }
        let parent_scope_set: BTreeSet<&str> = p.parent_scopes.iter().map(String::as_str).collect();
        if !p
            .requested_scopes
            .iter()
            .all(|s| parent_scope_set.contains(s.as_str()))
        {
            return Err(SpawnError::ScopeEscalation);
        }
        if p.requested_budget.max_llm_tokens > p.parent_budget.max_llm_tokens
            || p.requested_budget.max_tool_calls > p.parent_budget.max_tool_calls
            || p.requested_budget.max_wall_time_seconds > p.parent_budget.max_wall_time_seconds
        {
            return Err(SpawnError::BudgetEscalation);
        }

        let mut g = self.active.write().unwrap_or_else(|e| e.into_inner());
        let active_count = g
            .values()
            .filter(|a| a.mission_id == p.mission_id)
            .count();
        if active_count >= Self::MAX_ACTIVE_PER_MISSION {
            return Err(SpawnError::FanOutExceeded);
        }

        let spec = EphemeralAgentSpec {
            id: Uuid::new_v4().to_string(),
            mission_id: p.mission_id,
            parent_agent: p.parent_agent,
            specialist_role: p.specialist_role,
            spawn_depth: next_depth,
            allowed_tools: p.requested_tools,
            memory_scopes: p.requested_scopes,
            autonomy: p.requested_autonomy,
            budget: p.requested_budget,
            success_criteria: p.success_criteria,
            ttl_seconds: p.ttl_seconds,
            created_at: Timestamp::now(),
        };
        g.insert(spec.id.clone(), spec.clone());
        Ok(spec)
    }

    #[must_use]
    pub fn list_active(&self) -> Vec<EphemeralAgentSpec> {
        self.active
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }
}

fn tools_subset(child: &[String], parent: &[String]) -> bool {
    if parent.iter().any(|p| p == "*") {
        return true;
    }
    child.iter().all(|tool| {
        parent.iter().any(|p| {
            p == tool
                || p.strip_suffix('*')
                    .is_some_and(|prefix| tool.starts_with(prefix))
        })
    })
}

// =============================================================================
// UC Berkeley MAST Multi-Agent Failure Countermeasures (ADR-0021)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MastCheckResult {
    pub allowed: bool,
    pub reason: String,
    pub repetition_count: u32,
}

/// Enforces Single-Agent-First spawning, action-hash loop breaking, and external verification.
#[derive(Debug)]
pub struct MastRuntimeGuard {
    max_identical_repeats: u32,
    counts: RwLock<HashMap<String, HashMap<String, u32>>>,
}

impl MastRuntimeGuard {
    #[must_use]
    pub fn new(max_identical_repeats: u32) -> Self {
        Self {
            max_identical_repeats: max_identical_repeats.max(2),
            counts: RwLock::new(HashMap::new()),
        }
    }

    /// Single-Agent-First heuristic preventing unnecessary multi-agent coordination tax.
    #[must_use]
    pub fn should_spawn_subagent(
        requires_distinct_toolset: bool,
        requires_isolation_boundary: bool,
        parallel_independent_branches: usize,
    ) -> MastCheckResult {
        if requires_distinct_toolset
            || requires_isolation_boundary
            || parallel_independent_branches >= 2
        {
            MastCheckResult {
                allowed: true,
                reason: "multi_agent_justified".to_string(),
                repetition_count: 0,
            }
        } else {
            MastCheckResult {
                allowed: false,
                reason: "single_agent_first_no_coordination_tax".to_string(),
                repetition_count: 0,
            }
        }
    }

    /// Action-hash repetition breaker halting identical tool-call loops.
    pub fn record_action(
        &self,
        run_id: &str,
        tool_name: &str,
        canonical_args: &str,
    ) -> MastCheckResult {
        let mut hasher = Sha256::new();
        hasher.update(format!("{tool_name}|{canonical_args}").as_bytes());
        let sig = hex::encode(hasher.finalize())[..16].to_string();

        let mut g = self.counts.write().unwrap_or_else(|e| e.into_inner());
        let entry = g
            .entry(run_id.to_string())
            .or_default()
            .entry(sig)
            .or_insert(0);
        *entry += 1;
        let count = *entry;

        if count >= self.max_identical_repeats {
            MastCheckResult {
                allowed: false,
                reason: "mast_step_repetition_detected".to_string(),
                repetition_count: count,
            }
        } else {
            MastCheckResult {
                allowed: true,
                reason: "action_progressed".to_string(),
                repetition_count: count,
            }
        }
    }

    /// Blocks LLM self-grading premature completion without external verifier evidence.
    #[must_use]
    pub fn verify_completion(
        external_verifier_passed: bool,
        verification_artifact: Option<&str>,
    ) -> MastCheckResult {
        let has_artifact = verification_artifact.is_some_and(|s| !s.trim().is_empty());
        if external_verifier_passed && has_artifact {
            MastCheckResult {
                allowed: true,
                reason: "externally_verified_complete".to_string(),
                repetition_count: 0,
            }
        } else {
            MastCheckResult {
                allowed: false,
                reason: "mast_external_verification_required".to_string(),
                repetition_count: 0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_blast_radius_bounded_goals_spawner_and_mast_work() {
        let wm = WorldModel::new();
        wm.upsert_node(WorldNode {
            external_key: "vm:vm-data".to_string(),
            node_type: WorldNodeType::Vm,
            name: "vm-data".to_string(),
            status: "healthy".to_string(),
        });
        wm.upsert_node(WorldNode {
            external_key: "db:pg18".to_string(),
            node_type: WorldNodeType::Database,
            name: "PG18".to_string(),
            status: "healthy".to_string(),
        });
        wm.link("db:pg18", "runs_on", "vm:vm-data");
        assert_eq!(wm.compute_blast_radius("vm:vm-data"), vec!["db:pg18"]);

        let gm = GoalManager::new();
        let goal = gm.create_goal(Goal {
            id: "g-1".to_string(),
            horizon: GoalHorizon::Long,
            title: "PG18 Health".to_string(),
            description: "Monitor backups".to_string(),
            status: GoalStatus::Proposed,
            initiative_policy: InitiativePolicy::ExecuteAutonomous,
            priority: 9,
            success_criteria: vec![],
            trigger_event_types: vec!["backup_failed".to_string()],
            authorized_by: None,
        });
        let ev = wm.record_event(WorldEvent {
            id: "e-1".to_string(),
            node_key: "db:pg18".to_string(),
            event_type: "backup_failed".to_string(),
            severity: "critical".to_string(),
            occurred_at: Timestamp::now(),
        });
        assert!(gm.evaluate_proactive_triggers(&[ev.clone()]).is_empty());

        gm.authorize_goal(&goal.id, "owner", InitiativePolicy::ExecuteAutonomous)
            .expect("auth");
        let fired = gm.evaluate_proactive_triggers(&[ev]);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].recommended_agent, "nero-ops");

        assert_eq!(
            ReflexRouter::classify("Fix Tokio E0382 borrow checker").target_agent,
            "nero-rust-engineer"
        );
        assert!(!ReflexRouter::classify("ping health").requires_gpu);

        let spawner = AgentSpawner::new();
        let err = spawner
            .spawn(SpawnParams {
                mission_id: "m-1".to_string(),
                parent_agent: "nero-ops".to_string(),
                parent_depth: 0,
                parent_tools: vec!["memory.search".to_string()],
                parent_scopes: vec!["global".to_string()],
                parent_autonomy: AutonomyLevel::L2,
                parent_budget: MissionBudget::default(),
                specialist_role: "escalator".to_string(),
                requested_tools: vec!["memory.search".to_string()],
                requested_scopes: vec!["global".to_string()],
                requested_autonomy: AutonomyLevel::L4,
                requested_budget: MissionBudget::default(),
                success_criteria: "done".to_string(),
                ttl_seconds: 600,
            })
            .expect_err("must block autonomy escalation");
        assert_eq!(err, SpawnError::AutonomyEscalation);

        let guard = MastRuntimeGuard::new(3);
        assert!(!MastRuntimeGuard::should_spawn_subagent(false, false, 1).allowed);
        assert!(guard.record_action("r1", "cargo.check", "{}").allowed);
        assert!(guard.record_action("r1", "cargo.check", "{}").allowed);
        assert!(!guard.record_action("r1", "cargo.check", "{}").allowed);
        assert!(!MastRuntimeGuard::verify_completion(false, None).allowed);
        assert!(MastRuntimeGuard::verify_completion(true, Some("cargo test: ok")).allowed);
    }
}
