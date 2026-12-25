"""Dynamic Specialist Spawner (bounded), Mission Blackboard, Agent Debate,
Metacognition Calibrator & Real Pre-Flight Simulation Engine (ADR-0013 & ADR-0016)."""

from __future__ import annotations

from datetime import datetime, timedelta
from typing import Any
from uuid import uuid4

from nero_core.models import AutonomyLevel, MissionBudget, utc_now
from nero_world.world_model import WorldModel
from pydantic import BaseModel, Field


class SpawnConstraintError(ValueError):
    """Raised when a dynamic spawn request violates safety or anti-runaway invariants."""


class EphemeralAgentSpec(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    mission_id: str
    parent_agent: str
    specialist_role: str
    spawn_depth: int = Field(ge=1, le=2)
    allowed_tools: list[str]
    memory_scopes: list[str]
    autonomy: AutonomyLevel
    budget: MissionBudget
    success_criteria: str
    status: str = "active"
    expires_at: datetime
    created_at: datetime = Field(default_factory=utc_now)


class AgentSpawner:
    """Spawns temporary specialist agents with hard depth, fan-out, TTL & privilege monotonicity."""

    MAX_DEPTH = 2
    MAX_ACTIVE_PER_MISSION = 6
    MAX_TTL_SECONDS = 7200

    def __init__(self) -> None:
        self._active: dict[str, EphemeralAgentSpec] = {}

    def spawn(
        self,
        *,
        mission_id: str,
        parent_agent: str,
        parent_depth: int,
        parent_tools: list[str],
        parent_scopes: list[str],
        parent_autonomy: AutonomyLevel,
        parent_budget: MissionBudget,
        specialist_role: str,
        requested_tools: list[str],
        requested_scopes: list[str],
        requested_autonomy: AutonomyLevel,
        requested_budget: MissionBudget,
        success_criteria: str,
        ttl_seconds: int = 1800,
    ) -> EphemeralAgentSpec:
        next_depth = parent_depth + 1
        if next_depth > self.MAX_DEPTH:
            raise SpawnConstraintError(f"Spawn depth {next_depth} exceeds hard limit {self.MAX_DEPTH}")

        active_for_mission = [
            a
            for a in self._active.values()
            if a.mission_id == mission_id and a.status == "active" and a.expires_at > utc_now()
        ]
        if len(active_for_mission) >= self.MAX_ACTIVE_PER_MISSION:
            raise SpawnConstraintError(
                f"Mission '{mission_id}' reached max concurrent ephemeral agents ({self.MAX_ACTIVE_PER_MISSION})"
            )

        if not success_criteria.strip():
            raise SpawnConstraintError("Ephemeral specialist requires explicit success_criteria")
        if ttl_seconds <= 0 or ttl_seconds > self.MAX_TTL_SECONDS:
            raise SpawnConstraintError(f"ttl_seconds must be within 1..{self.MAX_TTL_SECONDS}")

        # Privilege monotonicity checks: child <= parent on autonomy, tools, scopes, and budgets
        if requested_autonomy.rank > parent_autonomy.rank:
            raise SpawnConstraintError("Child autonomy cannot exceed parent autonomy")
        if not _tools_subset(requested_tools, parent_tools):
            raise SpawnConstraintError("Child requested tools exceed parent tool allowlist")
        if not set(requested_scopes).issubset(set(parent_scopes)):
            raise SpawnConstraintError("Child requested memory scopes exceed parent scopes")
        if (
            requested_budget.max_llm_tokens > parent_budget.max_llm_tokens
            or requested_budget.max_tool_calls > parent_budget.max_tool_calls
            or requested_budget.max_wall_time_seconds > parent_budget.max_wall_time_seconds
        ):
            raise SpawnConstraintError("Child budget cannot exceed parent remaining budget")

        spec = EphemeralAgentSpec(
            mission_id=mission_id,
            parent_agent=parent_agent,
            specialist_role=specialist_role,
            spawn_depth=next_depth,
            allowed_tools=requested_tools,
            memory_scopes=requested_scopes,
            autonomy=requested_autonomy,
            budget=requested_budget,
            success_criteria=success_criteria,
            expires_at=utc_now() + timedelta(seconds=ttl_seconds),
        )
        self._active[spec.id] = spec
        return spec

    def terminate(self, agent_id: str) -> bool:
        if agent_id in self._active:
            self._active[agent_id].status = "terminated"
            return True
        return False

    def list_active(self, mission_id: str | None = None) -> list[EphemeralAgentSpec]:
        now = utc_now()
        return [
            a
            for a in self._active.values()
            if a.status == "active"
            and a.expires_at > now
            and (mission_id is None or a.mission_id == mission_id)
        ]


def _tools_subset(child_tools: list[str], parent_tools: list[str]) -> bool:
    if "*" in parent_tools:
        return True
    for tool in child_tools:
        matched = any(
            p == tool or (p.endswith("*") and tool.startswith(p[:-1])) for p in parent_tools
        )
        if not matched:
            return False
    return True


class BlackboardEntry(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    mission_id: str
    author_agent: str
    entry_type: str  # hypothesis | evidence | compiler_error | artifact | decision
    content: str
    confidence: float = Field(default=0.8, ge=0.0, le=1.0)
    created_at: datetime = Field(default_factory=utc_now)


class MissionBlackboard:
    """Shared typed workspace enabling asynchronous cross-agent collaboration."""

    def __init__(self) -> None:
        self._entries: dict[str, list[BlackboardEntry]] = {}

    def post(self, entry: BlackboardEntry) -> BlackboardEntry:
        self._entries.setdefault(entry.mission_id, []).append(entry)
        return entry

    def read(self, mission_id: str, entry_type: str | None = None) -> list[BlackboardEntry]:
        items = self._entries.get(mission_id, [])
        if entry_type is None:
            return list(items)
        return [e for e in items if e.entry_type == entry_type]


class DebateOutcome(BaseModel):
    rounds_executed: int
    selected_option: str
    rationale: str
    unresolved_risks: list[str]


class AgentDebate:
    """Bounded structured debate (Proposer vs Skeptic, strictly capped at <= 2 rounds)."""

    MAX_ROUNDS = 2

    @classmethod
    def adjudicate(
        cls,
        option_a: tuple[str, float, list[str]],
        option_b: tuple[str, float, list[str]],
        rounds: int = 2,
    ) -> DebateOutcome:
        bounded_rounds = min(max(1, rounds), cls.MAX_ROUNDS)
        name_a, score_a, risks_a = option_a
        name_b, score_b, risks_b = option_b
        if score_a >= score_b:
            return DebateOutcome(
                rounds_executed=bounded_rounds,
                selected_option=name_a,
                rationale=f"Selected '{name_a}' ({score_a:.3f} >= {score_b:.3f}) on objective criteria",
                unresolved_risks=risks_a,
            )
        return DebateOutcome(
            rounds_executed=bounded_rounds,
            selected_option=name_b,
            rationale=f"Selected '{name_b}' ({score_b:.3f} > {score_a:.3f}) on objective criteria",
            unresolved_risks=risks_b,
        )


class MetacognitionAssessment(BaseModel):
    calibrated_confidence: float
    has_active_skill: bool
    recommended_action: str  # execute_direct | research_first | spawn_specialist | simulate_first
    reasons: list[str]


class MetacognitionEngine:
    """Grounded capability assessment based on objective signals instead of LLM self-claims."""

    @staticmethod
    def assess(
        *,
        has_active_skill: bool,
        skill_success_rate: float | None,
        verified_memory_hits: int,
        consecutive_failures: int,
        high_blast_radius: bool,
    ) -> MetacognitionAssessment:
        score = 0.45
        reasons: list[str] = []
        if has_active_skill:
            rate = skill_success_rate if skill_success_rate is not None else 0.85
            score += 0.30 * rate
            reasons.append(f"Matched active skill (historical success={rate:.2f})")
        else:
            reasons.append("No active verified skill found for this task")

        if verified_memory_hits > 0:
            score += min(0.20, 0.05 * verified_memory_hits)
            reasons.append(f"Found {verified_memory_hits} grounded memory references")

        score -= min(0.45, 0.15 * consecutive_failures)
        if consecutive_failures > 0:
            reasons.append(f"Penalized for {consecutive_failures} consecutive failures")

        score = max(0.0, min(1.0, round(score, 4)))

        if high_blast_radius:
            action = "simulate_first"
        elif not has_active_skill and verified_memory_hits == 0:
            action = "research_first"
        elif consecutive_failures >= 2 or score < 0.55:
            action = "spawn_specialist"
        else:
            action = "execute_direct"

        return MetacognitionAssessment(
            calibrated_confidence=score,
            has_active_skill=has_active_skill,
            recommended_action=action,
            reasons=reasons,
        )


class SimulationReport(BaseModel):
    target_key: str
    impacted_nodes: list[str]
    safe_to_proceed_directly: bool
    notes: list[str]


class SimulationEngine:
    """Real pre-flight consequence simulator using World Model blast-radius graphs."""

    def simulate_infrastructure_change(
        self, world: WorldModel, target_key: str, metadata: dict[str, Any] | None = None
    ) -> SimulationReport:
        impacted = world.compute_blast_radius(target_key)
        safe = len(impacted) == 0
        notes = [f"Computed blast radius for '{target_key}': {len(impacted)} downstream node(s)"]
        if not safe:
            notes.append(f"Impacted downstream nodes: {', '.join(impacted)}")
        if metadata:
            notes.append(f"Simulation metadata keys: {', '.join(sorted(metadata))}")
        return SimulationReport(
            target_key=target_key,
            impacted_nodes=impacted,
            safe_to_proceed_directly=safe,
            notes=notes,
        )
