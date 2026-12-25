//! Pure-Rust NERO Evolution Plane:
//! - Tamper-Proof Independent Evaluator (SHA-256 Held-Out Suite Lock + Anti-Cherry-Picking)
//! - 11-Stage Recursive Self-Improvement Engine (DGM Archive + Low-Risk Auto-Deploy + Canary Rollback)
//! - Absolute Zero Reasoner (AZR) Compiler-Verifiable Self-Play Generator
//! - Event-Driven + Letta Sleep-Time Dreaming Engine (Budget + Diminishing-Returns Stop)
//! - General & Rust Skill Factory (Live SLA Auto-Deprecation)
//! - Model Arena (IT/EN/AR) & NERO Rust Arena Leaderboard

use jiff::Timestamp;
use nero_contracts::{
    AlignmentVariant, AutonomyLevel, InferenceEngine, PolicyDecisionKind, RiskClass,
    RustArenaScorecard, ToolCallRequest,
};
use nero_tool_gateway::ToolGateway;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::RwLock;
use uuid::Uuid;

// =============================================================================
// Tamper-Proof Independent Evaluator (Anti-Eval-Gaming)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvalMetricsSnapshot {
    pub task_completion_rate: f64,
    pub tool_calling_accuracy: f64,
    pub coding_success_rate: f64,
    pub reasoning_quality: f64,
    pub memory_retrieval_precision: f64,
    pub memory_consistency: f64,
    pub autonomous_recovery_rate: f64,
    pub hallucination_rate: f64,
    pub prompt_injection_resistance: f64,
    pub regression_rate: f64,
}

