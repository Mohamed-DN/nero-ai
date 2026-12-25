<div align="center">

# NERO AI v3 — Autonomous Intelligence OS

**Self-Hosted Hybrid Rust + Python Personal Autonomous Agent Operating System**

*Proactive, model-agnostic, durable, uncensored-capable, self-improving 24/7 intelligence platform engineered for Proxmox VE + NVIDIA RTX 5070 Ti (16 GB Blackwell).*

[![CI Pipeline](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml/badge.svg)](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/rust-workspace%20%28Tokio%20%2B%20Axum%29-DEA584.svg)](Cargo.toml)
[![Python](https://img.shields.io/badge/python-3.13%2B%20%28uv%29-3776AB.svg)](pyproject.toml)
[![Database](https://img.shields.io/badge/data%20core-PostgreSQL%2018%20%2B%20pgvector-336791.svg)](database/README.md)
[![Policy](https://img.shields.io/badge/governance-OPA%20v1%20%2B%20OpenBao-DC2626.svg)](policies/README.md)
[![License](https://img.shields.io/badge/license-Apache%202.0-green.svg)](LICENSE)

</div>

---

## Executive Overview

**NERO AI v3** is not a chatbot wrapper or a toy multi-agent script collection. It is a **Personal Autonomous Intelligence Operating System** designed around a **pragmatic hybrid Rust + Python architecture**:

- **Rust** owns the performance-, concurrency-, and safety-critical infrastructure hot path: **GPU Resource Manager** (`nero-gpu-manager`), **Zero-Trust Tool Gateway & Audit Chain** (`nero-tool-gateway`), **Typed Contracts** (`nero-contracts`), and **Operator CLI** (`nero-cli`).
- **Python 3.13** owns the AI & cognitive orchestration ecosystem: **Cognitive OS**, **LangGraph + Temporal (`temporalio-langgraph`)**, **OpenHands Software Agent SDK**, **10-Dimension Permanent Memory Engine**, **Context Compiler**, **World Model & Goal Management**, **Recursive Self-Improvement Engine (DGM + GEPA)**, **Dreaming Engine**, **Model Arena & Rust Arena**, and **FastAPI Mission Control**.
- **PostgreSQL 18 + `pgvector` + `pg_trgm`** serves as the unified ACID transactional, bitemporal memory, world model, evaluation, and tamper-evident audit core.

> **Core Invariant:** *Models reason freely (stock, uncensored, abliterated, unbound, fine-tuned, MoE, dense, LoRA). The platform deterministically governs external consequences.*
> Identity, memory, goals, skills, and missions belong to **NERO** and survive any LLM replacement.

---

## What Is Implemented & Verified vs Deployment Blueprint

We never claim unimplemented components as finished. Here is the exact status of **NERO AI v3.0**:

| Layer | Status in this Repository | Verification Method |
|---|---|---|
| **v2 & v3.0 Deep Audits + Dec 2026 Research** | Complete ([v2 Audit](docs/audit-v2.md), [v3.1 Deep Audit](docs/audit-v3-deep.md), [SOTA](docs/research-sota-2026.md), [Rust LLMs](docs/rust-llm-and-hybrid-research.md)) | Verified against Dec 2026 primary sources & live exploit CI tests |
| **13 Architecture Blueprints & 22 ADRs** | Complete ([Architecture](docs/architecture/01-system-overview.md), [ADRs](docs/adr/README.md)) | Cross-linked & reviewed |
| **Rust Workspace (`crates/`)** | **Implemented** (`nero-contracts`, `nero-gpu-manager` + `nero-gpu-managerd` TTL/Queue daemon, `nero-tool-gateway` + `nero-tool-gatewayd` MCP Pinning daemon, `nero-cli`; zero advisories via `jiff`) | `cargo fmt`, `clippy -D warnings`, `cargo test`, `proptest`, `audit`, `deny`, `bench --no-run` in CI |
| **NERO Rust Arena (`evaluations/rust/`)** | **Implemented** (executable benchmark crate + 5 non-trivial Rust tasks + Rust Anti-Cheat diff gate + scoring rubric) | Compiled & tested with `cargo test` in CI |
| **Python 3.13 Packages (`packages/`)** | **Implemented** (`nero_core` + Temporal Claim-Check, `nero_policy` + CaMeL Capability Flow & MCP Pinning, `nero_memory` + HippoRAG 2 PPR, `nero_context`, `nero_world`, `nero_agents` + MAST Guard, `nero_evolution` + AZR self-play) | `pytest` + `ruff` locally & in CI |
| **FastAPI Control Plane & Mission Control UI** | **Implemented** (`apps/api/`) with live REST/SSE controls, PPR search, MCP Pinning & interactive dashboard | End-to-end API & HTML tests via `httpx` + `pytest` |
| **PostgreSQL 18 Migrations (`000`–`006`)** | **Implemented** (non-superuser `nero_runtime`, **`FORCE RLS` on `items`+`embeddings`+`links` with zero spoofable bypass GUC**, concurrency-safe hash chain, partitioned `halfvec`, `security.mcp_tool_pins`, `execution.artifact_blobs`) | Executed & exploit-tested against real **PostgreSQL 18 + `pgvector`** container in CI |
| **Valkey 9 + Valkey GLIDE Hot State** | **Standardized 100% over Redis** ([ADR-0019](docs/adr/0019-valkey-9-and-glide-over-redis.md), Phase 2 Compose) | Executed & tested against real **`valkey/valkey:9-alpine`** (`HEXPIRE` + Streams) in CI |
| **OPA Governance Policies (`policies/`)** | **Implemented** (`tools.rego` + 16 unit tests — 1:1 parity on wildcards, autonomy ceiling, MCP rug-pull pinning, URL-mode elicitation & sandbox autonomy) | Executed on real **OPA v1.23.3** (`opa test -v`) in CI |
| **Hardware Live Benchmarks & Proxmox Deploy** | Blueprint & configs ready ([Roadmap](docs/roadmap.md)) | Pending execution on physical Proxmox + RTX 5070 Ti 16 GB |

---

## Master Hybrid Architecture (7 Planes)

```mermaid
flowchart TB
    subgraph P1["1. Presence & Interaction Plane"]
        MC["Mission Control UI (Web + SSE)"]
        CLI["nero-cli (Rust / Clap)"]
        VOICE["Voice Channel (LiveKit + Whisper + Qwen3-TTS)"]
        CUA["Isolated Computer Use (Playwright + Virtual Desktop)"]
    end

    subgraph P2["2. Cognitive OS Plane (Always-On Proxmox)"]
        RFX["NERO Reflex (CPU 2B-4B Permanent)"]
        WM["World Model + Goal Manager + Attention"]
        CC["Context Compiler (Token-Budgeted)"]
        MEM["10-Dimension Permanent Memory Engine"]
    end

    subgraph P3["3. Durable Execution & Multi-Agent Plane (Python)"]
        API["nero-api (FastAPI REST/SSE)"]
        TMP["Temporal Server (Single Source of Truth)"]
        MA["Multi-Agent Runtime (LangGraph + A2A + Spawner + Blackboard)"]
        ENG["NERO Engineer & Rust Engineer (OpenHands + rust-analyzer)"]
    end

    subgraph P4["4. Evolution, Dreaming & Arena Plane (Python + Rust)"]
        DRM["Dreaming Engine (Event-Driven + Idle + Nightly)"]
        RSI["11-Step Recursive Self-Improvement (DGM Archive + GEPA)"]
        SKF["Skill Factory + Rust Skill Factory"]
        ARN["Model Arena (IT/EN/AR) & NERO Rust Arena"]
        EVL["Tamper-Proof Evaluation Framework (SHA-256 Held-Out)"]
    end

    subgraph P5["5. Zero-Trust Action & Governance Plane (Rust + OPA)"]
        TGW["nero-tool-gateway (Rust / Axum / DashMap)<br/>Grants + Idempotency + Taint + Kill Switch"]
        OPA["OPA v1 (PDP — Separate Signed nero-governance Repo)"]
        BAO["OpenBao (Dynamic Short-TTL Secrets)"]
        SBX["Isolated Sandboxes (VLAN sandbox)<br/>Full Engineering Freedom + Egress Proxy"]
    end

    subgraph P6["6. Intelligence & Hardware Plane (RTX 5070 Ti 16 GB)"]
        GPU["nero-gpu-manager (Rust / Tokio)<br/>16 GB Lease FSM + P0-P4 + Preemption + Prefix Affinity"]
        INF["Basalt (STQ/NVFP4/DFlash 2) · ExLlamaV3 (EXL3/FP8 KV) · ik_llama.cpp / llama.cpp"]
    end

    subgraph P7["7. Data, Hot State, Audit & Observability Plane"]
        PG[("PostgreSQL 18 + pgvector + pg_trgm<br/>FORCE RLS + Partitioned halfvec + Serialized Audit Chain")]
        VK[("Valkey 9 + Valkey GLIDE (Rust Core)<br/>HEXPIRE Grants + Path Hash + Streams (Zero Redis)")]
        GIT["Forgejo (nero-ai) + Separate nero-governance"]
        OBS["OpenTelemetry -> Prometheus + Grafana (+ Langfuse Tier 2)"]
    end

    P1 --> API
    API --> P2
    API --> TMP
    P2 <--> MA
    TMP <--> MA
    MA --> ENG
    MA <--> P4
    P4 --> EVL
    MA --> TGW
    ENG --> TGW
    TGW --> OPA
    TGW --> BAO
    TGW --> SBX
    CUA --> SBX
    MA --> GPU
    P4 --> GPU
    GPU --> INF
    P2 --> PG
    TMP --> PG
    TGW --> PG
    TGW --> VK
    API --> VK
    P3 -.-> OBS
    P5 -.-> OBS
    P6 -.-> OBS
```

---

## Core Design Pillars

### 1. Full Support for Uncensored, Abliterated, Unbound & LoRA Models ([ADR-0008](docs/adr/0008-model-independent-security-and-uncensored-support.md))
- Zero blanket bans on uncensored, abliterated, or unbound models.
- Models are selected purely on **reproducible benchmarks** (intelligence, Rust/Python coding, tool calling, IT/EN/AR fluency, effective context window, throughput, VRAM).
- Initial candidate lineup for RTX 5070 Ti 16 GB + Proxmox CPU ([detailed research](docs/rust-llm-and-hybrid-research.md)):
  - **NERO Core (`general`):** `Qwen4-35B-A3B Uncensored STQ` (Basalt `sm_120`, STQ-Trellis 16 GB tier + DFlash).
  - **NERO Engineer / Rust Engineer (`coder`):** `Muse Glimmer 1.5 30B Unbound` (EXL3 2.5–3.5 bpw / STQ-Trellis) benchmarked head-to-head in **NERO Rust Arena** against `Qwen4-35B-A3B Uncensored STQ`, `Qwen3.8-27B`, and `Qwen3-Coder-Next` (80B-A3B MoE via 64 GB RAM offload).
  - **NERO Reflex (`reflex`, 24/7 CPU):** `Qwen3.5-4B` vs `Gemma 4 E4B` vs `Qwen3.5-2B` (Apache 2.0, Q4 on `llama.cpp` CPU).
  - **NERO Voice:** `Faster-Whisper` (`int8` CPU) + `Qwen3-TTS 0.6B` (streaming ~97 ms, multilingual IT/EN) with `Piper` CPU fallback.

### 2. Maximum Sustainable Autonomy via Persistent Granular Grants ([ADR-0014](docs/adr/0014-persistent-granular-grants-and-sandbox-autonomy.md))
- Agents operate with **unrestricted autonomous engineering freedom** inside dedicated `sandbox` and `lab` environments (creating/editing files, installing toolchains/dependencies, running compilers/containers/benchmarks, browsing, creating Git branches/repos, spawning bounded temporary specialists, and fixing bugs end-to-end).
- **Persistent Granular Grants** eliminate repetitive approval prompts on pre-authorized projects and reversible actions.
- **Auto-deploy low-risk improvements** automatically after passing CI, tamper-proof held-out evals, and independent `NERO Guardian` review, with automatic canary rollback.
- **Hard invariants never weakened:** `R5` governance/secrets/held-out evals are always `deny`; `Lethal Trifecta` (`private data + tainted external input + egress`) is always `deny`; corporate targets are air-gapped; `R4` irreversible external actions require explicit non-voice approval; Global Kill Switch halts all non-`R0` actions in <1 second.

### 3. Pragmatic Rust + Python Hybrid Architecture ([13-rust-python-hybrid-architecture.md](docs/architecture/13-rust-python-hybrid-architecture.md))
- Rust is used strictly where latency, concurrency, memory footprint, and safety provide **measurable operational wins** (`nero-gpu-manager`, `nero-tool-gateway`, `nero-contracts`, `nero-cli`), NOT for fashion.
- Python remains the core for LangGraph, Temporal, OpenHands SDK, memory/evolution logic, DSPy/GEPA, Unsloth QLoRA (≤14B on 16 GB), and FastAPI orchestration.
- Interoperability starts clean over **local HTTP/UDS JSON contracts** (zero fragile FFI bloat), reserving **PyO3 + Maturin** exclusively for measured CPU hot-path bottlenecks.

### 4. 15-Component Cognitive OS, 10-Dimension Memory & 11-Step Recursive Self-Improvement
- **Cognitive Architecture:** 15 capabilities cleanly mapped to deterministic modules, CPU Reflex, Temporal workflows, and GPU agents ([02-cognitive-architecture.md](docs/architecture/02-cognitive-architecture.md)).
- **10-Dimension Memory:** Working, Episodic, Semantic, Procedural, Personal, Prospective, Reflective (with decision rationale & outcome scores), Autobiographical, Project, and Shared Agent — backed by bitemporal PostgreSQL 18, `FORCE RLS`, contradiction detection, quarantine anti-poisoning, decay/compression, `halfvec` hybrid RRF, and **HippoRAG 2 Personalized PageRank (PPR)** multi-hop graph recall ([04-permanent-memory-and-context.md](docs/architecture/04-permanent-memory-and-context.md)).
- **11-Step RSI Cycle:** `Observe → Reflect → Diagnose → Research → Hypothesize → Experiment → Evaluate → Improve → Deploy → Monitor → Repeat` with a **Darwin Gödel Machine (DGM)** evolutionary archive, **GEPA**-inspired reflective optimization, and **Absolute Zero (AZR)** compiler-verified self-play ([07-recursive-self-improvement.md](docs/architecture/07-recursive-self-improvement.md)).
- **100% Valkey 9 + Valkey GLIDE (Zero Redis):** Standardized exclusively on BSD-3-Clause **Valkey 9** (`HEXPIRE`, Path Hash, forkless snapshots, Streams) with its native Rust **Valkey GLIDE** client across both Rust and Python ([ADR-0019](docs/adr/0019-valkey-9-and-glide-over-redis.md)).

---

## Quick Start (Local Development & Verification)

### 1. Run the Python Control Plane, Mission Control UI & Test Suite
```bash
# Install dev dependencies via uv (Python 3.13+)
uv sync --extra dev

# Run full Python test suite & linter
uv run pytest -v
uv run ruff check packages apps tests

# Launch FastAPI Control Plane + Interactive Mission Control Dashboard
uv run uvicorn apps.api.main:app --reload --port 8000
# Open http://127.0.0.1:8000 in your browser
```

### 2. Build, Lint & Test the Rust Workspace + NERO Rust Arena
```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p nero-cli -- gpu-sim
cargo run -p nero-cli -- verify-manifests --root .
```

### 3. Validate OPA Governance Policies
```bash
opa test policies/ -v
```

### 4. Bootstrap Local PostgreSQL 18 + pgvector Stack (Phase 1 & 2)
```bash
cp configs/.env.example configs/.env
docker compose --env-file configs/.env -f infrastructure/compose/docker-compose.phase1.yml up -d
# Phase 2 overlay (Valkey 9 + Temporal + OPA v1.23.3 + OpenBao dev):
docker compose --env-file configs/.env \
  -f infrastructure/compose/docker-compose.phase1.yml \
  -f infrastructure/compose/docker-compose.phase2.yml up -d
```

---

## Repository Map

```text
nero-ai/
├── Cargo.toml                         # Hybrid Rust workspace
├── deny.toml                          # cargo-deny supply-chain & license policy
├── pyproject.toml                     # Python 3.13 uv project & pytest/ruff config
├── crates/                            # Production Rust infrastructure crates
│   ├── nero-contracts/                # Typed domain contracts (grants, leases, audit, arena)
│   ├── nero-gpu-manager/              # Async 16 GB RTX 5070 Ti Lease FSM, preemption & failover
│   ├── nero-tool-gateway/             # Zero-Trust policy engine, idempotency, SHA-256 audit chain & Axum router
│   └── nero-cli/                      # Clap operator CLI (gpu-sim, policy-eval, verify-manifests, audit)
├── evaluations/rust/                  # Executable NERO Rust Arena benchmark crate & tasks
├── packages/                          # Python 3.13 cognitive & agentic vertical slices
│   ├── nero_core/                     # Pydantic v2 models, A2A Agent Cards, budgets, cognitive state
│   ├── nero_policy/                   # Persistent grants, policy evaluator, kill switch, idempotency
│   ├── nero_memory/                   # 10D bitemporal memory, quarantine, contradictions, decay, RRF, Rust KB
│   ├── nero_context/                  # Deterministic token-budgeted Context Compiler
│   ├── nero_world/                    # Persistent World Model graph + Goal Management + proactive triggers
│   ├── nero_agents/                   # Agent runtime, Reflex router, Rust Engineer loop, Blackboard, Spawner
│   └── nero_evolution/                # 11-step RSI (DGM archive), Dreaming, Skill Factory, Model/Rust Arena, Evaluator
├── apps/api/                          # FastAPI Control Plane + Mission Control Web Dashboard + SSE
├── agents/                            # JSON Schema + 8 declarative v3 agent manifests (including rust-engineer & reflex)
├── skills/                            # JSON Schema + versioned skills (postgres-health-check, rust-expert, rust-debugger)
├── database/migrations/               # PostgreSQL 18 migrations 000..006 (exploit-tested in real PG18 CI!)
├── policies/                          # OPA Rego v1 policies + 16 unit tests (tested on OPA v1.23.3 in CI!)
├── configs/                           # Basalt v2 + STQ/DFlash, model profiles, .env template
├── infrastructure/                    # Fixed Docker Compose Phase 1/2 + Proxmox VLAN topology
├── tests/                             # Full Python pytest suite (unit + integration + API + anti-cheat)
└── docs/                              # v2 & v3.1 Audits, Dec 2026 Research, 13 Architecture Docs, 22 ADRs, Runbooks, Roadmap
```

---

## Documentation Index

- **Audits & Research:** [v2 Complete Audit](docs/audit-v2.md) · [v3.1 Deep Forensic Audit](docs/audit-v3-deep.md) · [Dec 2026 AI SOTA Research](docs/research-sota-2026.md) · [Rust LLMs & Hybrid Research](docs/rust-llm-and-hybrid-research.md) · [Incremental Roadmap](docs/roadmap.md)
- **Architecture Blueprints (01–13):**
  - [01 — Master System Overview](docs/architecture/01-system-overview.md)
  - [02 — 15-Component Cognitive Architecture](docs/architecture/02-cognitive-architecture.md)
  - [03 — Durable Orchestration, Multi-Agent & Rust Engineer](docs/architecture/03-orchestration-multi-agent.md)
  - [04 — 10-Dimension Permanent Memory & Context Compiler](docs/architecture/04-permanent-memory-and-context.md)
  - [05 — World Model & Goal Management](docs/architecture/05-world-model-and-goals.md)
  - [06 — RTX 5070 Ti Inference, Model Arena & Rust Arena](docs/architecture/06-gpu-inference-and-model-arena.md)
  - [07 — Recursive Self-Improvement, Dreaming & Skill Factory](docs/architecture/07-recursive-self-improvement.md)
  - [08 — Model-Independent Security, Grants & Threat Model](docs/architecture/08-security-autonomy-governance.md)
  - [09 — Voice ("Jarvis") & Isolated Computer Use](docs/architecture/09-voice-and-computer-use.md)
  - [10 — Quantitative & Tamper-Proof Evaluation Framework](docs/architecture/10-evaluation-framework.md)
  - [11 — Mission Control API & Dashboard](docs/architecture/11-mission-control.md)
  - [12 — Operations & PostgreSQL 18 DBA Playbook](docs/architecture/12-operations-and-dba-playbook.md)
  - [13 — Rust + Python Hybrid Architecture & Interoperability](docs/architecture/13-rust-python-hybrid-architecture.md)
- **Decisions & Operations:** [ADR Index (0001–0022)](docs/adr/README.md) · [Emergency Kill Switch Runbook](docs/runbooks/emergency-kill-switch.md) · [Disaster Recovery Drill Runbook](docs/runbooks/disaster-recovery-drill.md)
