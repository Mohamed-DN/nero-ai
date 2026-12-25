"""Python Policy Engine with 1:1 parity against policies/tools.rego v3 and Rust nero-tool-gateway."""

from __future__ import annotations

import hashlib
import threading
from dataclasses import dataclass
from typing import Any

from nero_core.models import (
    AuditEntry,
    AutonomyLevel,
    McpElicitationMode,
    McpToolPin,
    PersistentGrant,
    PolicyDecisionKind,
    PolicyEvaluation,
    RiskClass,
    ToolCallRequest,
    utc_now,
)


def compute_mcp_descriptor_sha256(
    server_id: str,
    tool_name: str,
    description: str,
    canonical_schema_json: str,
) -> str:
    """Computes canonical SHA-256 digest of an MCP tool descriptor (matches Rust nero-tool-gateway)."""
    raw = f"{server_id}|{tool_name}|{description}|{canonical_schema_json}"
    return hashlib.sha256(raw.encode("utf-8")).hexdigest()


@dataclass
class AuditVerification:
    valid: bool
    checked_rows: int
    broken_at_seq: int | None = None


def _matches_pattern(value: str, patterns: list[str]) -> bool:
    for pattern in patterns:
        if pattern == "*" or pattern == value:
            return True
        if pattern.endswith("*") and value.startswith(pattern[:-1]):
            return True
    return False


