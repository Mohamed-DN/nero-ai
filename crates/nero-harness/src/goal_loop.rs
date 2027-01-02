//! Non-Stop Autonomous `/goal` Loop Engine with Resumable Checkpoints,
//! Real Tool Execution, `MemoryMode` Isolation & Anti-Premature-Stop Gate.

use crate::agent_loop::{run_agent_turn, AgentTurnInput, ToolTraceEntry};
use crate::hooks::{HookEngine, HookEvent, HookInvocation, HookVerdictKind};
use crate::skills_loader::SkillCatalog;
use crate::tools::ToolExecutor;
use jiff::Timestamp;
use nero_cognitive::{MastRuntimeGuard, ReflexRouter};
use nero_contracts::{MemoryAccess, MemoryChoice, MemoryMode};
use nero_memory::{MemoryItem, MemoryKind, MemoryTrust, PermanentMemoryEngine};
use nero_model_router::ModelRouter;
use nero_tool_gateway::ToolGateway;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalRunStatus {
    Running,
    Completed,
    StoppedByOperator,
    BudgetExhausted,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptanceCriterion {
    pub id: String,
    pub description: String,
    pub satisfied: bool,
    pub evidence: Option<String>,
    #[serde(default)]
    pub verified_by: Option<String>,
}

/// Concrete evidence required to satisfy a goal criterion (prevents blind self-certification).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionProof {
    pub criterion_id: String,
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalCheckpoint {
    pub iteration: u32,
    pub model_profile: String,
    pub summary: String,
    pub tool_traces: Vec<ToolTraceEntry>,
    pub stop_hook_verdict: HookVerdictKind,
    pub remaining_criteria: usize,
    pub recorded_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalRun {
    pub id: String,
    pub objective: String,
    pub profile: String,
    pub memory_mode: MemoryMode,
    #[serde(default)]
    pub memory_area: MemoryChoice,
    pub enable_tools: bool,
    pub status: GoalRunStatus,
    pub max_iterations: u32,
    pub current_iteration: u32,
    pub criteria: Vec<AcceptanceCriterion>,
    pub checkpoints: Vec<GoalCheckpoint>,
    pub final_summary: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartGoalRequest {
    pub objective: String,
    /// `"auto"`, `"coder"` (Muse Glimmer 1.5 30B Unbound), `"general"` (Qwen4 35B-A3B STQ), or `"reflex"`.
    #[serde(default = "default_profile")]
    pub profile: String,
    #[serde(default = "default_max_iters")]
    pub max_iterations: u32,
    #[serde(default)]
    pub memory_mode: MemoryMode,
    /// Left out: the choice that the server has when the run starts.
    #[serde(default)]
    pub memory_area: Option<MemoryChoice>,
    #[serde(default = "default_true")]
    pub enable_tools: bool,
    /// Concrete verifiable criteria that MUST all pass before the `Stop` hook permits termination.
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
}

fn default_profile() -> String {
    "auto".to_string()
}
const fn default_max_iters() -> u32 {
    8
}
const fn default_true() -> bool {
    true
}

/// Thread-safe manager for autonomous non-stop `/goal` runs.
pub struct GoalHarnessEngine {
    runs: RwLock<HashMap<String, GoalRun>>,
    run_locks: RwLock<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    mast: MastRuntimeGuard,
}

impl GoalHarnessEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            runs: RwLock::new(HashMap::new()),
            run_locks: RwLock::new(HashMap::new()),
            mast: MastRuntimeGuard::new(3),
        }
    }

    /// Acquires an exclusive async lock for a single goal run so concurrent steps never race.
    pub async fn lock_run(&self, run_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let mutex = {
            let mut locks = self.run_locks.write().unwrap_or_else(|e| e.into_inner());
            Arc::clone(
                locks
                    .entry(run_id.to_string())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        mutex.lock_owned().await
    }

    /// Constructs a new checkpointed `/goal` run WITHOUT publishing it into RAM yet (persist-first).
    #[must_use]
    pub fn prepare_run(&self, req: &StartGoalRequest) -> GoalRun {
        let reflex = ReflexRouter::classify(&req.objective);
        let profile = if req.profile.trim().is_empty() || req.profile == "auto" {
            if reflex.target_agent == "nero-rust-engineer" {
                "coder".to_string()
            } else {
                "general".to_string()
            }
        } else {
            req.profile.clone()
        };

        let criteria: Vec<AcceptanceCriterion> = if req.acceptance_criteria.is_empty() {
            vec![AcceptanceCriterion {
                id: "crit-1".to_string(),
                description: "Objective answered and verified with actionable proof".to_string(),
                satisfied: false,
                evidence: None,
                verified_by: None,
            }]
        } else {
            req.acceptance_criteria
                .iter()
                .enumerate()
                .map(|(i, desc)| AcceptanceCriterion {
                    id: format!("crit-{}", i + 1),
                    description: desc.clone(),
                    satisfied: false,
                    evidence: None,
                    verified_by: None,
                })
                .collect()
        };

        let now = Timestamp::now();
        GoalRun {
            id: Uuid::new_v4().to_string(),
            objective: req.objective.clone(),
            profile,
            memory_mode: req.memory_mode,
            memory_area: req.memory_area.unwrap_or_default(),
            enable_tools: req.enable_tools,
            status: GoalRunStatus::Running,
            max_iterations: req.max_iterations.clamp(1, 100),
            current_iteration: 0,
            criteria,
            checkpoints: Vec::new(),
            final_summary: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Publishes a prepared `/goal` run into RAM after durable storage commits.
    pub fn commit_run(&self, run: GoalRun) {
        self.save_run(run);
    }

    /// Creates a new checkpointed `/goal` run with explicit acceptance criteria.
    pub fn create_run(&self, req: &StartGoalRequest) -> GoalRun {
        let run = self.prepare_run(req);
        self.commit_run(run.clone());
        run
    }

    /// Advances a `/goal` run by one verified Plan -> Tool-Act -> Hook-Gate -> Checkpoint step.
    /// Criteria are NEVER blindly self-certified: they require either explicit `operator_signoff`
    /// or non-empty `CriterionProof` backed by an allowed tool trace in the iteration.
    #[allow(clippy::too_many_arguments)]
    pub async fn step_once(
        &self,
        run_id: &str,
        hooks: &Arc<HookEngine>,
        gateway: &Arc<ToolGateway>,
        executor: &Arc<ToolExecutor>,
        router: &Arc<ModelRouter>,
        memory: &Arc<PermanentMemoryEngine>,
        skills: &Arc<SkillCatalog>,
        satisfied_criterion_ids: &[String],
        criterion_proofs: &[CriterionProof],
        operator_signoff: bool,
    ) -> Option<GoalRun> {
        let mut run = self
            .runs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(run_id)?
            .clone();

        if run.status != GoalRunStatus::Running {
            return Some(run);
        }
        if run.current_iteration >= run.max_iterations {
            run.status = GoalRunStatus::BudgetExhausted;
            run.updated_at = Timestamp::now();
            self.save_run(run.clone());
            return Some(run);
        }

        run.current_iteration += 1;

        let unmet_before: Vec<String> = run
            .criteria
            .iter()
            .filter(|c| !c.satisfied)
            .map(|c| format!("{}: {}", c.id, c.description))
            .collect();

        let prompt = format!(
            "Goal: {}\nIteration: {}/{}\nUnmet criteria: {:?}\n\
             Use available tools (web_search, web_fetch, skills_list, mcp_list_tools, sql_inspect, wasm_exec) \
             when needed, and produce a concise verified next engineering step.",
            run.objective, run.current_iteration, run.max_iterations, unmet_before
        );

        let (step_summary, tool_traces, tainted) = match run_agent_turn(
            AgentTurnInput {
                run_id: &run.id,
                profile: &run.profile,
                routed_agent: &format!("goal-harness:{}", run.profile),
                message: &prompt,
                history: &[],
                compacted_summary: None,
                access: MemoryAccess {
                    mode: run.memory_mode,
                    choice: run.memory_area,
                },
                enable_tools: run.enable_tools,
                active_skills: &[],
                reasoning_effort: Some("medium"),
                temperature: Some(0.2),
                max_tokens: Some(768),
                max_tool_rounds: 3,
                initial_tainted: false,
                version: "1.1.0",
            },
            router,
            hooks,
            gateway,
            executor,
            memory,
            skills,
        )
        .await
        {
            Ok(turn) => (
                turn.reply.chars().take(400).collect::<String>(),
                turn.tool_traces,
                turn.tainted,
            ),
            Err((status, why)) => (
                format!(
                    "Step {} was not done, the model did not answer ({status}): {}",
                    run.current_iteration,
                    why.chars().take(200).collect::<String>()
                ),
                Vec::new(),
                false,
            ),
        };

        // Anti-self-certification verification gate:
        // 1. Explicit `operator_signoff` may mark listed criteria or proofs satisfied.
        // 2. Non-operator (autonomous) callers may only satisfy criteria with non-empty proof
        //    backed by at least one allowed tool execution trace in this iteration.
        let allowed_tool_names: Vec<String> = tool_traces
            .iter()
            .filter(|t| t.allowed)
            .map(|t| t.tool_name.clone())
            .collect();

        for crit in &mut run.criteria {
            if crit.satisfied {
                continue;
            }
            if let Some(proof) = criterion_proofs.iter().find(|p| p.criterion_id == crit.id) {
                let ev = proof.evidence.trim();
                if !ev.is_empty() && (operator_signoff || !allowed_tool_names.is_empty()) {
                    crit.satisfied = true;
                    crit.evidence = Some(ev.to_string());
                    crit.verified_by = Some(if operator_signoff {
                        "operator_signoff".to_string()
                    } else {
                        format!("tool_trace:{}", allowed_tool_names.join(","))
                    });
                    continue;
                }
            }
            if operator_signoff && satisfied_criterion_ids.contains(&crit.id) {
                crit.satisfied = true;
                crit.evidence = Some(format!(
                    "operator_signed_off_at_iter_{}",
                    run.current_iteration
                ));
                crit.verified_by = Some("operator_signoff".to_string());
            }
        }

        let unmet: Vec<String> = run
            .criteria
            .iter()
            .filter(|c| !c.satisfied)
            .map(|c| format!("{}: {}", c.id, c.description))
            .collect();

        let mast_verdict = self
            .mast
            .record_action(&run.id, &run.profile, &step_summary);
        let summary_with_mast = if mast_verdict.allowed {
            step_summary
        } else {
            format!("MAST_PIVOT_REQUIRED: {}", mast_verdict.reason)
        };

        let stop_eval = hooks
            .fire(&HookInvocation {
                run_id: run.id.clone(),
                agent: format!("goal-harness:{}", run.profile),
                event: HookEvent::Stop,
                tool_name: None,
                payload: serde_json::json!({
                    "iteration": run.current_iteration,
                    "_memory_mode": run.memory_mode.as_str(),
                }),
                unmet_criteria: unmet.clone(),
            })
            .await;

        run.checkpoints.push(GoalCheckpoint {
            iteration: run.current_iteration,
            model_profile: run.profile.clone(),
            summary: summary_with_mast.clone(),
            tool_traces,
            stop_hook_verdict: stop_eval.verdict,
            remaining_criteria: unmet.len(),
            recorded_at: Timestamp::now(),
        });

        if stop_eval.verdict == HookVerdictKind::Allow && unmet.is_empty() {
            run.status = GoalRunStatus::Completed;
            run.final_summary = Some(summary_with_mast.clone());
            // Respect MemoryMode: NEVER persist completion episode in secret_readonly or detached!
            if run.memory_mode.allows_memory_write() {
                let trust = if operator_signoff {
                    MemoryTrust::Verified
                } else {
                    MemoryTrust::Internal
                };
                let mut ep = MemoryItem::new(
                    MemoryKind::Episode,
                    format!("goal-complete:{}", run.id),
                    // Words that outside text may have put there do not become a memory.
                    if tainted {
                        format!("Completed goal '{}'", run.objective)
                    } else {
                        format!("Completed goal '{}': {}", run.objective, summary_with_mast)
                    },
                    trust,
                );
                ep.source_type = "goal_harness".to_string();
                ep.source_ref = run.id.clone();
                ep.area = run.memory_area.saves_as();
                let _ = memory.ingest_unsaved(ep);
            }
        }

        run.updated_at = Timestamp::now();
        self.save_run(run.clone());
        Some(run)
    }

    /// Restores a durable `Standard` `/goal` run hydrated from PostgreSQL 19.0 on startup.
    pub fn restore_run(&self, run: GoalRun) {
        if run.memory_mode.allows_memory_write() {
            self.save_run(run);
        }
    }

    /// Removes a `/goal` run from RAM (used for atomic rollback when PG persistence fails).
    pub fn remove_run(&self, run_id: &str) -> Option<GoalRun> {
        self.runs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(run_id)
    }

    pub fn stop_run(&self, run_id: &str) -> Option<GoalRun> {
        let mut guard = self.runs.write().unwrap_or_else(|e| e.into_inner());
        let run = guard.get_mut(run_id)?;
        run.status = GoalRunStatus::StoppedByOperator;
        run.updated_at = Timestamp::now();
        Some(run.clone())
    }

    pub fn get_run(&self, run_id: &str) -> Option<GoalRun> {
        self.runs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(run_id)
            .cloned()
    }

    pub fn list_runs(&self) -> Vec<GoalRun> {
        let mut items: Vec<GoalRun> = self
            .runs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        items
    }

    fn save_run(&self, run: GoalRun) {
        self.runs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run.id.clone(), run);
    }
}

impl Default for GoalHarnessEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn goal_loop_blocks_premature_stop_and_respects_secret_readonly_mode() {
        let harness = GoalHarnessEngine::new();
        let hooks = Arc::new(HookEngine::new());
        let gateway = Arc::new(ToolGateway::new());
        let executor = Arc::new(ToolExecutor::from_env());
        let router = Arc::new(ModelRouter::with_default_nero_profiles());
        let mem = Arc::new(PermanentMemoryEngine::new(true));
        let skills = Arc::new(SkillCatalog::from_env_or_default());
        let initial_mem_len = mem.list_items().len();

        let created = harness.create_run(&StartGoalRequest {
            objective: "Build & verify Rust lock-free crate".to_string(),
            profile: "auto".to_string(),
            max_iterations: 5,
            memory_mode: MemoryMode::SecretReadOnly,
            memory_area: None,
            enable_tools: false,
            acceptance_criteria: vec!["clippy_clean".to_string(), "all_tests_green".to_string()],
        });
        assert_eq!(created.profile, "coder");

        // Unbacked self-certification (operator_signoff=false, no tool traces) MUST NOT satisfy criteria!
        let r0 = harness
            .step_once(
                &created.id,
                &hooks,
                &gateway,
                &executor,
                &router,
                &mem,
                &skills,
                &["crit-1".to_string(), "crit-2".to_string()],
                &[],
                false,
            )
            .await
            .expect("step 1 unbacked");
        assert_eq!(r0.status, GoalRunStatus::Running);
        assert_eq!(r0.checkpoints[0].remaining_criteria, 2);
        // No model is running here, and the record says so.
        let summary = &r0.checkpoints[0].summary;
        assert!(summary.starts_with("Step 1 was not done"), "{summary}");
        assert_eq!(
            r0.checkpoints[0].stop_hook_verdict,
            HookVerdictKind::BlockStop
        );

        // Operator signoff with concrete proof satisfies crit-1, still blocks stop until crit-2
        let r1 = harness
            .step_once(
                &created.id,
                &hooks,
                &gateway,
                &executor,
                &router,
                &mem,
                &skills,
                &[],
                &[CriterionProof {
                    criterion_id: "crit-1".to_string(),
                    evidence: "cargo clippy -- -D warnings exited 0".to_string(),
                }],
                true,
            )
            .await
            .expect("step 2");
        assert_eq!(r1.status, GoalRunStatus::Running);
        assert_eq!(
            r1.checkpoints[1].stop_hook_verdict,
            HookVerdictKind::BlockStop
        );

        let r2 = harness
            .step_once(
                &created.id,
                &hooks,
                &gateway,
                &executor,
                &router,
                &mem,
                &skills,
                &["crit-2".to_string()],
                &[],
                true,
            )
            .await
            .expect("step 3");
        assert_eq!(r2.status, GoalRunStatus::Completed);
        assert_eq!(r2.checkpoints[2].stop_hook_verdict, HookVerdictKind::Allow);
        // SecretReadOnly MUST NOT write completion episode into PermanentMemoryEngine!
        assert_eq!(mem.list_items().len(), initial_mem_len);
    }
}
