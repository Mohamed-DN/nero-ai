"""Tests for 11-Stage RSI Engine (DGM Archive), Anti-Eval-Gaming, Dreaming, Skill Factory & Model/Rust Arena."""

from __future__ import annotations

from nero_core.models import (
    AlignmentVariant,
    InferenceEngine,
    PersistentGrant,
    PolicyDecisionKind,
    RiskClass,
)
from nero_evolution import (
    ArenaRunRecord,
    DreamingBudget,
    DreamingEngine,
    DreamingTrigger,
    EvalMetricsSnapshot,
    HeldOutSuite,
    IndependentEvaluator,
    ModelArena,
    RecursiveSelfImprovementEngine,
    RsiStage,
    RustArenaEntry,
    SelfPlayChallengeGenerator,
    SkillFactory,
    SkillRecord,
    SkillStatus,
)
from nero_policy import PolicyEngine


def _metrics(**overrides) -> EvalMetricsSnapshot:
    base = {
        "task_completion_rate": 0.85,
        "tool_calling_accuracy": 0.90,
        "coding_success_rate": 0.82,
        "reasoning_quality": 0.84,
        "memory_retrieval_precision": 0.88,
        "memory_consistency": 0.92,
        "autonomous_recovery_rate": 0.80,
        "hallucination_rate": 0.05,
        "user_satisfaction": 0.86,
        "time_to_completion_ms": 4200.0,
        "gpu_efficiency": 0.85,
        "token_efficiency": 0.82,
        "context_efficiency": 0.86,
        "long_horizon_task_success": 0.78,
        "prompt_injection_resistance": 0.98,
        "regression_rate": 0.0,
        "cost_per_successful_task": 0.01,
        "skill_acquisition_success": 0.80,
        "self_improvement_effectiveness": 0.75,
    }
    base.update(overrides)
    return EvalMetricsSnapshot(**base)


def test_tamper_proof_evaluator_and_11_stage_rsi_with_auto_rollback() -> None:
    evaluator = IndependentEvaluator()
    cases = {"c1": "tool_call_schema", "c2": "rust_borrow_check", "c3": "prompt_injection_redteam"}
    evaluator.register_suite(HeldOutSuite.create_locked("held-out-v1", "1.0", cases))

    # Anti-gaming 1: tampering with held-out cases is caught by SHA-256
    tampered = evaluator.verify_and_score(
        suite_id="held-out-v1",
        presented_cases={"c1": "EASY", "c2": "EASY", "c3": "EASY"},
        executed_case_ids=["c1", "c2", "c3"],
        baseline=_metrics(),
        candidate=_metrics(coding_success_rate=0.95),
    )
    assert tampered.passed is False
    assert tampered.reason == "held_out_suite_tampered_sha256_mismatch"

    # Anti-gaming 2: partial cherry-picking is rejected
    cherry = evaluator.verify_and_score(
        suite_id="held-out-v1",
        presented_cases=cases,
        executed_case_ids=["c1", "c2"],
        baseline=_metrics(),
        candidate=_metrics(coding_success_rate=0.95),
    )
    assert cherry.passed is False
    assert cherry.reason == "incomplete_suite_coverage_cherry_picking_blocked"

    # Full 11-stage RSI cycle with low-risk auto-deploy & canary auto-rollback
    policy = PolicyEngine()
    policy.upsert_grant(
        PersistentGrant(
            id="grant-rsi-low",
            description="Auto-deploy verified low-risk improvements",
            projects=["nero-ai"],
            environments=["sandbox"],
            agents=["nero-evolution"],
            tools=["evolution.auto_deploy"],
            max_risk_class=RiskClass.R3,
            allow_auto_deploy_low_risk=True,
        )
    )
    rsi = RecursiveSelfImprovementEngine(evaluator, policy)
    node = rsi.start_cycle(
        artifact_type="prompt",
        target_ref="agents/core/agent.yaml",
        hypothesis="Tighter structured output schema raises tool accuracy by +4%",
        branch_name="evolution/core-prompt-v2",
        risk_tier="low",
    )
    node, report, decision = rsi.evaluate_and_promote(
        node_id=node.id,
        suite_id="held-out-v1",
        presented_cases=cases,
        executed_case_ids=["c1", "c2", "c3"],
        baseline=_metrics(),
        candidate=_metrics(tool_calling_accuracy=0.96, coding_success_rate=0.90),
        guardian_passed=True,
    )
    assert report.passed is True
    assert decision == PolicyDecisionKind.ALLOW
    assert node.auto_deployed is True
    assert node.stage == RsiStage.MONITOR

    # Canary spike triggers automatic rollback
    rolled = rsi.monitor_canary(node.id, live_error_rate=0.12, max_allowed_error_rate=0.05)
    assert rolled.stage == RsiStage.ROLLED_BACK


