# 02 — 15-Component Cognitive Architecture

A common anti-pattern in autonomous AI design is turning every cognitive concept into a separate microservice or dedicated LLM call. Inspired by **CoALA**, **Letta/MemGPT**, **Zep/Graphiti**, **A-MEM**, and **Darwin Gödel Machine**, NERO AI v3 assigns each of the **15 cognitive capabilities** to the exact execution mechanism that minimizes latency, VRAM contention, and operational overhead ([ADR-0013](../adr/0013-cognitive-os-15-components-classification.md)).

---

## 1. Classification of All 15 Cognitive Components

| # | Component | Implementation Mechanism | Runtime Plane | Code Location |
|---|---|---|---|---|
| 1 | **NERO Core** | Primary GPU LLM Agent (`general` — Qwen4-35B-A3B Uncensored STQ) | GPU (Resident) | `agents/core/agent.yaml` · `packages/nero_agents` |
| 2 | **NERO Reflex** | Permanent lightweight CPU LLM (2B–4B Q4) + deterministic fast rules | **Proxmox CPU 24/7** | `agents/reflex/agent.yaml` · `packages/nero_agents/reflex.py` |
| 3 | **NERO Attention** | **Deterministic scoring module** (urgency, goal priority, user alignment, budget) | Python Control Plane | `packages/nero_world/goals.py` (`AttentionScheduler`) |
| 4 | **NERO Goals** | **Persistent hierarchical goal engine** (short/medium/long-term + authorized triggers) | Python + PostgreSQL 18 | `packages/nero_world/goals.py` · `005_world_model_and_goals.sql` |
| 5 | **NERO Planner** | **Hierarchical workflow** (LangGraph inside Temporal: HTN decomposition + dynamic DAGs) | Control Plane + GPU | `packages/nero_agents/runtime.py` |
| 6 | **NERO World Model** | **Persistent Digital Twin graph** (projects, repos, VMs, containers, DBs, services, events) | Python + PostgreSQL 18 | `packages/nero_world/world_model.py` |
| 7 | **NERO Memory** | **10-Dimension bitemporal memory engine** (quarantine, contradiction detection, decay, RRF) | Python + PostgreSQL 18 | `packages/nero_memory` |
| 8 | **NERO Context Compiler** | **Deterministic token-budgeted compiler** (priority packing, prefix-cache stability, citations) | Python *(Rust/PyO3 candidate if >10ms p95)* | `packages/nero_context/compiler.py` |
| 9 | **NERO Curiosity** | **Hybrid gap-detection module** (world-model blind spots, low confidence, recurring errors → bounded research hypotheses) | Control Plane + Reflex | `packages/nero_evolution/dreaming.py` |
| 10 | **NERO Metacognition** | **Objective confidence & capability calibrator** (active skill check, historical success rates, memory trust, error streaks) | Python Control Plane | `packages/nero_agents/metacognition.py` |
| 11 | **NERO Dreaming** | **Asynchronous workflow** (event-driven + idle GPU + nocturnal Temporal schedule) | Control Plane + GPU batch | `packages/nero_evolution/dreaming.py` |
| 12 | **NERO Evolution** | **11-stage Recursive Self-Improvement engine** (DGM archive + GEPA + Skill Factory + Arena) | Control Plane + Sandbox + GPU | `packages/nero_evolution/rsi.py` |
| 13 | **NERO Simulation** | **Real deterministic pre-flight / sandbox dry-run** (`EXPLAIN`, `ROLLBACK`, `opa eval`, `cargo check`, sandbox execution) | Isolated Sandbox | `packages/nero_agents/simulation.py` |
| 14 | **NERO Guardian** | **Independent verifier** (deterministic checks FIRST: tests/clippy/SAST/OPA/SHA-256 evals; then independent LLM critique) | Control Plane + Sandbox | `agents/guardian/agent.yaml` · `packages/nero_evolution/evaluator.py` |
| 15 | **NERO Executive** | **Durable execution engine** (Temporal Workflows + Rust `nero-tool-gateway` + OpenHands) | Control Plane + Rust Gateway + Sandbox | `packages/nero_agents/runtime.py` · `crates/nero-tool-gateway` |

---

## 2. Dual-Process Cognitive Loop (Fast CPU Reflex vs Deep GPU Deliberation)

```mermaid
flowchart TB
    EVT["Inputs & World Events<br/>(User, Voice, Git, Proxmox, DB Metrics, Schedules)"] --> RFX["NERO Reflex (CPU 24/7, <350ms)<br/>Fast Classification, Triage & Routing"]
    RFX -->|"Routine / noise / health OK"| WM["Update World Model & Telemetry"]
    RFX -->|"Actionable / Goal-aligned / User request"| ATTN["NERO Attention<br/>Rank Priority vs Active Budgets"]
    ATTN --> CC["NERO Context Compiler<br/>Pack Identity + Goals + World Slice + 10D Memory + Relevant Skills"]
    CC --> META["NERO Metacognition<br/>Check Skill Availability, Historical Success & Confidence"]
    META -->|"Knowledge / skill gap"| CUR["NERO Curiosity -> Researcher / Skill Factory"]
    META -->|"Multi-step objective"| PLAN["NERO Planner (Core / HTN DAG)"]
    PLAN --> SIM["NERO Simulation<br/>(Real Dry-Run: EXPLAIN / cargo check / opa eval / Blast Radius)"]
    SIM --> EXEC["NERO Executive<br/>(Temporal + Rust Tool Gateway + OpenHands + Rust Engineer)"]
    EXEC --> GRD["NERO Guardian<br/>(Independent Deterministic + LLM Verification)"]
    GRD --> MEM["NERO Memory & World Model Update<br/>(Stores Decision Rationale, Outcome Score & Lessons)"]
    MEM -.->|"Event-Driven / Idle / Nightly"| DRM["NERO Dreaming & 11-Step RSI Evolution"]
```

---

## 3. Why This Architecture Avoids Both Under-Engineering and Bloat

- **Zero GPU waste on bookkeeping:** Attention, Goals, World Model, Context Compilation, Policy, Memory Retrieval, and Audit execute deterministically on CPU in single-digit milliseconds.
- **Always-on nervous system:** `NERO Reflex` operates 24/7 on CPU in ~3 GB RAM, keeping NERO perceptive and proactive even while the 300 W GPU workstation sleeps.
- **Grounded metacognition:** Instead of trusting an LLM's poorly calibrated verbal self-confidence, `NERO Metacognition` measures objective signals (matching active skill, past success rate, memory trust tiers, consecutive failure counter, compiler/test pass status).
- **Real simulation instead of role-play:** `NERO Simulation` computes actual World Model blast-radius graphs and runs real dry-runs (`opa eval`, SQL `EXPLAIN`, sandbox tests) before high-impact actions.
