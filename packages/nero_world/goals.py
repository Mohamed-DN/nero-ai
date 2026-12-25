"""Hierarchical Persistent Goal Management, Attention Scheduler & Bounded Proactive Initiative."""

from __future__ import annotations

from datetime import datetime
from enum import StrEnum
from uuid import uuid4

from nero_core.models import utc_now
from pydantic import BaseModel, Field

from .world_model import WorldEvent


class GoalHorizon(StrEnum):
    SHORT = "short"
    MEDIUM = "medium"
    LONG = "long"


class GoalStatus(StrEnum):
    PROPOSED = "proposed"
    ACTIVE = "active"
    PAUSED = "paused"
    COMPLETED = "completed"
    ABANDONED = "abandoned"


class InitiativePolicy(StrEnum):
    EXECUTE_AUTONOMOUS = "execute_autonomous"
    PROPOSE_IN_BRIEFING = "propose_in_briefing"
    MANUAL_ONLY = "manual_only"


class Goal(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    parent_goal_id: str | None = None
    horizon: GoalHorizon = GoalHorizon.MEDIUM
    title: str
    description: str
    status: GoalStatus = GoalStatus.PROPOSED
    initiative_policy: InitiativePolicy = InitiativePolicy.PROPOSE_IN_BRIEFING
    priority: int = Field(default=5, ge=1, le=10)
    progress: float = Field(default=0.0, ge=0.0, le=1.0)
    success_criteria: list[str] = Field(default_factory=list)
    trigger_event_types: list[str] = Field(default_factory=list)
    authorized_by: str | None = None
    due_at: datetime | None = None
    created_at: datetime = Field(default_factory=utc_now)


class ProactiveAction(BaseModel):
    goal_id: str
    event_id: str
    mode: str  # execute_mission | propose_briefing
    recommended_agent: str
    summary: str


class AttentionItem(BaseModel):
    ref_id: str
    title: str
    urgency: float = Field(ge=0.0, le=1.0)
    goal_priority: float = Field(ge=0.0, le=1.0)
    user_alignment: float = Field(ge=0.0, le=1.0)
    freshness: float = Field(default=1.0, ge=0.0, le=1.0)

    @property
    def score(self) -> float:
        return round(
            0.35 * self.urgency
            + 0.30 * self.goal_priority
            + 0.25 * self.user_alignment
            + 0.10 * self.freshness,
            4,
        )


class AttentionScheduler:
    """Deterministic Attention module ranking events & goals without spending GPU tokens."""

    @staticmethod
    def rank(items: list[AttentionItem]) -> list[AttentionItem]:
        return sorted(items, key=lambda i: i.score, reverse=True)


class GoalManager:
    """Manages short/medium/long-term goals while enforcing user-aligned bounded proactivity."""

    def __init__(self) -> None:
        self._goals: dict[str, Goal] = {}

    def create_goal(self, goal: Goal) -> Goal:
        # Un-authorized goals MUST remain PROPOSED (never silently self-authorized).
        if goal.authorized_by is None:
            goal.status = GoalStatus.PROPOSED
        self._goals[goal.id] = goal
        return goal

    def authorize_goal(
        self,
        goal_id: str,
        authorized_by: str = "owner",
        initiative_policy: InitiativePolicy | None = None,
    ) -> Goal:
        goal = self._goals[goal_id]
        goal.authorized_by = authorized_by
        goal.status = GoalStatus.ACTIVE
        if initiative_policy is not None:
            goal.initiative_policy = initiative_policy
        return goal

    def list_goals(self, status: GoalStatus | None = None) -> list[Goal]:
        if status is None:
            return list(self._goals.values())
        return [g for g in self._goals.values() if g.status == status]

    def evaluate_proactive_triggers(self, events: list[WorldEvent]) -> list[ProactiveAction]:
        """Matches incoming World Model events ONLY against user-authorized ACTIVE goals."""
        actions: list[ProactiveAction] = []
        active_goals = [
            g
            for g in self._goals.values()
            if g.status == GoalStatus.ACTIVE and g.authorized_by is not None
        ]
        for event in events:
            if event.processed:
                continue
            for goal in active_goals:
                if event.event_type not in goal.trigger_event_types:
                    continue
                if goal.initiative_policy == InitiativePolicy.MANUAL_ONLY:
                    continue
                mode = (
                    "execute_mission"
                    if goal.initiative_policy == InitiativePolicy.EXECUTE_AUTONOMOUS
                    else "propose_briefing"
                )
                agent = _agent_for_event(event.event_type)
                actions.append(
                    ProactiveAction(
                        goal_id=goal.id,
                        event_id=event.id,
                        mode=mode,
                        recommended_agent=agent,
                        summary=f"Goal '{goal.title}' triggered by {event.event_type} on {event.node_key}",
                    )
                )
        return actions


def _agent_for_event(event_type: str) -> str:
    if event_type in {"backup_failed", "high_disk", "pg_bloat", "vm_down"}:
        return "nero-ops"
    if event_type in {"rust_ci_failed", "clippy_regression", "crate_advisory"}:
        return "nero-rust-engineer"
    if event_type in {"new_hf_model", "new_paper", "new_quantization"}:
        return "nero-researcher"
    return "nero-core"