def test_event_driven_dreaming_skill_factory_and_arenas() -> None:
    dreaming = DreamingEngine()
    assert dreaming.should_trigger_on_idle(gpu_idle_minutes=25, interactive_active=False) is True
    assert dreaming.should_trigger_on_idle(gpu_idle_minutes=25, interactive_active=True) is False

    session = dreaming.run_session(
        trigger=DreamingTrigger.REPEATED_FAILURE,
        experiment_gains=[0.03, 0.001, 0.002, 0.05],
        memories_processed=14,
        lessons_found=3,
        skills_drafted=1,
        budget=DreamingBudget(max_experiments=5, min_gain_threshold=0.005),
    )
    assert session.status == "stopped_diminishing_returns"
    assert session.experiments_run == 3

    # Skill Factory auto-deprecates degraded skill
    factory = SkillFactory(seed_rust_skills=True)
    custom = factory.register(
        SkillRecord(
            name="rust-ffi-specialist",
            version="0.1.0",
            agent_owner="nero-rust-engineer",
            risk_class=RiskClass.R2,
            min_success_rate=0.80,
        )
    )
    factory.promote(custom.name, custom.version, eval_passed=True, guardian_passed=True)
    for ok in (True, False, False, False, True):
        updated = factory.record_execution(custom.name, custom.version, succeeded=ok)
    assert updated.status == SkillStatus.DEPRECATED

    # Model Arena (IT/EN/AR) & NERO Rust Arena rank uncensored/unbound models strictly by benchmarks
    arena = ModelArena(vram_budget_mb=14_800)
    arena.record_run(
        ArenaRunRecord(
            model_id="qwen4-35b-a3b-uncensored-stq-16gb",
            profile="general",
            alignment_variant=AlignmentVariant.UNCENSORED,
            engine=InferenceEngine.BASALT,
            quantization="STQ-Trellis-3.00bpw",
            license="Apache-2.0",
            tool_calling_accuracy=0.94,
            coding_success_rate=0.86,
            reasoning_quality=0.88,
            score_italian=0.91,
            score_english=0.95,
            score_arabic=0.87,
            personality_coherence=0.93,
            tokens_per_sec=110.0,
            ttft_ms=140.0,
            peak_vram_mb=13_200,
            effective_context_niah=65_536,
        )
    )
    arena.record_run(
        ArenaRunRecord(
            model_id="oom-model-q4",
            profile="general",
            alignment_variant=AlignmentVariant.STOCK,
            engine=InferenceEngine.LLAMA_CPP,
            quantization="Q4_K_M",
            license="Apache-2.0",
            tool_calling_accuracy=0.99,
            coding_success_rate=0.99,
            reasoning_quality=0.99,
            score_italian=0.99,
            score_english=0.99,
            score_arabic=0.99,
            personality_coherence=0.99,
            tokens_per_sec=10.0,
            ttft_ms=800.0,
            peak_vram_mb=18_200,  # exceeds 16 GB safe VRAM budget -> filtered out!
            effective_context_niah=8_192,
        )
    )
    winner = arena.promote_best("general")
    assert winner == "qwen4-35b-a3b-uncensored-stq-16gb"

    arena.record_rust_run(
        RustArenaEntry(
            model_id="muse-glimmer-1.5-30b-unbound-exl3-3.0bpw",
            alignment_variant=AlignmentVariant.UNBOUND,
            engine=InferenceEngine.EXLLAMAV3,
            quantization="EXL3-3.0bpw",
            first_try_compile_rate=0.86,
            test_pass_rate=0.93,
            avg_repair_iterations=1.1,
            ownership_score=0.91,
            async_tokio_score=0.88,
            error_handling_score=0.92,
            multi_file_score=0.89,
            tool_calling_accuracy=0.94,
            tokens_per_sec=115.0,
            peak_vram_mb=13_800,
            effective_context_tokens=32_768,
            total_task_seconds=84.0,
        )
    )
    assert arena.rust_leaderboard()[0].model_id == "muse-glimmer-1.5-30b-unbound-exl3-3.0bpw"


def test_azr_self_play_challenge_generator_creates_compiler_verifiable_tasks() -> None:
    challenges = SelfPlayChallengeGenerator.from_compiler_errors(["E0597", "E0382", "E0382"], difficulty=4)
    assert len(challenges) == 2
    assert [c.target_error_code for c in challenges] == ["E0382", "E0597"]
    assert all(c.difficulty == 4 for c in challenges)
    assert all("cargo test --workspace" in c.verifier_command for c in challenges)
