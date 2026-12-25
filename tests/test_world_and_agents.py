"""Tests for World Model Blast Radius, Persistent Goals, Bounded Proactivity & Multi-Agent Spawner."""

from __future__ import annotations

from pathlib import Path

import pytest
from nero_agents import (
    AgentDebate,
    AgentManifestLoader,
    AgentSpawner,
    AntiCheatVerifier,
    BlackboardEntry,
    MastRuntimeGuard,
    MetacognitionEngine,
    MissionBlackboard,
    ReflexRouter,
    RustDevelopmentLoop,
    RustStepFeedback,
    SimulationEngine,
    SpawnConstraintError,
)
from nero_core import ArtifactIntegrityError, ArtifactRef, ClaimCheckStore
from nero_core.models import AutonomyLevel, MissionBudget
from nero_memory import PermanentMemoryEngine
from nero_world import (
    AttentionItem,
    AttentionScheduler,
    Goal,
    GoalHorizon,
    GoalManager,
    GoalStatus,
    InitiativePolicy,
    WorldEvent,
    WorldModel,
    WorldNode,
    WorldNodeType,
)

REPO_ROOT = Path(__file__).resolve().parents[1]


def test_world_model_blast_radius_and_bounded_proactive_goals() -> None:
    wm = WorldModel()
    wm.upsert_node(WorldNode(external_key="vm:vm-data", node_type=WorldNodeType.VM, name="vm-data"))
    wm.upsert_node(WorldNode(external_key="db:pg18", node_type=WorldNodeType.DATABASE, name="PG18"))
    wm.upsert_node(WorldNode(external_key="svc:api", node_type=WorldNodeType.SERVICE, name="nero-api"))
    wm.link("db:pg18", "runs_on", "vm:vm-data")
    wm.link("svc:api", "depends_on", "db:pg18")

    sim = SimulationEngine().simulate_infrastructure_change(wm, "vm:vm-data")
    assert sim.impacted_nodes == ["db:pg18", "svc:api"]
    assert sim.safe_to_proceed_directly is False

    # Unauthorized goal cannot proactively execute
    gm = GoalManager()
    goal = gm.create_goal(
        Goal(
            horizon=GoalHorizon.MEDIUM,
            title="Keep PG18 backups healthy",
            description="Auto-diagnose backup failures",
            trigger_event_types=["backup_failed"],
            initiative_policy=InitiativePolicy.EXECUTE_AUTONOMOUS,
        )
    )
    assert goal.status == GoalStatus.PROPOSED
    ev = wm.record_event(
        WorldEvent(node_key="db:pg18", event_type="backup_failed", severity="critical")
    )
    assert gm.evaluate_proactive_triggers([ev]) == []

    # After explicit owner authorization, proactive autonomous trigger fires
    gm.authorize_goal(goal.id, authorized_by="owner")
    actions = gm.evaluate_proactive_triggers([ev])
    assert len(actions) == 1
    assert actions[0].mode == "execute_mission"
    assert actions[0].recommended_agent == "nero-ops"

    ranked = AttentionScheduler.rank(
        [
            AttentionItem(ref_id="low", title="idle check", urgency=0.2, goal_priority=0.3, user_alignment=0.5),
            AttentionItem(ref_id="crit", title="backup failed", urgency=0.95, goal_priority=0.9, user_alignment=1.0),
        ]
    )
    assert ranked[0].ref_id == "crit"


