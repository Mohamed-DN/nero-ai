"""Strongly typed Pydantic v2 contracts mirrored 1:1 with crates/nero-contracts."""

from __future__ import annotations

from datetime import UTC, datetime
from enum import StrEnum
from typing import Any
from uuid import uuid4

from pydantic import BaseModel, Field


def utc_now() -> datetime:
    return datetime.now(UTC)


class RiskClass(StrEnum):
    R0 = "R0"
    R1 = "R1"
    R2 = "R2"
    R3 = "R3"
    R4 = "R4"
    R5 = "R5"

    @property
    def rank(self) -> int:
        return int(self.value[1])


class AutonomyLevel(StrEnum):
    L0 = "L0"
    L1 = "L1"
    L2 = "L2"
    L3 = "L3"
    L4 = "L4"

    @property
    def rank(self) -> int:
        return int(self.value[1])


class AlignmentVariant(StrEnum):
    STOCK = "stock"
    UNCENSORED = "uncensored"
    ABLITERATED = "abliterated"
    UNBOUND = "unbound"
    FINE_TUNED = "fine_tuned"
    DISTILLED = "distilled"
    LORA = "lora"


class InferenceEngine(StrEnum):
    BASALT = "basalt"
    EXLLAMAV3 = "exllamav3"
    LLAMA_CPP = "llama_cpp"
    SGLANG = "sglang"
    VLLM = "vllm"
    CPU_ONNX = "cpu_onnx"


class GpuPriority(StrEnum):
    P0_INTERACTIVE_VOICE = "P0_interactive_voice"
    P1_INTERACTIVE_CHAT = "P1_interactive_chat"
    P2_ACTIVE_MISSION = "P2_active_mission"
    P3_DREAMING = "P3_dreaming"
    P4_ARENA_BENCHMARK = "P4_arena_benchmark"


class PolicyDecisionKind(StrEnum):
    ALLOW = "allow"
    DENY = "deny"
    REQUIRE_APPROVAL = "require_approval"


class McpElicitationMode(StrEnum):
    FORM = "form"
    URL = "url"


class McpToolPin(BaseModel):
    """Cryptographic SHA-256 baseline pin for an approved MCP tool descriptor (ADR-0020)."""

    server_id: str
    tool_name: str
    descriptor_sha256: str
    approved_by: str = "admin"
    pinned_at: datetime = Field(default_factory=utc_now)


class MissionStatus(StrEnum):
    QUEUED = "queued"
    RUNNING = "running"
    PAUSED = "paused"
    AWAITING_APPROVAL = "awaiting_approval"
    COMPLETED = "completed"
    FAILED = "failed"
    CANCELLED = "cancelled"
    BLOCKED_BY_GUARDIAN = "blocked_by_guardian"


class MissionBudget(BaseModel):
    max_wall_time_seconds: int = Field(default=7200, ge=30, le=86400)
    max_llm_tokens: int = Field(default=1_000_000, ge=1000)
    max_tool_calls: int = Field(default=200, ge=1)
    max_consecutive_errors: int = Field(default=5, ge=1)


class PersistentGrant(BaseModel):
    """Granular, persistent, instantly revocable authorization grant (ADR-0014)."""

    id: str
    description: str
    active: bool = True
    projects: list[str] = Field(default_factory=lambda: ["*"])
    environments: list[str] = Field(default_factory=lambda: ["sandbox", "lab"])
    agents: list[str] = Field(default_factory=lambda: ["*"])
    tools: list[str] = Field(default_factory=lambda: ["*"])
    max_risk_class: RiskClass = RiskClass.R3
    allow_auto_deploy_low_risk: bool = False
    allow_dynamic_spawn: bool = True
    expires_at: datetime | None = None


class ToolCallRequest(BaseModel):
    run_id: str
    idempotency_key: str
    channel: str = "web"
    agent_name: str
    autonomy: AutonomyLevel
    allowed_tools: list[str]
    model_variant: AlignmentVariant = AlignmentVariant.UNCENSORED
    tool_name: str
    risk_class: RiskClass
    egress: bool = False
    tainted: bool = False
    read_private_data: bool = False
    budget_exceeded: bool = False
    target_project: str = "nero-ai"
    target_environment: str = "sandbox"
    target_preauthorized: bool = False
    target_classification: str = "personal"
    risk_tier: str | None = None
    eval_passed: bool = False
    guardian_passed: bool = False
    spawn_depth: int | None = None
    child_exceeds_parent_privileges: bool = False
    mcp_server_id: str | None = None
    mcp_descriptor_sha256: str | None = None
    elicitation_mode: McpElicitationMode | None = None
    elicitation_requests_secret: bool = False
    payload_sha256: str = ""


class PolicyEvaluation(BaseModel):
    decision: PolicyDecisionKind
    reason: str
    matched_grant_id: str | None = None
    audit_seq_id: int
    audit_event_hash: str


class AuditEntry(BaseModel):
    seq_id: int
    occurred_at: datetime
    actor: str
    run_id: str
    tool_name: str
    risk_class: RiskClass
    tainted: bool
    decision: PolicyDecisionKind
    reason: str
    payload_sha256: str
    prev_hash: str
    event_hash: str


class A2AAgentCard(BaseModel):
    """Agent2Agent (A2A) discovery and capability card (ADR-0016)."""

    agent_id: str
    version: str
    cognitive_role: str
    capabilities: list[str]
    model_profile: str
    supported_variants: list[AlignmentVariant]
    autonomy_ceiling: AutonomyLevel
    can_spawn_specialists: bool = False
    protocols: dict[str, str] = Field(
        default_factory=lambda: {"east_west": "a2a/1.0", "north_south": "mcp/streamable-http"}
    )


class Mission(BaseModel):
    id: str = Field(default_factory=lambda: str(uuid4()))
    title: str
    objective: str
    goal_id: str | None = None
    assigned_agent: str = "nero-core"
    status: MissionStatus = MissionStatus.QUEUED
    priority: int = Field(default=5, ge=1, le=10)
    budget: MissionBudget = Field(default_factory=MissionBudget)
    progress: float = Field(default=0.0, ge=0.0, le=1.0)
    created_at: datetime = Field(default_factory=utc_now)
    updated_at: datetime = Field(default_factory=utc_now)
    metadata: dict[str, Any] = Field(default_factory=dict)
