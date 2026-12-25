"""NERO Skill Factory & Rust Skill Factory Registry with Live Success Telemetry."""

from __future__ import annotations

from enum import StrEnum

from nero_core.models import RiskClass
from pydantic import BaseModel, Field


class SkillStatus(StrEnum):
    DRAFT = "draft"
    CANDIDATE = "candidate"
    REVIEWED = "reviewed"
    ACTIVE = "active"
    DEPRECATED = "deprecated"
    REVOKED = "revoked"


class SkillRecord(BaseModel):
    name: str
    version: str
    agent_owner: str
    skill_kind: str = "code"  # code | prompt | workflow | procedure | mcp_tool | sql | runbook
    risk_class: RiskClass = RiskClass.R1
    status: SkillStatus = SkillStatus.DRAFT
    dependencies: list[str] = Field(default_factory=list)
    signed_by: str | None = None
    usage_count: int = 0
    success_count: int = 0
    min_success_rate: float = 0.85

    @property
    def success_rate(self) -> float | None:
        if self.usage_count == 0:
            return None
        return round(self.success_count / self.usage_count, 4)


class SkillFactory:
    """Manages versioned skills (including Rust engineering skills) and health-based auto-deprecation."""

    def __init__(self, seed_rust_skills: bool = True) -> None:
        self._skills: dict[str, SkillRecord] = {}
        if seed_rust_skills:
            self._seed_defaults()

    def _seed_defaults(self) -> None:
        defaults = [
            SkillRecord(
                name="postgres-health-check",
                version="1.1.0",
                agent_owner="nero-ops",
                skill_kind="sql",
                risk_class=RiskClass.R1,
                status=SkillStatus.ACTIVE,
                signed_by="admin",
                usage_count=12,
                success_count=12,
            ),
            SkillRecord(
                name="rust-debugger",
                version="1.0.0",
                agent_owner="nero-rust-engineer",
                skill_kind="procedure",
                risk_class=RiskClass.R2,
                status=SkillStatus.ACTIVE,
                signed_by="admin",
                usage_count=8,
                success_count=8,
            ),
            SkillRecord(
                name="rust-async-specialist",
                version="1.0.0",
                agent_owner="nero-rust-engineer",
                skill_kind="code",
                risk_class=RiskClass.R2,
                status=SkillStatus.ACTIVE,
                signed_by="admin",
                usage_count=5,
                success_count=5,
            ),
        ]
        for s in defaults:
            self._skills[f"{s.name}@{s.version}"] = s

    def register(self, skill: SkillRecord) -> SkillRecord:
        self._skills[f"{skill.name}@{skill.version}"] = skill
        return skill

    def promote(
        self,
        name: str,
        version: str,
        *,
        eval_passed: bool,
        guardian_passed: bool,
        signed_by: str | None = None,
    ) -> SkillRecord:
        skill = self._skills[f"{name}@{version}"]
        if not (eval_passed and guardian_passed):
            raise ValueError("Cannot promote skill without passing evals and Guardian review")
        if skill.risk_class in {RiskClass.R3, RiskClass.R4} and not signed_by:
            raise ValueError("Privileged R3/R4 skills require explicit admin signature")
        skill.signed_by = signed_by
        skill.status = SkillStatus.ACTIVE
        return skill

    def record_execution(self, name: str, version: str, succeeded: bool) -> SkillRecord:
        skill = self._skills[f"{name}@{version}"]
        skill.usage_count += 1
        if succeeded:
            skill.success_count += 1
        # Automatic health protection: deprecate degraded skills after >= 5 observations
        if (
            skill.status == SkillStatus.ACTIVE
            and skill.usage_count >= 5
            and skill.success_rate is not None
            and skill.success_rate < skill.min_success_rate
        ):
            skill.status = SkillStatus.DEPRECATED
        return skill

    def list_skills(self, status: SkillStatus | None = None) -> list[SkillRecord]:
        if status is None:
            return list(self._skills.values())
        return [s for s in self._skills.values() if s.status == status]