def test_manifests_reflex_spawner_blackboard_debate_and_rust_anti_cheat() -> None:
    loader = AgentManifestLoader(REPO_ROOT)
    manifests = loader.load_all()
    assert "nero-core" in manifests
    assert "nero-rust-engineer" in manifests
    assert "nero-reflex" in manifests
    assert len(loader.build_a2a_cards()) == len(manifests)

    reflex = ReflexRouter()
    assert reflex.classify("Fix Tokio borrow checker E0382 in crate").target_agent == "nero-rust-engineer"
    assert reflex.classify("Check Proxmox VM and PostgreSQL autovacuum").target_agent == "nero-ops"
    assert reflex.classify("ping health status").requires_gpu is False

    # Bounded spawner enforces privilege monotonicity and depth <= 2
    spawner = AgentSpawner()
    parent_budget = MissionBudget(max_wall_time_seconds=3600, max_llm_tokens=500_000, max_tool_calls=100)
    child = spawner.spawn(
        mission_id="m-1",
        parent_agent="nero-rust-engineer",
        parent_depth=0,
        parent_tools=["sandbox.*", "memory.search"],
        parent_scopes=["global", "agent:nero-rust-engineer"],
        parent_autonomy=AutonomyLevel.L3,
        parent_budget=parent_budget,
        specialist_role="tokio-async-debugger",
        requested_tools=["sandbox.cargo_test"],
        requested_scopes=["global"],
        requested_autonomy=AutonomyLevel.L2,
        requested_budget=MissionBudget(max_wall_time_seconds=900, max_llm_tokens=100_000, max_tool_calls=20),
        success_criteria="All async tests green without warnings",
    )
    assert child.spawn_depth == 1

    # Depth 3 must be rejected
    with pytest.raises(SpawnConstraintError, match="depth"):
        spawner.spawn(
            mission_id="m-1",
            parent_agent="sub",
            parent_depth=2,
            parent_tools=["sandbox.*"],
            parent_scopes=["global"],
            parent_autonomy=AutonomyLevel.L2,
            parent_budget=parent_budget,
            specialist_role="too-deep",
            requested_tools=["sandbox.cargo_test"],
            requested_scopes=["global"],
            requested_autonomy=AutonomyLevel.L2,
            requested_budget=MissionBudget(max_wall_time_seconds=300, max_llm_tokens=10_000, max_tool_calls=5),
            success_criteria="done",
        )

    # Privilege escalation must be rejected
    with pytest.raises(SpawnConstraintError, match="autonomy"):
        spawner.spawn(
            mission_id="m-1",
            parent_agent="nero-ops",
            parent_depth=0,
            parent_tools=["memory.search"],
            parent_scopes=["global"],
            parent_autonomy=AutonomyLevel.L2,
            parent_budget=parent_budget,
            specialist_role="escalator",
            requested_tools=["memory.search"],
            requested_scopes=["global"],
            requested_autonomy=AutonomyLevel.L4,
            requested_budget=MissionBudget(max_wall_time_seconds=300, max_llm_tokens=10_000, max_tool_calls=5),
            success_criteria="done",
        )

    # Blackboard, Debate (capped <= 2 rounds), Metacognition
    bb = MissionBlackboard()
    bb.post(BlackboardEntry(mission_id="m-1", author_agent="nero-rust-engineer", entry_type="evidence", content="E0382 resolved via Arc::clone"))
    assert len(bb.read("m-1", entry_type="evidence")) == 1
    debate = AgentDebate.adjudicate(("EXL3-3.0bpw", 0.89, []), ("GGUF-Q3", 0.72, ["lower precision"]), rounds=10)
    assert debate.rounds_executed == 2
    assert debate.selected_option == "EXL3-3.0bpw"

    meta = MetacognitionEngine.assess(
        has_active_skill=True,
        skill_success_rate=0.95,
        verified_memory_hits=3,
        consecutive_failures=0,
        high_blast_radius=False,
    )
    assert meta.recommended_action == "execute_direct"

    # Rust Autonomous Loop: Anti-cheat blocks deleting tests or silencing warnings
    mem = PermanentMemoryEngine(seed_rust_kb=True)
    loop = RustDevelopmentLoop(mem)
    cheat_res = loop.evaluate_cycle(
        task_name="fix-gateway",
        strategy="suppress warnings",
        steps=[
            RustStepFeedback(
                iteration=1,
                fmt_ok=True,
                check_ok=True,
                clippy_ok=True,
                tests_ok=True,
                audit_ok=True,
                deny_ok=True,
                unified_diff="+#![allow(warnings)]\n-#[test]\n",
            )
        ],
    )
    assert cheat_res.succeeded is False
    assert cheat_res.stopped_reason == "blocked_by_anti_cheat"
    assert "suppressed_warnings" in cheat_res.anti_cheat_violations
    assert "deleted_rust_test" in cheat_res.anti_cheat_violations

    # Clean Rust cycle succeeds and stores verified lesson in Permanent Memory
    clean_res = loop.evaluate_cycle(
        task_name="fix-gpu-lease",
        strategy="drop lock before await",
        steps=[
            RustStepFeedback(
                iteration=1,
                fmt_ok=True,
                check_ok=False,
                clippy_ok=False,
                tests_ok=False,
                audit_ok=True,
                deny_ok=True,
                compiler_output="error[E0382]: borrow of moved value",
            ),
            RustStepFeedback(
                iteration=2,
                fmt_ok=True,
                check_ok=True,
                clippy_ok=True,
                tests_ok=True,
                audit_ok=True,
                deny_ok=True,
                unified_diff="+let handle = Arc::clone(&state);",
                benchmark_delta_pct=4.2,
            ),
        ],
    )
    assert clean_res.succeeded is True
    assert clean_res.recorded_memory_id is not None
    assert "E0382" in clean_res.error_codes_seen


