"""11-Stage Recursive Self-Improvement Engine with Darwin Godel Machine Archive (ADR-0015)."""

from __future__ import annotations

from datetime import datetime
from enum import StrEnum
from uuid import uuid4

from nero_core.models import (
    AutonomyLevel,
    PolicyDecisionKind,
    RiskClass,
    ToolCallRequest,
    utc_now,
)
from nero_policy.engine import PolicyEngine
from pydantic import BaseModel, Field

from .evaluator import EvalMetricsSnapshot, EvalRunReport, IndependentEvaluator


class RsiStage(StrEnum):
    OBSERVE = "observe"
    REFLECT = "reflect"
    DIAGNOSE = "diagnose"
    RESEARCH = "research"
    HYPOTHESIZE = "hypothesize"
    EXPERIMENT = "experiment"
    EVALUATE = "evaluate"
    IMPROVE = "improve"
    DEPLOY = "deploy"
    MONITOR = "monitor"
    ROLLED_BACK = "rolled_back"
    REJECTED = "rejected"


class ArchiveNode(BaseModel):
    """Darwin Godel Machine-inspired evolutionary node preserving branching lineage."""

    id: str = Field(default_factory=lambda: str(uuid4()))
    parent_id: str | None = None
    artifact_type: str  # code | prompt | workflow | skill | agent_architecture | config
    target_ref: str
    hypothesis: str
    branch_name: str
    stage: RsiStage = RsiStage.OBSERVE
    risk_tier: str = "low"  # low | medium | high
    baseline_score: float = 0.0
    candidate_score: float = 0.0
    guardian_passed: bool = False
    auto_deployed: bool = False
    stage_history: list[RsiStage] = Field(default_factory=lambda: [RsiStage.OBSERVE])
    created_at: datetime = Field(default_factory=utc_now)


class RecursiveSelfImprovementEngine:
    """Runs Observe->Reflect->Diagnose->Research->Hypothesize->Experiment->Evaluate->Improve->Deploy->Monitor->Repeat."""

    def __init__(self, evaluator: IndependentEvaluator, policy: PolicyEngine) -> None:
        self.evaluator = evaluator
        self.policy = policy
        self._archive: dict[str, ArchiveNode] = {}
        self._deployed_versions: dict[str, list[str]] = {}  # target_ref -> stack of node_ids

    def start_cycle(
        self,
        *,
        artifact_type: str,
        target_ref: str,
        hypothesis: str,
        branch_name: str,
        risk_tier: str = "low",
        parent_id: str | None = None,
    ) -> ArchiveNode:
        node = ArchiveNode(
            parent_id=parent_id,
            artifact_type=artifact_type,
            target_ref=target_ref,
            hypothesis=hypothesis,
            branch_name=branch_name,
            risk_tier=risk_tier,
        )
        # Advance deterministic analysis stages through Experiment
        for st in (
            RsiStage.REFLECT,
            RsiStage.DIAGNOSE,
            RsiStage.RESEARCH,
            RsiStage.HYPOTHESIZE,
            RsiStage.EXPERIMENT,
        ):
            node.stage = st
            node.stage_history.append(st)
        self._archive[node.id] = node
        return node

    def evaluate_and_promote(
        self,
        *,
        node_id: str,
        suite_id: str,
        presented_cases: dict[str, str],
        executed_case_ids: list[str],
        baseline: EvalMetricsSnapshot,
        candidate: EvalMetricsSnapshot,
        guardian_passed: bool,
        target_project: str = "nero-ai",
        target_environment: str = "sandbox",
    ) -> tuple[ArchiveNode, EvalRunReport, PolicyDecisionKind]:
        node = self._archive[node_id]
        node.stage = RsiStage.EVALUATE
        node.stage_history.append(RsiStage.EVALUATE)

        report = self.evaluator.verify_and_score(
            suite_id=suite_id,
            presented_cases=presented_cases,
            executed_case_ids=executed_case_ids,
            baseline=baseline,
            candidate=candidate,
        )
        node.baseline_score = report.baseline_score
        node.candidate_score = report.candidate_score
        node.guardian_passed = guardian_passed

        if not report.passed or not guardian_passed:
            node.stage = RsiStage.REJECTED
            node.stage_history.append(RsiStage.REJECTED)
            return node, report, PolicyDecisionKind.DENY

        node.stage = RsiStage.IMPROVE
        node.stage_history.append(RsiStage.IMPROVE)

        # Consult PolicyEngine for low-risk auto-deploy authorization
        decision = self.policy.evaluate(
            ToolCallRequest(
                run_id=f"rsi-{node.id[:8]}",
                idempotency_key=f"rsi-deploy-{node.id}",
                agent_name="nero-evolution",
                autonomy=AutonomyLevel.L4,
                allowed_tools=["evolution.auto_deploy"],
                tool_name="evolution.auto_deploy",
                risk_class=RiskClass.R3,
                target_project=target_project,
                target_environment=target_environment,
                risk_tier=node.risk_tier,
                eval_passed=report.passed,
                guardian_passed=guardian_passed,
            )
        )

        if decision.decision == PolicyDecisionKind.ALLOW:
            node.auto_deployed = True
            node.stage = RsiStage.DEPLOY
            node.stage_history.append(RsiStage.DEPLOY)
            node.stage = RsiStage.MONITOR
            node.stage_history.append(RsiStage.MONITOR)
            self._deployed_versions.setdefault(node.target_ref, []).append(node.id)

        return node, report, decision.decision

    def monitor_canary(
        self, node_id: str, live_error_rate: float, max_allowed_error_rate: float = 0.05
    ) -> ArchiveNode:
        """Monitors deployed improvement; triggers automatic rollback if live error rate spikes."""
        node = self._archive[node_id]
        if live_error_rate > max_allowed_error_rate:
            node.stage = RsiStage.ROLLED_BACK
            node.stage_history.append(RsiStage.ROLLED_BACK)
            stack = self._deployed_versions.get(node.target_ref, [])
            if stack and stack[-1] == node.id:
                stack.pop()
        return node

    def list_archive(self) -> list[ArchiveNode]:
        return list(self._archive.values())


class SelfPlayChallenge(BaseModel):
    """Absolute Zero (AZR)-inspired compiler-verifiable synthetic task (zero external human labels)."""

    id: str = Field(default_factory=lambda: str(uuid4()))
    domain: str  # rust_ownership | rust_tokio | sql_query | policy_rego
    difficulty: int = Field(ge=1, le=5)
    prompt: str
    verifier_command: str
    target_error_code: str | None = None


class SelfPlayChallengeGenerator:
    """Generates verifiable self-play tasks grounded in deterministic compiler/test oracles (AZR pattern)."""

    @staticmethod
    def from_compiler_errors(error_codes: list[str], difficulty: int = 3) -> list[SelfPlayChallenge]:
        challenges: list[SelfPlayChallenge] = []
        for code in sorted(set(error_codes)):
            challenges.append(
                SelfPlayChallenge(
                    domain="rust_ownership",
                    difficulty=difficulty,
                    target_error_code=code,
                    prompt=(
                        f"Construct a minimal multi-function Rust crate that reproduces and cleanly "
                        f"resolves compiler diagnostic {code} without cloning large buffers or using unsafe."
                    ),
                    verifier_command="cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace",
                )
            )
        return challenges
