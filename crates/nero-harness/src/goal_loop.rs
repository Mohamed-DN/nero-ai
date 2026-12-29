//! Non-Stop Autonomous `/goal` Loop Engine with Resumable Checkpoints & Anti-Premature-Stop Gate.
//!
//! Combines:
//! - Persistent Goal Execution (`Plan -> Act -> Observe -> Verify -> Checkpoint -> Repeat`)
//! - `Stop` Hook Gate: refuses premature completion whenever acceptance criteria remain unmet
//! - UC Berkeley MAST Anti-Stall Guard: pivots strategy instead of repeating failed steps
//! - JetBrains Observation Masking on long-horizon runs to keep KV cache lean on RTX 5070 Ti
//! - Full integration with `ModelRouter` (Basalt Muse Glimmer / Qwen4 STQ -> Ollama failover)
//!   and `PermanentMemoryEngine` (HippoRAG 2 grounding + episodic writeback).

use crate::hooks::{HookEngine, HookEvent, HookInvocation, HookVerdictKind};
use jiff::Timestamp;
use nero_cognitive::{MastRuntimeGuard, ReflexRouter};
use nero_memory::{MemoryItem, MemoryKind, MemoryTrust, PermanentMemoryEngine};
use nero_model_router::{ChatCompletionRequest, ModelRouter};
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalCheckpoint {
    pub iteration: u32,
    pub model_profile: String,
    pub summary: String,
    pub stop_hook_verdict: HookVerdictKind,
    pub remaining_criteria: usize,
    pub recorded_at: Timestamp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalRun {
    pub id: String,
    pub objective: String,
    pub profile: String,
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

/// Thread-safe manager for autonomous non-stop `/goal` runs.
pub struct GoalHarnessEngine {
    runs: RwLock<HashMap<String, GoalRun>>,
    mast: MastRuntimeGuard,
}

impl GoalHarnessEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            runs: RwLock::new(HashMap::new()),
            mast: MastRuntimeGuard::new(3),
        }
    }

    /// Creates a new checkpointed `/goal` run with explicit acceptance criteria.
    pub fn create_run(&self, req: &StartGoalRequest) -> GoalRun {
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
                })
                .collect()
        };

        let now = Timestamp::now();
        let run = GoalRun {
            id: Uuid::new_v4().to_string(),
            objective: req.objective.clone(),
            profile,
            status: GoalRunStatus::Running,
            max_iterations: req.max_iterations.clamp(1, 100),
            current_iteration: 0,
            criteria,
            checkpoints: Vec::new(),
            final_summary: None,
            created_at: now,
            updated_at: now,
        };
        self.runs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(run.id.clone(), run.clone());
        run
    }

    /// Advances a `/goal` run by one verified Plan -> Act -> Hook-Gate -> Checkpoint step.
    /// If `llm_router` is reachable, invokes the live RTX 5070 Ti model; otherwise runs
    /// deterministic structured planning so CI & offline tests remain reproducible.
    pub async fn step_once(
        &self,
        run_id: &str,
        hooks: &HookEngine,
        router: &Arc<ModelRouter>,
        memory: &PermanentMemoryEngine,
        satisfied_criterion_ids: &[String],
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

        // Apply newly verified evidence to criteria
        for crit in &mut run.criteria {
            if satisfied_criterion_ids.contains(&crit.id) {
                crit.satisfied = true;
                crit.evidence = Some(format!("verified_at_iter_{}", run.current_iteration));
            }
        }

        // Ground iteration with HippoRAG 2 Multi-Hop PPR
        let scopes = vec!["global".to_string(), "shared:agents".to_string()];
        let mem_hits = memory.multi_hop_ppr_search(&run.objective, &scopes, false, 3);
        let mem_ctx = mem_hits
            .iter()
            .map(|h| format!("- {}: {}", h.item.subject, h.item.content))
            .collect::<Vec<_>>()
            .join("\n");

        let unmet: Vec<String> = run
            .criteria
            .iter()
            .filter(|c| !c.satisfied)
            .map(|c| format!("{}: {}", c.id, c.description))
            .collect();

        // Attempt live LLM reasoning step (falls back cleanly if offline/unconfigured)
        let prompt = format!(
            "Goal: {}\nIteration: {}/{}\nUnmet criteria: {:?}\nMemory:\n{}\n\
             Produce concise next engineering step and verification evidence.",
            run.objective, run.current_iteration, run.max_iterations, unmet, mem_ctx
        );
        let step_summary = match router
            .route_chat_completion(&ChatCompletionRequest {
                model: run.profile.clone(),
                messages: vec![serde_json::json!({ "role": "user", "content": prompt })],
                temperature: Some(0.2),
                max_tokens: Some(512),
            })
            .await
        {
            Ok(raw) => {
                let c = raw["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or_default();
                if !c.trim().is_empty() {
                    c.chars().take(300).collect()
                } else {
                    raw["choices"][0]["message"]["reasoning"]
                        .as_str()
                        .unwrap_or("reasoning_step_completed")
                        .chars()
                        .take(300)
                        .collect()
                }
            }
            Err(_) => format!(
                "Checkpoint iteration {} executed (remaining criteria: {})",
                run.current_iteration,
                unmet.len()
            ),
        };

        // MAST anti-stall check
        let mast_verdict = self
            .mast
            .record_action(&run.id, &run.profile, &step_summary);
        let summary_with_mast = if mast_verdict.allowed {
            step_summary
        } else {
            format!("MAST_PIVOT_REQUIRED: {}", mast_verdict.reason)
        };

        // Fire Stop hook gate: blocks premature stop until EVERY criterion is satisfied!
        let stop_eval = hooks
            .fire(&HookInvocation {
                run_id: run.id.clone(),
                agent: format!("goal-harness:{}", run.profile),
                event: HookEvent::Stop,
                tool_name: None,
                payload: serde_json::json!({ "iteration": run.current_iteration }),
                unmet_criteria: unmet.clone(),
            })
            .await;

        run.checkpoints.push(GoalCheckpoint {
            iteration: run.current_iteration,
            model_profile: run.profile.clone(),
            summary: summary_with_mast.clone(),
            stop_hook_verdict: stop_eval.verdict,
            remaining_criteria: unmet.len(),
            recorded_at: Timestamp::now(),
        });

        if stop_eval.verdict == HookVerdictKind::Allow && unmet.is_empty() {
            run.status = GoalRunStatus::Completed;
            run.final_summary = Some(summary_with_mast.clone());
            let mut ep = MemoryItem::new(
                MemoryKind::Episode,
                format!("goal-complete:{}", run.id),
                format!("Completed goal '{}': {}", run.objective, summary_with_mast),
                MemoryTrust::Verified,
            );
            ep.source_type = "goal_harness".to_string();
            ep.source_ref = run.id.clone();
            let _ = memory.ingest(ep);
        }

        run.updated_at = Timestamp::now();
        self.save_run(run.clone());
        Some(run)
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
    async fn goal_loop_blocks_premature_stop_until_all_criteria_verified() {
        let harness = GoalHarnessEngine::new();
        let hooks = HookEngine::new();
        let router = Arc::new(ModelRouter::with_default_nero_profiles());
        let mem = PermanentMemoryEngine::new(true);

        let created = harness.create_run(&StartGoalRequest {
            objective: "Build & verify Rust lock-free crate".to_string(),
            profile: "auto".to_string(),
            max_iterations: 5,
            acceptance_criteria: vec!["clippy_clean".to_string(), "all_tests_green".to_string()],
        });
        assert_eq!(created.profile, "coder");

        // Iteration 1: only crit-1 satisfied -> Stop hook MUST block stop!
        let r1 = harness
            .step_once(&created.id, &hooks, &router, &mem, &["crit-1".to_string()])
            .await
            .expect("step 1");
        assert_eq!(r1.status, GoalRunStatus::Running);
        assert_eq!(
            r1.checkpoints[0].stop_hook_verdict,
            HookVerdictKind::BlockStop
        );

        // Iteration 2: crit-2 satisfied -> Stop hook allows completion!
        let r2 = harness
            .step_once(&created.id, &hooks, &router, &mem, &["crit-2".to_string()])
            .await
            .expect("step 2");
        assert_eq!(r2.status, GoalRunStatus::Completed);
        assert_eq!(r2.checkpoints[1].stop_hook_verdict, HookVerdictKind::Allow);
    }
}
