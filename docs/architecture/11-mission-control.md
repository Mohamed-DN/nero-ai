# 11 — Mission Control Architecture, API Contracts & Live UI

Mission Control (`apps/api/`) is the real-time command center for the entire NERO AI v3 OS.

---

## 1. Live Capabilities

| View | Telemetry Shown | Immediate Operator Controls |
|---|---|---|
| **Governance & Autonomy Bar** | System health, global autonomy ceiling (`L0–L4`), `Kill Switch` state, active GPU model & VRAM bar | Live autonomy ceiling change, one-click **Emergency Kill Switch**, persistent grant create/revoke |
| **Missions & Workflows** | Active/paused/completed missions, priority, assigned agents, remaining budgets | **Pause, Resume, Reprioritize (1–10), Cancel**, launch new missions |
| **Goals & World Model** | Short/medium/long-term goal tree, Digital Twin graph nodes & recent events | Authorize proposed goals, adjust `initiative_policy`, inspect blast radius |
| **Agents & Dynamic Spawner** | Permanent agents, A2A Agent Cards, active temporary spawned specialists (depth, TTL, tools) | Inspect cards, spawn or forcefully terminate ephemeral specialists |
| **10D Memory Explorer** | Memory items across all dimensions, quarantine queue, contradictions | Live hybrid search, approve/reject quarantine items, selective forget |
| **GPU, Model Arena & Rust Arena** | Resident model, `nero-gpu-manager` Lease FSM, P0–P4 queue, IT/EN/AR & Rust leaderboards | Inspect quantizations (STQ/EXL3/GGUF), promote/rollback profiles |
| **Evolution, Dreaming & Skills** | 11-stage RSI runs, DGM evolutionary archive, Dreaming sessions, Skill Registry metrics | Trigger Dreaming, inspect eval deltas, promote/revoke skills |
| **Approvals & Hash-Chain Audit** | Pending `R4`/tainted HITL approvals, tamper-evident audit trail | Approve/Reject, run live SHA-256 audit-chain verification |

---

## 2. REST & SSE Contracts (`apps/api/main.py`)

| Method | Endpoint | Purpose |
|---|---|---|
| `GET` | `/` | Serves the interactive English **Mission Control Web UI** |
| `GET` | `/api/v1/health` | Subsystem health status |
| `GET` | `/api/v1/overview` | Aggregated snapshot for dashboard panels |
| `GET/POST` | `/api/v1/missions` | List and launch missions |
| `POST` | `/api/v1/missions/{id}/{pause\|resume\|cancel}` | Pause, resume, or cancel any mission |
| `PATCH` | `/api/v1/missions/{id}/priority` | Change mission priority (`1..10`) |
| `GET/POST` | `/api/v1/goals` | List and create persistent goals |
| `POST` | `/api/v1/goals/{id}/authorize` | Authorize a proposed goal for autonomous execution |
| `GET/POST` | `/api/v1/world/nodes` · `GET /api/v1/world/blast-radius/{key}` | Digital Twin CRUD & blast-radius graph query |
| `GET/POST` | `/api/v1/memory/items` · `POST /api/v1/memory/search` | 10D memory ingestion (with quarantine) & hybrid RRF search |
| `GET` | `/api/v1/agents` · `POST /api/v1/agents/spawn` | Roster, A2A cards, and bounded dynamic spawning |
| `GET` | `/api/v1/gpu/status` | `GPUResourceManager` state, VRAM, queue & failover stats |
| `GET` | `/api/v1/skills` · `GET /api/v1/evolution/archive` · `GET /api/v1/arena/leaderboard` | Skill Factory, DGM Archive, Model Arena & Rust Arena |
| `GET/POST` | `/api/v1/governance/grants` · `DELETE /api/v1/governance/grants/{id}` | Manage & immediately revoke Persistent Granular Grants |
| `PUT` | `/api/v1/governance/autonomy` | Set global autonomy ceiling (`L0–L4`) |
| `POST` | `/api/v1/governance/kill-switch` | Toggle Global Kill Switch |
| `GET` | `/api/v1/audit/verify` | Verify SHA-256 audit hash-chain integrity |
| `GET` | `/api/v1/events/stream` | Real-time **Server-Sent Events (SSE)** stream |
