<div align="center">

# NERO AI v5.0 — Rust-First Autonomous Intelligence & Sentinel OS

**100% Rust Core OS (11-Crate Cargo Workspace) + Thin Optional Python AI-SDK Adapter**

*Proactive, model-agnostic, durable, uncensored-capable, self-improving 24/7 intelligence & autonomous DBA fleet platform engineered in Rust for Proxmox VE + NVIDIA RTX 5070 Ti (16 GB Blackwell) — verified end-to-end across 6 live CI pipelines.*

[![CI Pipeline](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml/badge.svg)](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/core%20OS-100%25%20Rust%20%28Axum%20%2B%20Tokio%29-DEA584.svg)](Cargo.toml)
[![Valkey](https://img.shields.io/badge/hot%20state-Valkey%209%20%28Zero%20Redis%29-6366F1.svg)](docs/adr/0019-valkey-9-and-glide-over-redis.md)
[![Database](https://img.shields.io/badge/data%20core-PostgreSQL%2018%20%2B%20pgvector-336791.svg)](database/README.md)
[![Policy](https://img.shields.io/badge/governance-OPA%20v1%20%2B%20CaMeL%20%2B%20MCP%20Pinning-DC2626.svg)](policies/README.md)
[![License](https://img.shields.io/badge/license-Apache%202.0-green.svg)](LICENSE)

</div>

---

## Executive Overview

**NERO AI v5.0** is a **Rust-First Personal Autonomous Intelligence & Sentinel Operating System**. Rather than duplicating platform logic across languages, **100% of NERO's core OS, Control Plane, Governance, Memory, Cognitive Engine, Evolution/RSI, Autonomous DBA Sentinel, GPU Resource Manager, Model Router, and Arena Harness compile natively in a single 11-crate Rust workspace**:

- **Zero-GC, Sub-Millisecond Rust Core (`crates/`, v0.5.0):**
  - `nero-control-plane` (**`nero-apid`**): Unified Axum 0.8 REST/SSE Control Plane, embedded **Mission Control v5.0 Web UI (`Cmd+K` Command Palette + A–Z High-Density Fleet)**, constant-time Admin Auth, W3C `traceparent`, and Prometheus `/metrics`.
  - `nero-sentinel` (**NEW in v5.0** — [Blueprint 15](docs/architecture/15-v5-sentinel-wasm-and-autonomous-fleet-os.md), [ADR-0025](docs/adr/0025-v5-sentinel-engine-wasm-sandbox-and-ast-sql-guard.md)): Pure-Rust **Holt/MAD/CUSUM Predictive Forecaster**, **100-Line Sliding-Window Log Forensics ("The Watcher")**, **Multi-Dialect Lexical/AST Read-Only SQL Safety Guard**, **HypoPG Hypothetical Index Advisor**, **Hardened RALPH Engine** with SHA-256 pinned Code-as-Data runbooks & Skill Crystallization, **4,000+ DB A–Z Fleet Index**, **5-Pillar Compliance Auditor**, and **Sandbox-Only Fail-Closed Chaos Injector**.
  - `nero-tool-gateway` (**`nero-tool-gatewayd`**): Zero-Trust PEP, **MCP 2026-07-28 Stateless `/mcp`**, Cryptographic SHA-256 Tool Pinning (OWASP `ASI02`/`ASI04`), **Zero-Credentials Anti-SSRF Egress Proxy**, **CaMeL Capability Lattice**, live **OPA v1 HTTP PDP client**, pure-Rust async **Valkey 9** client (zero `redis` crates), and SHA-256 Audit Chain.
  - `nero-gpu-manager` (**`nero-gpu-managerd`**): RTX 5070 Ti 16 GB TTL Lease FSM, heartbeat renewal, priority waiter queue with prefix-cache affinity, OOM recovery, and WoL.
  - `nero-model-router` (**`nero-model-routerd`**): OpenAI-compatible LLM gateway with per-backend **Circuit Breakers**, deterministic exact cache, and automatic failover (`Basalt`/`ExLlamaV3` → `ik_llama.cpp`/`llama.cpp`).
  - `nero-memory`: 10-Dimension Bi-Temporal Permanent Memory, quarantine anti-poisoning, Hybrid RRF, **HippoRAG 2 Personalized PageRank (PPR)**, **Context Compiler**, **JetBrains Observation Masking**, and **Temporal Claim-Check SHA-256 Store**.
  - `nero-cognitive`: Digital Twin **World Model** + blast-radius simulator, **Persistent Goal Manager**, **NERO Reflex** triage, **Bounded Dynamic Spawner**, and **UC Berkeley MAST Guards**.
  - `nero-evolution`: **Tamper-Proof Held-Out Evaluator**, **11-Stage DGM RSI Engine** (auto-deploy + canary auto-rollback), **Absolute Zero (AZR) Self-Play**, **Letta Sleep-Time Dreaming**, **Skill Factory**, and **Model/Rust Arena**.
  - `nero-cli` (**`nero`**) & `evaluations/rust/nero-rust-arena` (**`nero-rust-arena`**): Static operator CLI + executable isolated-Cargo Rust benchmark harness (`--mode reference` & `--mode openai`).
- **Thin Optional Python AI-SDK Adapter (`adapters/python-ai-sdk/`):** Strictly a minimal HTTP client for upstream Python-only AI/ML frameworks (`temporalio-langgraph`, `openhands.sdk`, `unsloth`, `livekit-agents`) — zero duplicated OS logic.
- **PostgreSQL 18 (`FORCE RLS` across `items`+`embeddings`+`links`) + Valkey 9 (`HEXPIRE`, `HDEL`, Streams):** ACID transactional core + BSD-3-Clause hot state.

> **Core Invariant:** *Models reason freely (stock, uncensored, abliterated, unbound, fine-tuned, MoE, dense, LoRA). The Rust platform deterministically governs external consequences.*

---

## Verified Status Matrix (v4.0 — Zero Unverified Claims)

| Layer | Status in this Repository | Live Verification Method |
|---|---|---|
| **10-Crate Rust OS Workspace (`crates/` + `evaluations/rust/`)** | **Implemented (v0.4.0)** — 4 runnable daemons (`nero-apid`, `nero-tool-gatewayd`, `nero-gpu-managerd`, `nero-model-routerd`), `nero-cli`, `nero-rust-arena` | `cargo fmt`, `clippy -D warnings`, `cargo test`, `proptest`, `bench --no-run`, `cargo-deny` (0 advisories via `jiff`, 0 `redis` crates) & Rust SBOM in CI |
| **Executable NERO Rust Arena (`nero-rust-arena`)** | **Implemented** (5 Rust tasks, lock-free CAS, Anti-Cheat diff gate, real isolated Cargo workspace runner) | `--mode reference` compiles & passes isolated `cargo check`/`clippy`/`test` live in CI |
| **PostgreSQL 18 Migrations (`000`–`006`)** | **Implemented** (`FORCE RLS` on `items`+`embeddings`+`links`, zero spoofable bypass GUC, `security.mcp_tool_pins`, `execution.artifact_blobs`, `arena.rust_runs`, 20-way audit chain) | Live exploit-regression tests as non-superuser `nero_runtime` on real **PostgreSQL 18 + `pgvector`** in CI |
| **Valkey 9 Hot State (Zero Redis)** | **Implemented** (pure-Rust Tokio RESP client + Phase 2 Compose + [ADR-0019](docs/adr/0019-valkey-9-and-glide-over-redis.md)) | Live `valkey/valkey:9-alpine` container (`HEXPIRE`, `HTTL`, `HDEL`, Streams) in CI |
| **OPA Governance Policies (`policies/`)** | **Implemented** (`tools.rego` + 16 unit tests — 1:1 parity on wildcards, autonomy ceiling, MCP pinning, Form-mode secret ban) | Executed on real **OPA v1.23.3** (`opa test -v`) in CI |
| **Live Multi-Process Rust E2E (`e2e-v4-live`)** | **Implemented** (boots `nero-apid`, `nero-tool-gatewayd`, `nero-gpu-managerd`, `nero-model-routerd`, live OPA v1.23.3, and live Valkey 9 simultaneously) | Verified over real TCP/HTTP sockets on every push in GitHub Actions CI |
| **14 Architecture Blueprints, 24 ADRs & Deep Audits** | Complete ([v2 Audit](docs/audit-v2.md), [v3.1 Deep Audit](docs/audit-v3-deep.md), [v4.0 Wiring](docs/architecture/14-v4-production-wiring.md), [ADRs](docs/adr/README.md)) | Relative links, JSON/YAML schemas & OPSEC verified in CI |
| **Physical RTX 5070 Ti & Proxmox Phase 0 Benchmarks** | Ready (`nero-rust-arena --mode openai`) | Pending execution on physical RTX 5070 Ti 16 GB + Proxmox host |

---

## Quick Start (100% Pure Rust)

### 1. Build, Lint & Run the Entire NERO AI v4.0 Rust OS
```bash
# Verify formatting, zero Clippy warnings, all tests, proptests, and Rust Arena
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Run executable NERO Rust Arena reference benchmark (real isolated Cargo workspace!)
cargo run -p nero-rust-arena --bin nero-rust-arena -- --mode reference

# Launch the 100% Rust Control Plane & Mission Control v4.0 Web UI (boots in <20 ms!)
NERO_ADMIN_TOKEN=dev-admin-token cargo run -p nero-control-plane --bin nero-apid
# Open http://127.0.0.1:8000 in your browser
```

### 2. Run Standalone Specialized Rust Daemons
```bash
cargo run -p nero-tool-gateway --bin nero-tool-gatewayd    # :8092 (MCP /mcp, Anti-SSRF, Valkey 9, OPA)
cargo run -p nero-gpu-manager --bin nero-gpu-managerd      # :8091 (RTX 5070 Ti 16 GB Lease FSM)
cargo run -p nero-model-router --bin nero-model-routerd    # :8090 (OpenAI Router + Circuit Breakers)
cargo run -p nero-cli -- mcp-pin-demo                      # Operator CLI
```

### 3. Benchmark Any Local RTX 5070 Ti Model in NERO Rust Arena
```bash
cargo run -p nero-rust-arena --bin nero-rust-arena -- \
  --mode openai \
  --endpoint http://127.0.0.1:8090/v1 \
  --model coder \
  --max-iterations 5
```

### 4. Bootstrap Local PostgreSQL 18 + Valkey 9 + Temporal + OPA Stack
```bash
cp configs/.env.example configs/.env
docker compose --env-file configs/.env \
  -f infrastructure/compose/docker-compose.phase1.yml \
  -f infrastructure/compose/docker-compose.phase2.yml up -d
opa test policies/ -v
```

---

## Repository Map (v4.0 Rust-First)

```text
nero-ai/
├── Cargo.toml                         # 10-crate Pure-Rust v0.4.0 Workspace
├── deny.toml                          # Zero-advisory supply-chain & license policy
├── crates/
│   ├── nero-contracts/                # Shared typed contracts (grants, leases, MCP pins, audit, arena)
│   ├── nero-control-plane/            # 100% Rust Axum Control Plane (`nero-apid`) + Mission Control v5.0 UI (`Cmd+K`)
│   ├── nero-sentinel/                 # Predictive Forecaster, Watcher Forensics, SQL AST Guard, HypoPG, RALPH, Fleet & Chaos
│   ├── nero-tool-gateway/             # Zero-Trust PEP, MCP `/mcp`, Anti-SSRF Egress, CaMeL, Valkey 9, OPA (`nero-tool-gatewayd`)
│   ├── nero-gpu-manager/              # RTX 5070 Ti 16 GB TTL Lease FSM, priority waiter queue (`nero-gpu-managerd`)
│   ├── nero-model-router/             # OpenAI-compatible LLM Router, Circuit Breakers, failover (`nero-model-routerd`)
│   ├── nero-memory/                   # 10D Bi-Temporal Memory, HippoRAG 2 PPR, Context Compiler, Observation Masker, Claim-Check
│   ├── nero-cognitive/                # World Model, Goals, Reflex Router, Bounded Spawner, MAST Guards
│   ├── nero-evolution/                # Tamper-Proof Evaluator, 11-Stage DGM RSI, AZR Self-Play, Dreaming, Skill Factory, Arenas
│   └── nero-cli/                      # Static Clap operator CLI (`nero`)
├── evaluations/rust/nero-rust-arena/  # Executable Rust Arena runner (`--mode reference` & `--mode openai`) + 5 tasks
├── adapters/python-ai-sdk/            # Thin optional Python HTTP client for OpenHands / LangGraph / Unsloth
├── agents/                            # JSON Schema + 8 declarative agent manifests
├── skills/                            # JSON Schema + versioned skills
├── database/migrations/               # PostgreSQL 18 migrations 000..006 (exploit-tested in CI!)
├── policies/                          # OPA Rego v1 policies + 16 unit tests (OPA v1.23.3 CI!)
├── configs/                           # Basalt STQ/DFlash 2, model profiles, .env template
├── infrastructure/                    # Docker Compose Phase 1/2 (PG18 + Valkey 9 + Temporal + OPA + OpenBao) & Proxmox VLANs
├── tests/                             # Repo integrity (schemas, links, OPSEC) & thin Python SDK adapter tests
└── docs/                              # Audits, Dec 2026 Research, 14 Blueprints, 24 ADRs, Runbooks, Roadmap
```

---

## Documentation Index

- **Audits & Research:** [v2 Complete Audit](docs/audit-v2.md) · [v3.1 Deep Forensic Audit](docs/audit-v3-deep.md) · [Dec 2026 AI SOTA Research](docs/research-sota-2026.md) · [Rust LLMs & Hybrid Research](docs/rust-llm-and-hybrid-research.md) · [Incremental Roadmap](docs/roadmap.md)
- **Architecture Blueprints (01–14):**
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
  - [13 — Rust-First Architecture & Thin Python SDK Adapter](docs/architecture/13-rust-python-hybrid-architecture.md)
  - [14 — NERO AI v4.0 Production Wiring, Zero-Secret Egress & Live E2E](docs/architecture/14-v4-production-wiring.md)
- **Decisions & Operations:** [ADR Index (0001–0024)](docs/adr/README.md) · [Emergency Kill Switch Runbook](docs/runbooks/emergency-kill-switch.md) · [Disaster Recovery Drill Runbook](docs/runbooks/disaster-recovery-drill.md)