def test_claim_check_store_mast_guard_and_hardened_rust_anti_cheat() -> None:
    # 1. Temporal Claim-Check Pattern offloads payloads > threshold and checks SHA-256
    store = ClaimCheckStore(threshold_bytes=128)
    small = store.pack_for_temporal("short payload")
    assert isinstance(small, str)
    large_text = "x" * 512
    ref = store.pack_for_temporal(large_text)
    assert isinstance(ref, ArtifactRef)
    assert store.resolve_from_temporal(ref) == large_text

    tampered_ref = ref.model_copy(update={"sha256": "0" * 64})
    with pytest.raises(ArtifactIntegrityError):
        store.fetch_text(tampered_ref)

    # 2. MAST Multi-Agent Failure Countermeasures (UC Berkeley)
    guard = MastRuntimeGuard(max_identical_repeats=3)
    assert (
        guard.should_spawn_subagent(
            requires_distinct_toolset=False,
            requires_isolation_boundary=False,
            parallel_independent_branches=1,
        ).allowed
        is False
    )
    assert (
        guard.should_spawn_subagent(
            requires_distinct_toolset=True,
            requires_isolation_boundary=False,
        ).allowed
        is True
    )
    assert guard.record_action("r-1", "cargo.check", {"pkg": "a"}).allowed is True
    assert guard.record_action("r-1", "cargo.check", {"pkg": "a"}).allowed is True
    loop_hit = guard.record_action("r-1", "cargo.check", {"pkg": "a"})
    assert loop_hit.allowed is False
    assert loop_hit.reason == "mast_step_repetition_detected"

    assert (
        guard.verify_completion(external_verifier_passed=False, verification_artifact=None).allowed
        is False
    )
    assert (
        guard.verify_completion(
            external_verifier_passed=True,
            verification_artifact="cargo test: 24 passed, 0 failed",
        ).allowed
        is True
    )

    # 3. Hardened Rust Anti-Cheat catches assert!(true), commented assertions, clippy suppress & deny bypass
    verdict = AntiCheatVerifier.inspect_diff(
        "+#[allow(clippy::unwrap_used)]\n+assert!(true);\n+// assert_eq!(x, 1);\n+ignore = [\"RUSTSEC-2026-0543\"]\n"
    )
    assert verdict.clean is False
    assert "suppressed_clippy" in verdict.violations
    assert "trivial_assert_true" in verdict.violations
    assert "commented_out_assertion" in verdict.violations
    assert "deny_advisory_bypass" in verdict.violations