class PolicyEngine:
    """Zero-Trust, model-independent authorization engine with persistent grants & SHA-256 audit."""

    def __init__(self, global_autonomy_ceiling: AutonomyLevel = AutonomyLevel.L4) -> None:
        self._lock = threading.RLock()
        self.kill_switch: bool = False
        self.global_autonomy_ceiling: AutonomyLevel = global_autonomy_ceiling
        self._grants: dict[str, PersistentGrant] = {}
        self._mcp_pins: dict[str, McpToolPin] = {}
        self._idempotency: dict[str, dict[str, Any]] = {}
        self._audit: list[AuditEntry] = []

    def pin_mcp_tool(self, pin: McpToolPin) -> None:
        with self._lock:
            self._mcp_pins[f"{pin.server_id}::{pin.tool_name}"] = pin

    def list_mcp_pins(self) -> list[McpToolPin]:
        with self._lock:
            return list(self._mcp_pins.values())

    def verify_mcp_pin(self, server_id: str, tool_name: str, actual_sha256: str | None) -> bool:
        if not actual_sha256:
            return False
        with self._lock:
            pin = self._mcp_pins.get(f"{server_id}::{tool_name}")
            return pin is not None and pin.descriptor_sha256 == actual_sha256

    def set_kill_switch(self, enabled: bool) -> None:
        with self._lock:
            self.kill_switch = enabled

    def set_global_autonomy(self, ceiling: AutonomyLevel) -> None:
        with self._lock:
            self.global_autonomy_ceiling = ceiling

    def upsert_grant(self, grant: PersistentGrant) -> None:
        with self._lock:
            self._grants[grant.id] = grant

    def revoke_grant(self, grant_id: str) -> bool:
        with self._lock:
            return self._grants.pop(grant_id, None) is not None

    def list_grants(self) -> list[PersistentGrant]:
        with self._lock:
            return list(self._grants.values())

    def check_or_store_idempotency(
        self, key: str, result: dict[str, Any]
    ) -> dict[str, Any] | None:
        """Returns previously stored response if duplicate retry; otherwise stores and returns None."""
        with self._lock:
            if key in self._idempotency:
                return self._idempotency[key]
            self._idempotency[key] = result
            return None

    def evaluate(self, req: ToolCallRequest) -> PolicyEvaluation:
        with self._lock:
            decision, reason, grant_id = self._decide_pure(req)
            entry = self._append_audit(req, decision, reason)
            return PolicyEvaluation(
                decision=decision,
                reason=reason,
                matched_grant_id=grant_id,
                audit_seq_id=entry.seq_id,
                audit_event_hash=entry.event_hash,
            )

    def _decide_pure(
        self, req: ToolCallRequest
    ) -> tuple[PolicyDecisionKind, str, str | None]:
        # Effective autonomy is capped by the live Mission Control global ceiling.
        effective_autonomy = (
            req.autonomy
            if req.autonomy.rank <= self.global_autonomy_ceiling.rank
            else self.global_autonomy_ceiling
        )

        # Hard invariants (never bypassed by grants or model alignment variant)
        if self.kill_switch and req.risk_class != RiskClass.R0:
            return PolicyDecisionKind.DENY, "global_kill_switch_active", None
        if req.risk_class == RiskClass.R5:
            return PolicyDecisionKind.DENY, "governance_r5_admin_only", None
        if req.read_private_data and req.tainted and req.egress:
            return PolicyDecisionKind.DENY, "lethal_trifecta_blocked", None
        if req.budget_exceeded and req.risk_class != RiskClass.R0:
            return PolicyDecisionKind.DENY, "run_budget_exceeded", None
        if req.target_classification == "corporate":
            return PolicyDecisionKind.DENY, "corporate_isolation_violation", None
        if req.tool_name == "agent.spawn" and (
            (req.spawn_depth or 1) > 2 or req.child_exceeds_parent_privileges
        ):
            return PolicyDecisionKind.DENY, "dynamic_spawn_invariant_violation", None
        if req.mcp_server_id is not None and not self.verify_mcp_pin(
            req.mcp_server_id, req.tool_name, req.mcp_descriptor_sha256
        ):
            return PolicyDecisionKind.DENY, "mcp_tool_rug_pull_hash_mismatch", None
        if req.elicitation_mode == McpElicitationMode.FORM and req.elicitation_requests_secret:
            return PolicyDecisionKind.DENY, "mcp_form_elicitation_secret_forbidden", None

        if not _matches_pattern(req.tool_name, req.allowed_tools):
            return PolicyDecisionKind.DENY, "tool_not_in_agent_allowlist", None

        now = utc_now()
        matched = [
            g
            for g in self._grants.values()
            if g.active
            and (g.expires_at is None or g.expires_at > now)
            and _matches_pattern(req.target_project, g.projects)
            and _matches_pattern(req.target_environment, g.environments)
            and _matches_pattern(req.agent_name, g.agents)
            and _matches_pattern(req.tool_name, g.tools)
            and req.risk_class.rank <= g.max_risk_class.rank
        ]
        first_grant = matched[0].id if matched else None
        has_grant = bool(matched)
        has_auto_deploy = any(g.allow_auto_deploy_low_risk for g in matched)
        has_spawn_grant = any(g.allow_dynamic_spawn for g in matched)
        is_isolated = req.target_environment in {"sandbox", "lab"}

        if req.risk_class == RiskClass.R0:
            return PolicyDecisionKind.ALLOW, "allowed_by_policy", first_grant

        if req.risk_class == RiskClass.R1:
            if effective_autonomy.rank >= AutonomyLevel.L1.rank:
                return PolicyDecisionKind.ALLOW, "allowed_by_policy", first_grant
            return PolicyDecisionKind.DENY, "denied_by_default", None

        if req.risk_class == RiskClass.R2:
            if is_isolated and effective_autonomy.rank >= AutonomyLevel.L2.rank:
                return PolicyDecisionKind.ALLOW, "allowed_by_policy", first_grant
            if has_grant and effective_autonomy.rank >= AutonomyLevel.L3.rank:
                return PolicyDecisionKind.ALLOW, "allowed_by_policy", first_grant
            return PolicyDecisionKind.DENY, "denied_by_default", None

        if req.risk_class == RiskClass.R3:
            if req.tool_name == "agent.spawn":
                if effective_autonomy.rank >= AutonomyLevel.L2.rank and has_spawn_grant:
                    return PolicyDecisionKind.ALLOW, "allowed_by_policy", first_grant
                return PolicyDecisionKind.DENY, "denied_by_default", None

            if req.tool_name == "evolution.auto_deploy":
                if (
                    effective_autonomy.rank >= AutonomyLevel.L3.rank
                    and req.risk_tier == "low"
                    and req.eval_passed
                    and req.guardian_passed
                    and has_auto_deploy
                ):
                    return PolicyDecisionKind.ALLOW, "allowed_by_policy", first_grant
                if effective_autonomy.rank >= AutonomyLevel.L3.rank:
                    return PolicyDecisionKind.REQUIRE_APPROVAL, "human_approval_required", first_grant
                return PolicyDecisionKind.DENY, "denied_by_default", None

            r3_auth = req.target_preauthorized or has_grant
            if not req.tainted and effective_autonomy.rank >= AutonomyLevel.L3.rank and r3_auth:
                return PolicyDecisionKind.ALLOW, "allowed_by_policy", first_grant
            if effective_autonomy.rank >= AutonomyLevel.L2.rank:
                reason = "tainted_run_requires_approval" if req.tainted else "human_approval_required"
                return PolicyDecisionKind.REQUIRE_APPROVAL, reason, first_grant
            return PolicyDecisionKind.DENY, "denied_by_default", None

        if req.risk_class == RiskClass.R4:
            if req.channel == "voice_only":
                return PolicyDecisionKind.DENY, "voice_only_r4_forbidden", None
            if effective_autonomy.rank >= AutonomyLevel.L3.rank:
                return PolicyDecisionKind.REQUIRE_APPROVAL, "human_approval_required", None
            return PolicyDecisionKind.DENY, "denied_by_default", None

        return PolicyDecisionKind.DENY, "denied_by_default", None

    def _compute_hash(
        self,
        prev_hash: str,
        seq_id: int,
        occurred_at_iso: str,
        actor: str,
        run_id: str,
        tool_name: str,
        risk_class: RiskClass,
        tainted: bool,
        decision: PolicyDecisionKind,
        reason: str,
        payload_sha256: str,
    ) -> str:
        raw = (
            f"{prev_hash}|{seq_id}|{occurred_at_iso}|{actor}|{run_id}|"
            f"{tool_name}|{risk_class.value}|{tainted}|{decision.value}|{reason}|{payload_sha256}"
        )
        return hashlib.sha256(raw.encode("utf-8")).hexdigest()

    def _append_audit(
        self, req: ToolCallRequest, decision: PolicyDecisionKind, reason: str
    ) -> AuditEntry:
        seq_id = len(self._audit) + 1
        prev_hash = self._audit[-1].event_hash if self._audit else "0" * 64
        occurred_at = utc_now()
        actor = f"agent:{req.agent_name}"
        payload_sha = req.payload_sha256 or hashlib.sha256(req.tool_name.encode()).hexdigest()
        event_hash = self._compute_hash(
            prev_hash,
            seq_id,
            occurred_at.isoformat(),
            actor,
            req.run_id,
            req.tool_name,
            req.risk_class,
            req.tainted,
            decision,
            reason,
            payload_sha,
        )
        entry = AuditEntry(
            seq_id=seq_id,
            occurred_at=occurred_at,
            actor=actor,
            run_id=req.run_id,
            tool_name=req.tool_name,
            risk_class=req.risk_class,
            tainted=req.tainted,
            decision=decision,
            reason=reason,
            payload_sha256=payload_sha,
            prev_hash=prev_hash,
            event_hash=event_hash,
        )
        self._audit.append(entry)
        return entry

    def list_audit_events(self, limit: int = 100) -> list[AuditEntry]:
        with self._lock:
            return list(reversed(self._audit[-limit:]))

    def verify_audit_chain(self) -> AuditVerification:
        with self._lock:
            expected_prev = "0" * 64
            checked = 0
            for entry in self._audit:
                checked += 1
                if entry.seq_id != checked or entry.prev_hash != expected_prev:
                    return AuditVerification(valid=False, checked_rows=checked, broken_at_seq=entry.seq_id)
                expected_hash = self._compute_hash(
                    entry.prev_hash,
                    entry.seq_id,
                    entry.occurred_at.isoformat(),
                    entry.actor,
                    entry.run_id,
                    entry.tool_name,
                    entry.risk_class,
                    entry.tainted,
                    entry.decision,
                    entry.reason,
                    entry.payload_sha256,
                )
                if expected_hash != entry.event_hash:
                    return AuditVerification(valid=False, checked_rows=checked, broken_at_seq=entry.seq_id)
                expected_prev = entry.event_hash
            return AuditVerification(valid=True, checked_rows=checked, broken_at_seq=None)
