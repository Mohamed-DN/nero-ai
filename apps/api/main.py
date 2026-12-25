"""NERO AI v3 FastAPI Control Plane & Mission Control API."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from fastapi import FastAPI, HTTPException
from fastapi.responses import HTMLResponse, StreamingResponse
from nero_agents import AgentManifestLoader, AgentSpawner, ReflexRouter, SpawnConstraintError
from nero_core.artifacts import ClaimCheckStore
from nero_core.models import (
    AutonomyLevel,
    McpToolPin,
    Mission,
    MissionBudget,
    MissionStatus,
    PersistentGrant,
    RiskClass,
    utc_now,
)
from nero_evolution import (
    DreamingEngine,
    DreamingTrigger,
    IndependentEvaluator,
    ModelArena,
    RecursiveSelfImprovementEngine,
    SkillFactory,
)
from nero_memory import MemoryItem, MemoryKind, MemoryTrust, PermanentMemoryEngine
from nero_policy import PolicyEngine
from nero_world import (
    Goal,
    GoalHorizon,
    GoalManager,
    InitiativePolicy,
    WorldModel,
    WorldNode,
    WorldNodeType,
)
from pydantic import BaseModel, Field

STATIC_INDEX = Path(__file__).parent / "static" / "index.html"


class CreateMissionRequest(BaseModel):
    title: str
    objective: str
    assigned_agent: str | None = None
    goal_id: str | None = None
    priority: int = Field(default=5, ge=1, le=10)


class ReprioritizeRequest(BaseModel):
    priority: int = Field(ge=1, le=10)


class AutonomyUpdateRequest(BaseModel):
    ceiling: AutonomyLevel


class KillSwitchRequest(BaseModel):
    enabled: bool
    reason: str = "operator_action"


class MemorySearchRequest(BaseModel):
    query: str
    allowed_scopes: list[str] = Field(default_factory=lambda: ["global", "shared:agents"])
    allow_private: bool = False
    limit: int = Field(default=10, ge=1, le=50)


class ReflexRequest(BaseModel):
    text: str
    channel: str = "web"


class SpawnRequest(BaseModel):
    mission_id: str
    parent_agent: str = "nero-core"
    parent_depth: int = 0
    specialist_role: str
    requested_tools: list[str]
    requested_scopes: list[str] = Field(default_factory=lambda: ["global"])
    requested_autonomy: AutonomyLevel = AutonomyLevel.L2
    success_criteria: str
    ttl_seconds: int = Field(default=1800, ge=60, le=7200)


class AuthorizeGoalRequest(BaseModel):
    initiative_policy: InitiativePolicy = InitiativePolicy.EXECUTE_AUTONOMOUS


class ClaimCheckRequest(BaseModel):
    payload_text: str
    content_type: str = "text/plain; charset=utf-8"


class TriggerDreamingRequest(BaseModel):
    trigger: DreamingTrigger = DreamingTrigger.MANUAL
    experiment_gains: list[float] = Field(default_factory=lambda: [0.02, 0.015])


class NeroRuntimeState:
    """Cohesive in-process runtime state backing the v3.0 vertical slice & Mission Control UI."""

    def __init__(self, repo_root: Path) -> None:
        self.repo_root = repo_root
        self.policy = PolicyEngine(global_autonomy_ceiling=AutonomyLevel.L4)
        self.artifacts = ClaimCheckStore()
        self.memory = PermanentMemoryEngine(seed_rust_kb=True)
        self.world = WorldModel()
        self.goals = GoalManager()
        self.reflex = ReflexRouter()
        self.spawner = AgentSpawner()
        self.evaluator = IndependentEvaluator()
        self.rsi = RecursiveSelfImprovementEngine(self.evaluator, self.policy)
        self.dreaming = DreamingEngine()
        self.skills = SkillFactory(seed_rust_skills=True)
        self.arena = ModelArena(vram_budget_mb=14_800)
        self.missions: dict[str, Mission] = {}
        self.manifest_loader = AgentManifestLoader(repo_root)
        self.manifests = self.manifest_loader.load_all()
        self.a2a_cards = self.manifest_loader.build_a2a_cards()
        self.gpu_status: dict[str, Any] = {
            "device": "NVIDIA RTX 5070 Ti 16GB (Blackwell sm_120)",
            "vram_total_mb": 16384,
            "vram_budget_mb": 14800,
            "vram_used_mb": 13200,
            "state": "serving",
            "resident_model": "qwen4-35b-a3b-uncensored-stq-16gb",
            "active_engine": "basalt",
            "fallback_engine": "llama_cpp",
            "reflex_cpu_model": "qwen3.5-4b-q4_k_m (CPU 24/7)",
        }
        self._seed_bootstrap_state()

    def _seed_bootstrap_state(self) -> None:
        self.policy.upsert_grant(
            PersistentGrant(
                id="grant-sandbox-autonomous",
                description="Full autonomous software & Rust engineering inside personal sandbox/lab",
                active=True,
                projects=["nero-ai", "pg-lab", "personal-*"],
                environments=["sandbox", "lab", "dev"],
                agents=["*"],
                tools=["*"],
                max_risk_class=RiskClass.R3,
                allow_auto_deploy_low_risk=True,
                allow_dynamic_spawn=True,
            )
        )

        # Seed Digital Twin topology
        self.world.upsert_node(
            WorldNode(external_key="host:proxmox", node_type=WorldNodeType.SERVER, name="Proxmox VE")
        )
        self.world.upsert_node(
            WorldNode(external_key="vm:vm-data", node_type=WorldNodeType.VM, name="vm-data (PG18)")
        )
        self.world.upsert_node(
            WorldNode(external_key="vm:vm-control", node_type=WorldNodeType.VM, name="vm-control")
        )
        self.world.upsert_node(
            WorldNode(external_key="db:nero-pg18", node_type=WorldNodeType.DATABASE, name="PostgreSQL 18")
        )
        self.world.upsert_node(
            WorldNode(
                external_key="hw:rtx-5070-ti",
                node_type=WorldNodeType.HARDWARE,
                name="RTX 5070 Ti 16 GB",
            )
        )
        self.world.link("vm:vm-data", "runs_on", "host:proxmox")
        self.world.link("db:nero-pg18", "runs_on", "vm:vm-data")
        self.world.link("vm:vm-control", "depends_on", "db:nero-pg18")

        # Seed persistent goal
        goal = self.goals.create_goal(
            Goal(
                horizon=GoalHorizon.LONG,
                title="Evolve NERO AI v3 Hybrid Rust + Python OS",
                description="Continuously improve Rust runtime latency, Model/Rust Arena scores, and autonomous reliability.",
                priority=9,
                success_criteria=[
                    "Phase 0 Rust Arena benchmark completed on RTX 5070 Ti",
                    "All Rust & Python CI checks green",
                ],
                trigger_event_types=["rust_ci_failed", "new_hf_model", "backup_failed"],
            )
        )
        self.goals.authorize_goal(goal.id, authorized_by="owner", initiative_policy=InitiativePolicy.EXECUTE_AUTONOMOUS)

        # Seed autobiographical milestone
        self.memory.ingest(
            MemoryItem(
                kind=MemoryKind.AUTOBIOGRAPHICAL,
                subject="nero:v3-hybrid-launch",
                content="NERO AI v3 initialized with Hybrid Rust+Python architecture, 10D memory, full uncensored model support, and NERO Rust Arena.",
                source_type="manual",
                source_ref="bootstrap:v3",
                trust=MemoryTrust.USER,
                confidence=1.0,
                importance_score=1.0,
                scope="global",
                tags=["milestone", "v3", "rust"],
            )
        )


def create_app(repo_root: Path | None = None) -> FastAPI:
    root = repo_root or Path(__file__).resolve().parents[2]
    state = NeroRuntimeState(root)

    app = FastAPI(
        title="NERO AI v3.1 — Autonomous Intelligence OS Control Plane",
        version="0.3.1",
        description="Hybrid Rust + Python Personal Autonomous Agent OS & Mission Control API",
    )
    app.state.nero = state

    @app.get("/", response_class=HTMLResponse)
    def mission_control_ui() -> HTMLResponse:
        if STATIC_INDEX.exists():
            return HTMLResponse(STATIC_INDEX.read_text(encoding="utf-8"))
        return HTMLResponse("<h1>NERO AI v3 Mission Control</h1>")

    @app.get("/api/v1/health")
    def health() -> dict[str, Any]:
        return {
            "status": "ok",
            "version": "0.3.0",
            "kill_switch": state.policy.kill_switch,
            "autonomy_ceiling": state.policy.global_autonomy_ceiling.value,
            "loaded_agents": len(state.manifests),
        }

    @app.get("/api/v1/overview")
    def overview() -> dict[str, Any]:
        audit_check = state.policy.verify_audit_chain()
        return {
            "version": "0.3.0",
            "governance": {
                "kill_switch": state.policy.kill_switch,
                "autonomy_ceiling": state.policy.global_autonomy_ceiling.value,
                "active_grants": len(state.policy.list_grants()),
                "audit_valid": audit_check.valid,
                "audit_events": audit_check.checked_rows,
            },
            "gpu": state.gpu_status,
            "counts": {
                "agents": len(state.a2a_cards),
                "ephemeral_agents": len(state.spawner.list_active()),
                "missions": len(state.missions),
                "goals": len(state.goals.list_goals()),
                "world_nodes": len(state.world.list_nodes()),
                "memories": len(state.memory.list_items()),
                "skills": len(state.skills.list_skills()),
                "evolution_nodes": len(state.rsi.list_archive()),
                "dreaming_sessions": len(state.dreaming.list_sessions()),
            },
            "missions": [m.model_dump(mode="json") for m in state.missions.values()],
            "goals": [g.model_dump(mode="json") for g in state.goals.list_goals()],
            "grants": [g.model_dump(mode="json") for g in state.policy.list_grants()],
            "agents": [c.model_dump(mode="json") for c in state.a2a_cards],
            "skills": [s.model_dump(mode="json") for s in state.skills.list_skills()],
        }

    # --- Missions ---
    @app.get("/api/v1/missions")
    def list_missions() -> list[dict[str, Any]]:
        return [m.model_dump(mode="json") for m in state.missions.values()]

    @app.post("/api/v1/missions", status_code=201)
    def create_mission(req: CreateMissionRequest) -> dict[str, Any]:
        routed = state.reflex.classify(req.objective)
        mission = Mission(
            title=req.title,
            objective=req.objective,
            goal_id=req.goal_id,
            assigned_agent=req.assigned_agent or routed.target_agent,
            status=MissionStatus.RUNNING,
            priority=req.priority,
            metadata={"reflex_queue": routed.target_queue, "category": routed.category},
        )
        state.missions[mission.id] = mission
        return mission.model_dump(mode="json")

    @app.post("/api/v1/missions/{mission_id}/{action}")
    def control_mission(mission_id: str, action: str) -> dict[str, Any]:
        mission = state.missions.get(mission_id)
        if not mission:
            raise HTTPException(status_code=404, detail="Mission not found")
        mapping = {
            "pause": MissionStatus.PAUSED,
            "resume": MissionStatus.RUNNING,
            "cancel": MissionStatus.CANCELLED,
        }
        if action not in mapping:
            raise HTTPException(status_code=400, detail="Unsupported action")
        mission.status = mapping[action]
        mission.updated_at = utc_now()
        return mission.model_dump(mode="json")

    @app.patch("/api/v1/missions/{mission_id}/priority")
    def reprioritize_mission(mission_id: str, req: ReprioritizeRequest) -> dict[str, Any]:
        mission = state.missions.get(mission_id)
        if not mission:
            raise HTTPException(status_code=404, detail="Mission not found")
        mission.priority = req.priority
        mission.updated_at = utc_now()
        return mission.model_dump(mode="json")

    # --- Goals & World Model ---
    @app.get("/api/v1/goals")
    def list_goals() -> list[dict[str, Any]]:
        return [g.model_dump(mode="json") for g in state.goals.list_goals()]

    @app.post("/api/v1/goals", status_code=201)
    def create_goal(goal: Goal) -> dict[str, Any]:
        saved = state.goals.create_goal(goal)
        return saved.model_dump(mode="json")

    @app.post("/api/v1/goals/{goal_id}/authorize")
    def authorize_goal(goal_id: str, req: AuthorizeGoalRequest) -> dict[str, Any]:
        try:
            saved = state.goals.authorize_goal(goal_id, initiative_policy=req.initiative_policy)
        except KeyError as exc:
            raise HTTPException(status_code=404, detail="Goal not found") from exc
        return saved.model_dump(mode="json")

    @app.get("/api/v1/world/nodes")
    def list_world_nodes() -> list[dict[str, Any]]:
        return [n.model_dump(mode="json") for n in state.world.list_nodes()]

    @app.post("/api/v1/world/nodes", status_code=201)
    def upsert_world_node(node: WorldNode) -> dict[str, Any]:
        return state.world.upsert_node(node).model_dump(mode="json")

    @app.get("/api/v1/world/blast-radius/{external_key:path}")
    def blast_radius(external_key: str) -> dict[str, Any]:
        return {
            "target": external_key,
            "impacted_nodes": state.world.compute_blast_radius(external_key),
        }

    # --- Memory ---
    @app.get("/api/v1/memory/items")
    def list_memory_items() -> list[dict[str, Any]]:
        return [i.model_dump(mode="json") for i in state.memory.list_items()]

    @app.post("/api/v1/memory/items", status_code=201)
    def ingest_memory(item: MemoryItem) -> dict[str, Any]:
        return state.memory.ingest(item).model_dump(mode="json")

    @app.post("/api/v1/memory/search")
    def search_memory(req: MemorySearchRequest) -> list[dict[str, Any]]:
        hits = state.memory.hybrid_search(
            req.query,
            allowed_scopes=req.allowed_scopes,
            allow_private=req.allow_private,
            limit=req.limit,
        )
        return [h.model_dump(mode="json") for h in hits]

    @app.post("/api/v1/memory/ppr-search")
    def ppr_search_memory(req: MemorySearchRequest) -> list[dict[str, Any]]:
        hits = state.memory.multi_hop_ppr_search(
            req.query,
            allowed_scopes=req.allowed_scopes,
            allow_private=req.allow_private,
            limit=req.limit,
        )
        return [h.model_dump(mode="json") for h in hits]

    @app.post("/api/v1/artifacts/claim-check", status_code=201)
    def pack_claim_check(req: ClaimCheckRequest) -> dict[str, Any]:
        packed = state.artifacts.pack_for_temporal(req.payload_text, content_type=req.content_type)
        if isinstance(packed, str):
            return {"offloaded": False, "size_bytes": len(packed.encode("utf-8"))}
        return {"offloaded": True, "ref": packed.model_dump(mode="json")}

    # --- Agents, Reflex & Dynamic Spawner ---
    @app.get("/api/v1/agents")
    def list_agents() -> dict[str, Any]:
        return {
            "permanent": [c.model_dump(mode="json") for c in state.a2a_cards],
            "ephemeral": [e.model_dump(mode="json") for e in state.spawner.list_active()],
        }

    @app.post("/api/v1/agents/reflex")
    def classify_reflex(req: ReflexRequest) -> dict[str, Any]:
        return state.reflex.classify(req.text, channel=req.channel).model_dump(mode="json")

    @app.post("/api/v1/agents/spawn", status_code=201)
    def spawn_specialist(req: SpawnRequest) -> dict[str, Any]:
        parent = state.manifests.get(req.parent_agent)
        if not parent:
            raise HTTPException(status_code=404, detail="Parent agent not found")
        spec = parent["spec"]
        try:
            child = state.spawner.spawn(
                mission_id=req.mission_id,
                parent_agent=req.parent_agent,
                parent_depth=req.parent_depth,
                parent_tools=spec["tools"],
                parent_scopes=spec["memory"]["read_scopes"],
                parent_autonomy=AutonomyLevel(spec["autonomy"]),
                parent_budget=MissionBudget(**spec["budgets"]),
                specialist_role=req.specialist_role,
                requested_tools=req.requested_tools,
                requested_scopes=req.requested_scopes,
                requested_autonomy=req.requested_autonomy,
                requested_budget=MissionBudget(
                    max_wall_time_seconds=min(req.ttl_seconds, spec["budgets"]["max_wall_time_seconds"]),
                    max_llm_tokens=min(250_000, spec["budgets"]["max_llm_tokens"]),
                    max_tool_calls=min(50, spec["budgets"]["max_tool_calls"]),
                ),
                success_criteria=req.success_criteria,
                ttl_seconds=req.ttl_seconds,
            )
        except SpawnConstraintError as exc:
            raise HTTPException(status_code=400, detail=str(exc)) from exc
        return child.model_dump(mode="json")

    # --- GPU, Skills, Dreaming, Evolution & Arena ---
    @app.get("/api/v1/gpu/status")
    def gpu_status() -> dict[str, Any]:
        return state.gpu_status

    @app.get("/api/v1/skills")
    def list_skills() -> list[dict[str, Any]]:
        return [s.model_dump(mode="json") for s in state.skills.list_skills()]

    @app.get("/api/v1/evolution/archive")
    def evolution_archive() -> list[dict[str, Any]]:
        return [n.model_dump(mode="json") for n in state.rsi.list_archive()]

    @app.post("/api/v1/dreaming/trigger", status_code=201)
    def trigger_dreaming(req: TriggerDreamingRequest) -> dict[str, Any]:
        session = state.dreaming.run_session(
            trigger=req.trigger,
            experiment_gains=req.experiment_gains,
            memories_processed=len(state.memory.list_items()),
            lessons_found=1,
        )
        return session.model_dump(mode="json")

    @app.get("/api/v1/arena/leaderboard")
    def arena_leaderboard() -> dict[str, Any]:
        return {
            "general_models": [r.model_dump(mode="json") for r in state.arena.leaderboard()],
            "rust_arena": [r.model_dump(mode="json") for r in state.arena.rust_leaderboard()],
        }

    # --- Governance, Grants, Autonomy & Kill Switch ---
    @app.get("/api/v1/governance/grants")
    def list_grants() -> list[dict[str, Any]]:
        return [g.model_dump(mode="json") for g in state.policy.list_grants()]

    @app.post("/api/v1/governance/grants", status_code=201)
    def upsert_grant(grant: PersistentGrant) -> dict[str, Any]:
        state.policy.upsert_grant(grant)
        return grant.model_dump(mode="json")

    @app.delete("/api/v1/governance/grants/{grant_id}")
    def revoke_grant(grant_id: str) -> dict[str, Any]:
        if not state.policy.revoke_grant(grant_id):
            raise HTTPException(status_code=404, detail="Grant not found")
        return {"revoked": grant_id}

    @app.get("/api/v1/governance/mcp-pins")
    def list_mcp_pins() -> list[dict[str, Any]]:
        return [p.model_dump(mode="json") for p in state.policy.list_mcp_pins()]

    @app.post("/api/v1/governance/mcp-pins", status_code=201)
    def pin_mcp_tool(pin: McpToolPin) -> dict[str, Any]:
        state.policy.pin_mcp_tool(pin)
        return pin.model_dump(mode="json")

    @app.put("/api/v1/governance/autonomy")
    def set_autonomy(req: AutonomyUpdateRequest) -> dict[str, Any]:
        state.policy.set_global_autonomy(req.ceiling)
        return {"autonomy_ceiling": state.policy.global_autonomy_ceiling.value}

    @app.post("/api/v1/governance/kill-switch")
    def toggle_kill_switch(req: KillSwitchRequest) -> dict[str, Any]:
        state.policy.set_kill_switch(req.enabled)
        return {"kill_switch": state.policy.kill_switch, "reason": req.reason}

    @app.get("/api/v1/audit/verify")
    def verify_audit() -> dict[str, Any]:
        check = state.policy.verify_audit_chain()
        return {
            "valid": check.valid,
            "checked_rows": check.checked_rows,
            "broken_at_seq": check.broken_at_seq,
        }

    @app.get("/api/v1/audit/events")
    def list_audit_events(limit: int = 50) -> list[dict[str, Any]]:
        return [e.model_dump(mode="json") for e in state.policy.list_audit_events(limit=limit)]

    @app.get("/api/v1/events/stream")
    def sse_stream() -> StreamingResponse:
        def gen():
            payload = json.dumps(overview())
            yield f"event: snapshot\ndata: {payload}\n\n"

        return StreamingResponse(gen(), media_type="text/event-stream")

    return app


app = create_app()
