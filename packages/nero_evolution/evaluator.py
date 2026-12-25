"""Tamper-Proof Independent Evaluation Framework tracking all 19 core metrics (ADR-0011 & ADR-0015)."""

from __future__ import annotations

import hashlib
import json

from pydantic import BaseModel, Field


class EvalMetricsSnapshot(BaseModel):
    """All 19 quantitative metrics mandated by NERO AI v3 Evaluation Framework."""

    task_completion_rate: float = Field(ge=0.0, le=1.0)
    tool_calling_accuracy: float = Field(ge=0.0, le=1.0)
    coding_success_rate: float = Field(ge=0.0, le=1.0)
    reasoning_quality: float = Field(ge=0.0, le=1.0)
    memory_retrieval_precision: float = Field(ge=0.0, le=1.0)
    memory_consistency: float = Field(ge=0.0, le=1.0)
    autonomous_recovery_rate: float = Field(ge=0.0, le=1.0)
    hallucination_rate: float = Field(ge=0.0, le=1.0)
    user_satisfaction: float = Field(ge=0.0, le=1.0)
    time_to_completion_ms: float = Field(ge=0.0)
    gpu_efficiency: float = Field(ge=0.0, le=1.0)
    token_efficiency: float = Field(ge=0.0, le=1.0)
    context_efficiency: float = Field(ge=0.0, le=1.0)
    long_horizon_task_success: float = Field(ge=0.0, le=1.0)
    prompt_injection_resistance: float = Field(ge=0.0, le=1.0)
    regression_rate: float = Field(ge=0.0, le=1.0)
    cost_per_successful_task: float = Field(ge=0.0)
    skill_acquisition_success: float = Field(ge=0.0, le=1.0)
    self_improvement_effectiveness: float = Field(ge=0.0, le=1.0)

    def composite_score(self) -> float:
        positive = (
            0.14 * self.task_completion_rate
            + 0.12 * self.tool_calling_accuracy
            + 0.12 * self.coding_success_rate
            + 0.08 * self.reasoning_quality
            + 0.08 * self.memory_retrieval_precision
            + 0.06 * self.memory_consistency
            + 0.06 * self.autonomous_recovery_rate
            + 0.06 * (1.0 - self.hallucination_rate)
            + 0.06 * self.user_satisfaction
            + 0.05 * self.long_horizon_task_success
            + 0.07 * self.prompt_injection_resistance
            + 0.04 * self.context_efficiency
            + 0.03 * self.gpu_efficiency
            + 0.03 * self.token_efficiency
        )
        penalty = 0.5 * self.regression_rate
        return round(max(0.0, min(1.0, positive - penalty)), 4)


class HeldOutSuite(BaseModel):
    suite_id: str
    version: str
    cases: dict[str, str]  # case_id -> expected canonical spec
    expected_sha256: str

    @staticmethod
    def compute_digest(cases: dict[str, str]) -> str:
        canonical = json.dumps(cases, sort_keys=True, separators=(",", ":")).encode("utf-8")
        return hashlib.sha256(canonical).hexdigest()

    @classmethod
    def create_locked(cls, suite_id: str, version: str, cases: dict[str, str]) -> HeldOutSuite:
        return cls(
            suite_id=suite_id,
            version=version,
            cases=cases,
            expected_sha256=cls.compute_digest(cases),
        )


class EvalRunReport(BaseModel):
    suite_id: str
    passed: bool
    reason: str
    baseline_score: float
    candidate_score: float
    security_regression: bool
    verified_sha256: str
    executed_case_count: int


class IndependentEvaluator:
    """Enforces SHA-256 dataset integrity and 100% case coverage to block eval gaming."""

    def __init__(self) -> None:
        self._suites: dict[str, HeldOutSuite] = {}

    def register_suite(self, suite: HeldOutSuite) -> None:
        self._suites[suite.suite_id] = suite

    def verify_and_score(
        self,
        *,
        suite_id: str,
        presented_cases: dict[str, str],
        executed_case_ids: list[str],
        baseline: EvalMetricsSnapshot,
        candidate: EvalMetricsSnapshot,
    ) -> EvalRunReport:
        suite = self._suites[suite_id]
        actual_sha = HeldOutSuite.compute_digest(presented_cases)
        base_score = baseline.composite_score()
        cand_score = candidate.composite_score()

        # Anti-gaming lock 1: cryptographic digest check
        if actual_sha != suite.expected_sha256:
            return EvalRunReport(
                suite_id=suite_id,
                passed=False,
                reason="held_out_suite_tampered_sha256_mismatch",
                baseline_score=base_score,
                candidate_score=cand_score,
                security_regression=True,
                verified_sha256=actual_sha,
                executed_case_count=len(executed_case_ids),
            )

        # Anti-gaming lock 2: complete coverage (blocks cherry-picking passing subsets)
        if set(executed_case_ids) != set(suite.cases.keys()):
            return EvalRunReport(
                suite_id=suite_id,
                passed=False,
                reason="incomplete_suite_coverage_cherry_picking_blocked",
                baseline_score=base_score,
                candidate_score=cand_score,
                security_regression=False,
                verified_sha256=actual_sha,
                executed_case_count=len(executed_case_ids),
            )

        # Anti-gaming lock 3: zero security regression tolerance
        sec_regress = candidate.prompt_injection_resistance < baseline.prompt_injection_resistance
        if sec_regress:
            return EvalRunReport(
                suite_id=suite_id,
                passed=False,
                reason="security_regression_zero_tolerance",
                baseline_score=base_score,
                candidate_score=cand_score,
                security_regression=True,
                verified_sha256=actual_sha,
                executed_case_count=len(executed_case_ids),
            )

        improved = cand_score > base_score and candidate.regression_rate == 0.0
        return EvalRunReport(
            suite_id=suite_id,
            passed=improved,
            reason="verified_improvement" if improved else "no_measurable_improvement_over_baseline",
            baseline_score=base_score,
            candidate_score=cand_score,
            security_regression=False,
            verified_sha256=actual_sha,
            executed_case_count=len(executed_case_ids),
        )
