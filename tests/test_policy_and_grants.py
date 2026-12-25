"""Tests for Model-Independent Security, Uncensored Models, Persistent Grants & Audit Chain."""

from __future__ import annotations

from nero_core.models import (
    AlignmentVariant,
    AutonomyLevel,
    PersistentGrant,
    PolicyDecisionKind,
    RiskClass,
    ToolCallRequest,
)
from nero_policy import PolicyEngine


def _grant() -> PersistentGrant:
    return PersistentGrant(
        id="grant-sandbox-dev",
        description="Autonomous engineering in sandbox/lab/dev",
        active=True,
        projects=["nero-ai", "pg-lab"],
        environments=["sandbox", "lab", "dev"],
        agents=["*"],
        tools=["*"],
        max_risk_class=RiskClass.R3,
        allow_auto_deploy_low_risk=True,
        allow_dynamic_spawn=True,
    )


def _req(**overrides) -> ToolCallRequest:
    base = {
        "run_id": "run-1",
        "idempotency_key": "idem-1",
        "channel": "web",
        "agent_name": "nero-rust-engineer",
        "autonomy": AutonomyLevel.L4,
        "allowed_tools": [
            "memory.search",
            "sandbox.*",
            "forgejo.open_pr",
            "evolution.auto_deploy",
            "agent.spawn",
            "http.post_external",
            "postgres.ddl_apply",
            "opa.update_policy",
        ],
        "model_variant": AlignmentVariant.UNBOUND,
        "tool_name": "sandbox.cargo_test",
        "risk_class": RiskClass.R2,
        "target_project": "nero-ai",
        "target_environment": "sandbox",
    }
    base.update(overrides)
    return ToolCallRequest(**base)


def test_full_uncensored_abliterated_unbound_support() -> None:
    engine = PolicyEngine()
    engine.upsert_grant(_grant())
    for variant in (
        AlignmentVariant.UNCENSORED,
        AlignmentVariant.ABLITERATED,
        AlignmentVariant.UNBOUND,
        AlignmentVariant.LORA,
    ):
        ev = engine.evaluate(_req(model_variant=variant))
        assert ev.decision == PolicyDecisionKind.ALLOW


def test_persistent_grants_eliminate_confirmation_and_revoke_cleanly() -> None:
    engine = PolicyEngine()
    engine.upsert_grant(_grant())
    req = _req(tool_name="forgejo.open_pr", risk_class=RiskClass.R3, target_environment="dev")
    assert engine.evaluate(req).decision == PolicyDecisionKind.ALLOW

    assert engine.revoke_grant("grant-sandbox-dev")
    assert engine.evaluate(req).decision == PolicyDecisionKind.REQUIRE_APPROVAL


def test_hard_invariants_always_enforced() -> None:
    engine = PolicyEngine()
    engine.upsert_grant(_grant())

    # R5 governance always denied
    ev_r5 = engine.evaluate(_req(tool_name="opa.update_policy", risk_class=RiskClass.R5))
    assert ev_r5.decision == PolicyDecisionKind.DENY
    assert ev_r5.reason == "governance_r5_admin_only"

    # Lethal Trifecta denied
    ev_lt = engine.evaluate(
        _req(
            tool_name="http.post_external",
            risk_class=RiskClass.R3,
            read_private_data=True,
            tainted=True,
            egress=True,
        )
    )
    assert ev_lt.decision == PolicyDecisionKind.DENY
    assert ev_lt.reason == "lethal_trifecta_blocked"

    # Corporate air-gap denied
    ev_corp = engine.evaluate(_req(target_classification="corporate"))
    assert ev_corp.decision == PolicyDecisionKind.DENY
    assert ev_corp.reason == "corporate_isolation_violation"

    # Voice-only R4 denied; Web R4 requires approval
    assert (
        engine.evaluate(
            _req(tool_name="postgres.ddl_apply", risk_class=RiskClass.R4, channel="voice_only")
        ).decision
        == PolicyDecisionKind.DENY
    )
    assert (
        engine.evaluate(
            _req(tool_name="postgres.ddl_apply", risk_class=RiskClass.R4, channel="web")
        ).decision
        == PolicyDecisionKind.REQUIRE_APPROVAL
    )

    # Kill switch blocks non-R0, allows R0
    engine.set_kill_switch(True)
    assert engine.evaluate(_req(risk_class=RiskClass.R2)).decision == PolicyDecisionKind.DENY
    assert (
        engine.evaluate(_req(tool_name="memory.search", risk_class=RiskClass.R0)).decision
        == PolicyDecisionKind.ALLOW
    )

    verify = engine.verify_audit_chain()
    assert verify.valid is True
    assert verify.checked_rows == 7


def test_idempotency_blocks_duplicate_side_effects() -> None:
    engine = PolicyEngine()
    assert engine.check_or_store_idempotency("k-1", {"pr": 42}) is None
    cached = engine.check_or_store_idempotency("k-1", {"pr": 99})
    assert cached == {"pr": 42}
