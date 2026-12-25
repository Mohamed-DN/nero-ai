"""Event-Driven + Idle + Scheduled Dreaming Engine with Budgets & Stop Criteria."""

from __future__ import annotations

from datetime import datetime
from enum import StrEnum
from uuid import uuid4

from nero_core.models import utc_now
from pydantic import BaseModel, Field


class DreamingTrigger(StrEnum):
    SCHEDULED_NIGHTLY = "scheduled_nightly"
    IDLE_GPU = "idle_gpu"
    REPEATED_FAILURE = "repeated_failure"
    HIGH_VALUE_EPISODE = "high_value_episode"
    CAPABILITY_GAP = "capability_gap"
    WORLD_ANOMALY = "world_anomaly"
    MANUAL = "manual"


class DreamingBudget(BaseModel):
    max_minutes: int = Field(default=45, ge=1, le=360)
    max_tokens: int = Field(default=500_000, ge=1000)
    max_experiments: int = Field(default=5, ge=1, le=50)
    min_gain_threshold: float = Field(default=0.005, ge=0.0, le=0.5)


class DreamingSession(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    trigger: DreamingTrigger
    status: str = "completed"  # running | completed | stopped_budget | stopped_diminishing_returns
    budget: DreamingBudget
    stop_reason: str = "completed_all_steps"
    memories_consolidated: int = 0
    lessons_extracted: int = 0
    skills_proposed: int = 0
    experiments_run: int = 0
    briefing_summary: str = ""
    started_at: datetime = Field(default_factory=utc_now)
    finished_at: datetime = Field(default_factory=utc_now)


class DreamingEngine:
    """Asynchronous consolidation & learning engine supporting both event-driven and idle runs."""

    def __init__(self) -> None:
        self._sessions: list[DreamingSession] = []

    def should_trigger_on_idle(self, gpu_idle_minutes: int, interactive_active: bool) -> bool:
        return (not interactive_active) and gpu_idle_minutes >= 20

    def run_session(
        self,
        *,
        trigger: DreamingTrigger,
        experiment_gains: list[float],
        memories_processed: int = 0,
        lessons_found: int = 0,
        skills_drafted: int = 0,
        budget: DreamingBudget | None = None,
    ) -> DreamingSession:
        eff_budget = budget or DreamingBudget()
        consecutive_low = 0
        executed = 0
        status = "completed"
        stop_reason = "completed_all_steps"

        for gain in experiment_gains:
            if executed >= eff_budget.max_experiments:
                status = "stopped_budget"
                stop_reason = "max_experiments_budget_reached"
                break
            executed += 1
            if gain < eff_budget.min_gain_threshold:
                consecutive_low += 1
                if consecutive_low >= 2:
                    status = "stopped_diminishing_returns"
                    stop_reason = "two_consecutive_experiments_below_gain_threshold"
                    break
            else:
                consecutive_low = 0

        session = DreamingSession(
            trigger=trigger,
            status=status,
            budget=eff_budget,
            stop_reason=stop_reason,
            memories_consolidated=memories_processed,
            lessons_extracted=lessons_found,
            skills_proposed=skills_drafted,
            experiments_run=executed,
            briefing_summary=(
                f"Dreaming ({trigger.value}): {memories_processed} memories consolidated, "
                f"{lessons_found} lessons, {skills_drafted} skills proposed, {executed} experiments ({stop_reason})."
            ),
        )
        self._sessions.append(session)
        return session

    def list_sessions(self) -> list[DreamingSession]:
        return list(self._sessions)
