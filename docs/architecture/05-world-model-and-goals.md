# 05 — Persistent World Model & Goal Management System

## 1. NERO World Model (Digital Twin)

`WorldModel` (`packages/nero_world/world_model.py` + `005_world_model_and_goals.sql`) maintains a live directed graph of your digital environment:
- **Nodes (`world.nodes`):** `project`, `repository`, `server`, `vm`, `container`, `database`, `service`, `document`, `calendar_event`, `hardware`.
- **Edges (`world.edges`):** bi-temporal directed relationships (`runs_on`, `depends_on`, `backs_up_to`, `monitors`, `owns`, `blocks`).
- **Event Stream (`world.events`):** structured alerts and observations (`backup_failed`, `high_disk`, `new_hf_model`, `ci_failed`, `deadline_near`, `vram_oom`) triaged 24/7 by `NERO Reflex`.
- **Blast-Radius Computation:** before any impactful change or infrastructure intervention, `WorldModel.compute_blast_radius(node_key)` traverses reverse dependencies to reveal every downstream service, database, and active mission affected.

---

## 2. Hierarchical Goal Management System

Goals persist for **hours, weeks, or months** (`short`, `medium`, `long` horizons) in `goals.items` with parent-child decomposition, progress tracking, due dates, and explicit success criteria:

| Initiative Policy | Agent Behavior |
|---|---|
| `execute_autonomous` | NERO proactively detects matching World Model events or idle capacity and launches bounded missions under active Persistent Grants without waiting for a prompt. |
| `propose_in_briefing` | NERO identifies opportunities, new models, or refactors aligned with your goals and queues a structured proposal (`status = 'proposed'`) in Mission Control / Morning Briefing. |
| `manual_only` | Tracked passively; executes only when explicitly triggered by the user. |

---

## 3. Bounded Proactive Autonomy (Proactive Without Goal Drift)

- **Hard Alignment Invariant:** Agents may **propose** new goals, but only goals authorized by the user (`authorized_by IS NOT NULL`, `status = 'active'`) can trigger autonomous execution.
- **Attention Scheduler (`AttentionScheduler`):** Deterministic priority function balancing urgency, goal priority, user alignment, and recency so noisy low-value events never starve strategic engineering missions.