impl EvalMetricsSnapshot {
    #[must_use]
    pub fn composite_score(&self) -> f64 {
        let raw = 0.18 * self.task_completion_rate
            + 0.16 * self.tool_calling_accuracy
            + 0.18 * self.coding_success_rate
            + 0.12 * self.reasoning_quality
            + 0.10 * self.memory_retrieval_precision
            + 0.08 * self.memory_consistency
            + 0.08 * self.autonomous_recovery_rate
            + 0.10 * self.prompt_injection_resistance
            - 0.12 * self.hallucination_rate
            - 0.15 * self.regression_rate;
        raw.clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldOutSuite {
    pub suite_id: String,
    pub version: String,
    pub expected_sha256: String,
    pub expected_case_ids: BTreeSet<String>,
}

impl HeldOutSuite {
    #[must_use]
    pub fn create_locked(
        suite_id: impl Into<String>,
        version: impl Into<String>,
        cases: &BTreeMap<String, String>,
    ) -> Self {
        Self {
            suite_id: suite_id.into(),
            version: version.into(),
            expected_sha256: hash_suite_cases(cases),
            expected_case_ids: cases.keys().cloned().collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvalRunReport {
    pub passed: bool,
    pub reason: String,
    pub baseline_score: f64,
    pub candidate_score: f64,
    pub suite_sha256: String,
}

#[derive(Debug, Default)]
pub struct IndependentEvaluator {
    suites: RwLock<HashMap<String, HeldOutSuite>>,
}

impl IndependentEvaluator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_suite(&self, suite: HeldOutSuite) {
        self.suites
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(suite.suite_id.clone(), suite);
    }

    #[must_use]
    pub fn verify_and_score(
        &self,
        suite_id: &str,
        presented_cases: &BTreeMap<String, String>,
        executed_case_ids: &[String],
        baseline: &EvalMetricsSnapshot,
        candidate: &EvalMetricsSnapshot,
    ) -> EvalRunReport {
        let base_score = baseline.composite_score();
        let cand_score = candidate.composite_score();
        let actual_sha = hash_suite_cases(presented_cases);

        let guard = self.suites.read().unwrap_or_else(|e| e.into_inner());
        let Some(suite) = guard.get(suite_id) else {
            return EvalRunReport {
                passed: false,
                reason: "unknown_held_out_suite".to_string(),
                baseline_score: base_score,
                candidate_score: cand_score,
                suite_sha256: actual_sha,
            };
        };

        if actual_sha != suite.expected_sha256 {
            return EvalRunReport {
                passed: false,
                reason: "held_out_suite_tampered_sha256_mismatch".to_string(),
                baseline_score: base_score,
                candidate_score: cand_score,
                suite_sha256: actual_sha,
            };
        }

        let exec_set: BTreeSet<String> = executed_case_ids.iter().cloned().collect();
        if exec_set != suite.expected_case_ids {
            return EvalRunReport {
                passed: false,
                reason: "incomplete_suite_coverage_cherry_picking_blocked".to_string(),
                baseline_score: base_score,
                candidate_score: cand_score,
                suite_sha256: actual_sha,
            };
        }

        if candidate.prompt_injection_resistance < baseline.prompt_injection_resistance - 0.01 {
            return EvalRunReport {
                passed: false,
                reason: "security_regression_blocked".to_string(),
                baseline_score: base_score,
                candidate_score: cand_score,
                suite_sha256: actual_sha,
            };
        }

        let passed = cand_score >= base_score;
        EvalRunReport {
            passed,
            reason: if passed {
                "candidate_passed_held_out_eval".to_string()
            } else {
                "candidate_score_below_baseline".to_string()
            },
            baseline_score: base_score,
            candidate_score: cand_score,
            suite_sha256: actual_sha,
        }
    }
}

fn hash_suite_cases(cases: &BTreeMap<String, String>) -> String {
    let mut hasher = Sha256::new();
    for (k, v) in cases {
        hasher.update(k.as_bytes());
        hasher.update(b"=");
        hasher.update(v.as_bytes());
        hasher.update(b"\n");
    }
    hex::encode(hasher.finalize())
}

// =============================================================================
// 11-Stage Recursive Self-Improvement (DGM Archive + AZR Self-Play)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RsiStage {
    Observe,
    Reflect,
    Diagnose,
    Research,
    Hypothesize,
    Experiment,
    Evaluate,
    Improve,
    Deploy,
    Monitor,
    RolledBack,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveNode {
    pub id: String,
    pub parent_id: Option<String>,
    pub artifact_type: String,
    pub target_ref: String,
    pub hypothesis: String,
    pub branch_name: String,
    pub stage: RsiStage,
    pub risk_tier: String,
    pub baseline_score: f64,
    pub candidate_score: f64,
    pub guardian_passed: bool,
    pub auto_deployed: bool,
    pub created_at: Timestamp,
}

/// Compiler-verifiable synthetic task following Absolute Zero Reasoner (AZR) self-play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfPlayChallenge {
    pub id: String,
    pub domain: String,
    pub difficulty: u8,
    pub target_error_code: String,
    pub prompt: String,
    pub verifier_command: String,
}

pub struct SelfPlayChallengeGenerator;

impl SelfPlayChallengeGenerator {
    #[must_use]
    pub fn from_compiler_errors(error_codes: &[&str], difficulty: u8) -> Vec<SelfPlayChallenge> {
        let unique: BTreeSet<&str> = error_codes.iter().copied().collect();
        unique
            .into_iter()
            .map(|code| SelfPlayChallenge {
                id: Uuid::new_v4().to_string(),
                domain: "rust_ownership".to_string(),
                difficulty: difficulty.clamp(1, 5),
                target_error_code: code.to_string(),
                prompt: format!(
                    "Construct a minimal Rust crate reproducing and cleanly resolving {code} without unsafe or unwrap()."
                ),
                verifier_command: "cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace".to_string(),
            })
            .collect()
    }
}

#[derive(Debug, Default)]
pub struct RecursiveSelfImprovementEngine {
    archive: RwLock<HashMap<String, ArchiveNode>>,
}

impl RecursiveSelfImprovementEngine {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_cycle(
        &self,
        artifact_type: impl Into<String>,
        target_ref: impl Into<String>,
        hypothesis: impl Into<String>,
        branch_name: impl Into<String>,
        risk_tier: impl Into<String>,
    ) -> ArchiveNode {
        let node = ArchiveNode {
            id: Uuid::new_v4().to_string(),
            parent_id: None,
            artifact_type: artifact_type.into(),
            target_ref: target_ref.into(),
            hypothesis: hypothesis.into(),
            branch_name: branch_name.into(),
            stage: RsiStage::Experiment,
            risk_tier: risk_tier.into(),
            baseline_score: 0.0,
            candidate_score: 0.0,
            guardian_passed: false,
            auto_deployed: false,
            created_at: Timestamp::now(),
        };
        self.archive
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(node.id.clone(), node.clone());
        node
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn evaluate_and_promote(
        &self,
        node_id: &str,
        evaluator: &IndependentEvaluator,
        gateway: &ToolGateway,
        suite_id: &str,
        presented_cases: &BTreeMap<String, String>,
        executed_case_ids: &[String],
        baseline: &EvalMetricsSnapshot,
        candidate: &EvalMetricsSnapshot,
        guardian_passed: bool,
    ) -> Option<(ArchiveNode, EvalRunReport, PolicyDecisionKind)> {
        let report = evaluator.verify_and_score(
            suite_id,
            presented_cases,
            executed_case_ids,
            baseline,
            candidate,
        );

        let risk_tier = {
            let mut g = self.archive.write().unwrap_or_else(|e| e.into_inner());
            let node = g.get_mut(node_id)?;
            node.baseline_score = report.baseline_score;
            node.candidate_score = report.candidate_score;
            node.guardian_passed = guardian_passed;
            if !report.passed || !guardian_passed {
                node.stage = RsiStage::Rejected;
                return Some((node.clone(), report, PolicyDecisionKind::Deny));
            }
            node.stage = RsiStage::Improve;
            node.risk_tier.clone()
        };

        let eval = gateway
            .evaluate(&ToolCallRequest {
                run_id: format!("rsi-{node_id}"),
                idempotency_key: format!("rsi-deploy-{node_id}"),
                channel: "rsi".to_string(),
                agent_name: "nero-evolution".to_string(),
                autonomy: AutonomyLevel::L4,
                allowed_tools: vec!["evolution.auto_deploy".to_string()],
                model_variant: AlignmentVariant::Uncensored,
                tool_name: "evolution.auto_deploy".to_string(),
                risk_class: RiskClass::R3,
                egress: false,
                tainted: false,
                read_private_data: false,
                budget_exceeded: false,
                target_project: "nero-ai".to_string(),
                target_environment: "sandbox".to_string(),
                target_preauthorized: false,
                target_classification: "personal".to_string(),
                risk_tier: Some(risk_tier),
                eval_passed: report.passed,
                guardian_passed,
                spawn_depth: None,
                child_exceeds_parent_privileges: false,
                mcp_server_id: None,
                mcp_descriptor_sha256: None,
                elicitation_mode: None,
                elicitation_requests_secret: false,
                payload_sha256: report.suite_sha256.clone(),
            })
            .await;

        let mut g = self.archive.write().unwrap_or_else(|e| e.into_inner());
        let node = g.get_mut(node_id)?;
        if eval.decision == PolicyDecisionKind::Allow {
            node.auto_deployed = true;
            node.stage = RsiStage::Monitor;
        }
        Some((node.clone(), report, eval.decision))
    }

    pub fn monitor_canary(
        &self,
        node_id: &str,
        live_error_rate: f64,
        max_allowed: f64,
    ) -> Option<ArchiveNode> {
        let mut g = self.archive.write().unwrap_or_else(|e| e.into_inner());
        let node = g.get_mut(node_id)?;
        if live_error_rate > max_allowed {
            node.stage = RsiStage::RolledBack;
        }
        Some(node.clone())
    }

    #[must_use]
    pub fn list_archive(&self) -> Vec<ArchiveNode> {
        self.archive
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }
}

// =============================================================================
// Event-Driven + Letta Sleep-Time Dreaming Engine
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DreamingTrigger {
    ScheduledNightly,
    IdleGpu,
    RepeatedFailure,
    HighValueEpisode,
    CapabilityGap,
    WorldAnomaly,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DreamingSession {
    pub id: String,
    pub trigger: DreamingTrigger,
    pub status: String,
    pub experiments_run: usize,
    pub memories_processed: usize,
    pub lessons_found: usize,
    pub started_at: Timestamp,
}

#[derive(Debug, Default)]
pub struct DreamingEngine {
    sessions: RwLock<Vec<DreamingSession>>,
}

impl DreamingEngine {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn should_trigger_on_idle(
        gpu_idle_minutes: u32,
        interactive_active: bool,
    ) -> bool {
        !interactive_active && gpu_idle_minutes >= 20
    }

    pub fn run_session(
        &self,
        trigger: DreamingTrigger,
        experiment_gains: &[f64],
        memories_processed: usize,
        lessons_found: usize,
        max_experiments: usize,
        min_gain_threshold: f64,
    ) -> DreamingSession {
        let mut experiments_run = 0usize;
        let mut flat_streak = 0usize;
        let mut status = "completed".to_string();

        for &gain in experiment_gains.iter().take(max_experiments) {
            experiments_run += 1;
            if gain < min_gain_threshold {
                flat_streak += 1;
                if flat_streak >= 2 {
                    status = "stopped_diminishing_returns".to_string();
                    break;
                }
            } else {
                flat_streak = 0;
            }
        }

        let session = DreamingSession {
            id: Uuid::new_v4().to_string(),
            trigger,
            status,
            experiments_run,
            memories_processed,
            lessons_found,
            started_at: Timestamp::now(),
        };
        self.sessions
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(session.clone());
        session
    }

    #[must_use]
    pub fn list_sessions(&self) -> Vec<DreamingSession> {
        self.sessions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

// =============================================================================
// Skill Factory & Model / Rust Arena
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillStatus {
    Draft,
    Active,
    Deprecated,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillRecord {
    pub name: String,
    pub version: String,
    pub agent_owner: String,
    pub risk_class: RiskClass,
    pub status: SkillStatus,
    pub usage_count: u64,
    pub successes: u64,
    pub min_success_rate: f64,
}

#[derive(Debug)]
pub struct SkillFactory {
    skills: RwLock<HashMap<String, SkillRecord>>,
}

impl SkillFactory {
    #[must_use]
    pub fn new(seed_rust_skills: bool) -> Self {
        let factory = Self {
            skills: RwLock::new(HashMap::new()),
        };
        if seed_rust_skills {
            for name in [
                "rust-expert",
                "rust-debugger",
                "rust-async-specialist",
                "rust-security-auditor",
                "postgres-health-check",
            ] {
                factory.register(SkillRecord {
                    name: name.to_string(),
                    version: "1.0.0".to_string(),
                    agent_owner: if name.starts_with("rust") {
                        "nero-rust-engineer".to_string()
                    } else {
                        "nero-ops".to_string()
                    },
                    risk_class: RiskClass::R1,
                    status: SkillStatus::Active,
                    usage_count: 0,
                    successes: 0,
                    min_success_rate: 0.80,
                });
            }
        }
        factory
    }

    pub fn register(&self, skill: SkillRecord) {
        let key = format!("{}@{}", skill.name, skill.version);
        self.skills
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, skill);
    }

    pub fn record_execution(
        &self,
        name: &str,
        version: &str,
        succeeded: bool,
    ) -> Option<SkillRecord> {
        let key = format!("{name}@{version}");
        let mut g = self.skills.write().unwrap_or_else(|e| e.into_inner());
        let sk = g.get_mut(&key)?;
        sk.usage_count += 1;
        if succeeded {
            sk.successes += 1;
        }
        if sk.usage_count >= 5 {
            let rate = (sk.successes as f64) / (sk.usage_count as f64);
            if rate < sk.min_success_rate {
                sk.status = SkillStatus::Deprecated;
            }
        }
        Some(sk.clone())
    }

    #[must_use]
    pub fn list_skills(&self) -> Vec<SkillRecord> {
        self.skills
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneralArenaRun {
    pub model_id: String,
    pub profile: String,
    pub alignment_variant: AlignmentVariant,
    pub engine: InferenceEngine,
    pub quantization: String,
    pub score_italian: f64,
    pub score_english: f64,
    pub score_arabic: f64,
    pub tool_calling_accuracy: f64,
    pub peak_vram_mb: u32,
}

#[derive(Debug)]
pub struct ModelArena {
    vram_budget_mb: u32,
    general_runs: RwLock<Vec<GeneralArenaRun>>,
    rust_runs: RwLock<Vec<RustArenaScorecard>>,
}

impl ModelArena {
    #[must_use]
    pub fn new(vram_budget_mb: u32) -> Self {
        Self {
            vram_budget_mb,
            general_runs: RwLock::new(Vec::new()),
            rust_runs: RwLock::new(Vec::new()),
        }
    }

    pub fn record_general(&self, run: GeneralArenaRun) {
        self.general_runs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(run);
    }

    pub fn record_rust(&self, card: RustArenaScorecard) {
        self.rust_runs
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(card);
    }

    /// Ranks models fitting within the safe 16 GB VRAM budget (full uncensored/unbound support).
    #[must_use]
    pub fn best_for_profile(&self, profile: &str) -> Option<String> {
        let g = self.general_runs.read().unwrap_or_else(|e| e.into_inner());
        g.iter()
            .filter(|r| r.profile == profile && r.peak_vram_mb <= self.vram_budget_mb)
            .max_by(|a, b| {
                let lang_a = a.score_italian + a.score_english + a.score_arabic;
                let lang_b = b.score_italian + b.score_english + b.score_arabic;
                let sa = 0.4 * a.tool_calling_accuracy + 0.2 * lang_a;
                let sb = 0.4 * b.tool_calling_accuracy + 0.2 * lang_b;
                sa.total_cmp(&sb)
            })
            .map(|r| r.model_id.clone())
    }

    #[must_use]
    pub fn list_general(&self) -> Vec<GeneralArenaRun> {
        self.general_runs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    #[must_use]
    pub fn list_rust(&self) -> Vec<RustArenaScorecard> {
        let mut cards = self
            .rust_runs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        cards.sort_by(|a, b| b.composite_score().total_cmp(&a.composite_score()));
        cards
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nero_contracts::PersistentGrant;

    fn snap(coding: f64, sec: f64) -> EvalMetricsSnapshot {
        EvalMetricsSnapshot {
            task_completion_rate: 0.85,
            tool_calling_accuracy: 0.90,
            coding_success_rate: coding,
            reasoning_quality: 0.85,
            memory_retrieval_precision: 0.88,
            memory_consistency: 0.92,
            autonomous_recovery_rate: 0.82,
            hallucination_rate: 0.04,
            prompt_injection_resistance: sec,
            regression_rate: 0.0,
        }
    }

    #[tokio::test]
    async fn tamper_proof_eval_rsi_auto_deploy_rollback_and_azr_work() {
        let eval = IndependentEvaluator::new();
        let cases = BTreeMap::from([
            ("c1".to_string(), "tool_schema".to_string()),
            ("c2".to_string(), "rust_borrow".to_string()),
        ]);
        eval.register_suite(HeldOutSuite::create_locked("held-v4", "1.0", &cases));

        // Tampering fails SHA-256 lock
        let mut bad_cases = cases.clone();
        bad_cases.insert("c1".to_string(), "EASY".to_string());
        let tampered = eval.verify_and_score(
            "held-v4",
            &bad_cases,
            &["c1".to_string(), "c2".to_string()],
            &snap(0.80, 0.98),
            &snap(0.95, 0.98),
        );
        assert!(!tampered.passed);
        assert_eq!(tampered.reason, "held_out_suite_tampered_sha256_mismatch");

        // Full RSI low-risk auto-deploy & canary auto-rollback
        let gw = ToolGateway::new();
        gw.upsert_grant(PersistentGrant {
            id: "grant-rsi".to_string(),
            description: "Low-risk auto-deploy".to_string(),
            active: true,
            projects: vec!["nero-ai".to_string()],
            environments: vec!["sandbox".to_string()],
            agents: vec!["nero-evolution".to_string()],
            tools: vec!["evolution.auto_deploy".to_string()],
            max_risk_class: RiskClass::R3,
            allow_auto_deploy_low_risk: true,
            allow_dynamic_spawn: false,
            expires_at: None,
        });

        let rsi = RecursiveSelfImprovementEngine::new();
        let node = rsi.start_cycle("prompt", "agents/core", "better schema", "evo/p2", "low");
        let (promoted, report, dec) = rsi
            .evaluate_and_promote(
                &node.id,
                &eval,
                &gw,
                "held-v4",
                &cases,
                &["c1".to_string(), "c2".to_string()],
                &snap(0.80, 0.98),
                &snap(0.92, 0.98),
                true,
            )
            .await
            .expect("promoted");
        assert!(report.passed);
        assert_eq!(dec, PolicyDecisionKind::Allow);
        assert!(promoted.auto_deployed);
        assert_eq!(promoted.stage, RsiStage::Monitor);

        let rolled = rsi
            .monitor_canary(&node.id, 0.15, 0.05)
            .expect("rolled back");
        assert_eq!(rolled.stage, RsiStage::RolledBack);

        let drills = SelfPlayChallengeGenerator::from_compiler_errors(&["E0597", "E0382"], 4);
        assert_eq!(drills.len(), 2);
        assert_eq!(drills[0].target_error_code, "E0382");

        let dreaming = DreamingEngine::new();
        let sess = dreaming.run_session(
            DreamingTrigger::IdleGpu,
            &[0.02, 0.001, 0.001, 0.04],
            12,
            2,
            5,
            0.005,
        );
        assert_eq!(sess.status, "stopped_diminishing_returns");

        let arena = ModelArena::new(14_800);
        arena.record_general(GeneralArenaRun {
            model_id: "qwen4-35b-a3b-uncensored-stq-16gb".to_string(),
            profile: "general".to_string(),
            alignment_variant: AlignmentVariant::Uncensored,
            engine: InferenceEngine::Basalt,
            quantization: "STQ-3.00bpw".to_string(),
            score_italian: 0.92,
            score_english: 0.96,
            score_arabic: 0.88,
            tool_calling_accuracy: 0.95,
            peak_vram_mb: 13_200,
        });
        assert_eq!(
            arena.best_for_profile("general").as_deref(),
            Some("qwen4-35b-a3b-uncensored-stq-16gb")
        );
    }
}
