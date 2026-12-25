"""End-to-end FastAPI Control Plane & Mission Control Dashboard tests."""

from __future__ import annotations

from fastapi.testclient import TestClient

from apps.api.main import create_app


def test_mission_control_full_lifecycle() -> None:
    app = create_app()
    client = TestClient(app)

    # 1. Mission Control HTML UI renders cleanly in English
    ui = client.get("/")
    assert ui.status_code == 200
    assert "NERO AI v3 — MISSION CONTROL" in ui.text

    # 2. Health & Overview
    health = client.get("/api/v1/health").json()
    assert health["status"] == "ok"
    assert health["loaded_agents"] >= 7

    ov = client.get("/api/v1/overview").json()
    assert ov["governance"]["audit_valid"] is True
    assert ov["counts"]["world_nodes"] >= 5

    # 3. Launch, pause, reprioritize, resume, and cancel a mission
    created = client.post(
        "/api/v1/missions",
        json={"title": "Audit Tokio crate", "objective": "Fix Tokio borrow checker E0382 in crate"},
    )
    assert created.status_code == 201
    mission = created.json()
    assert mission["assigned_agent"] == "nero-rust-engineer"
    mid = mission["id"]

    assert client.post(f"/api/v1/missions/{mid}/pause").json()["status"] == "paused"
    assert client.patch(f"/api/v1/missions/{mid}/priority", json={"priority": 9}).json()["priority"] == 9
    assert client.post(f"/api/v1/missions/{mid}/resume").json()["status"] == "running"
    assert client.post(f"/api/v1/missions/{mid}/cancel").json()["status"] == "cancelled"

    # 4. World Model blast radius & Memory Rust KB search
    br = client.get("/api/v1/world/blast-radius/vm:vm-data").json()
    assert "db:nero-pg18" in br["impacted_nodes"]

    hits = client.post("/api/v1/memory/search", json={"query": "E0382"}).json()
    assert len(hits) >= 1

    # 5. Dynamic specialist spawning bounded via API
    spawned = client.post(
        "/api/v1/agents/spawn",
        json={
            "mission_id": mid,
            "parent_agent": "nero-rust-engineer",
            "specialist_role": "rust-clippy-fixer",
            "requested_tools": ["sandbox.cargo_test"],
            "requested_scopes": ["global"],
            "requested_autonomy": "L2",
            "success_criteria": "Zero clippy warnings",
        },
    )
    assert spawned.status_code == 201
    assert spawned.json()["spawn_depth"] == 1

    # 6. Live global autonomy control & Emergency Kill Switch
    assert (
        client.put("/api/v1/governance/autonomy", json={"ceiling": "L2"}).json()["autonomy_ceiling"]
        == "L2"
    )
    assert (
        client.post(
            "/api/v1/governance/kill-switch",
            json={"enabled": True, "reason": "api_test"},
        ).json()["kill_switch"]
        is True
    )
    assert client.get("/api/v1/audit/verify").json()["valid"] is True

    # 7. v3.1 API: HippoRAG 2 PPR search, MCP Tool Pinning & Temporal Claim-Check
    ppr_hits = client.post("/api/v1/memory/ppr-search", json={"query": "E0382"}).json()
    assert len(ppr_hits) >= 1

    pin_res = client.post(
        "/api/v1/governance/mcp-pins",
        json={
            "server_id": "mcp-postgres",
            "tool_name": "postgres.read_stats",
            "descriptor_sha256": "deadbeef1234",
            "approved_by": "admin",
        },
    )
    assert pin_res.status_code == 201
    assert len(client.get("/api/v1/governance/mcp-pins").json()) == 1

    cc_res = client.post(
        "/api/v1/artifacts/claim-check",
        json={"payload_text": "A" * 70_000},
    )
    assert cc_res.status_code == 201
    assert cc_res.json()["offloaded"] is True

    # 8. SSE snapshot stream works
    sse = client.get("/api/v1/events/stream")
    assert sse.status_code == 200
    assert "event: snapshot" in sse.text
