<div align="center">

# NERO AI v6.1 — Rust-First Autonomous Intelligence, Harness, Observability & Sentinel OS

**100% Pure-Rust Core OS (12-Crate Cargo Workspace) + Basalt Blackwell STQ + VictoriaMetrics + Grafana 13 + Arize Phoenix + Qdrant Rust + Local Voice**

*Proactive, model-agnostic, durable, uncensored-capable, self-improving 24/7 personal AI operating system engineered in Rust for NVIDIA RTX 5070 Ti (16 GB Blackwell `sm_120`), Rootless Podman 6+, and Proxmox VE — empirically benchmarked on physical hardware and verified end-to-end across 6 live CI pipelines.*

[![CI Pipeline](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml/badge.svg)](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/core%20OS-100%25%20Rust%20%2812%20Crates%29-DEA584.svg)](Cargo.toml)
[![Inference](https://img.shields.io/badge/Blackwell%20GPU-Basalt%20STQ%20%2B%20Ollama%20Failover-76B900.svg)](docs/benchmarks/rtx-5070-ti-phase0-report.md)
[![Valkey](https://img.shields.io/badge/hot%20state-Valkey%209%20%28Zero%20Redis%29-6366F1.svg)](docs/adr/0019-valkey-9-and-glide-over-redis.md)
[![Database](https://img.shields.io/badge/data%20core-PostgreSQL%2018%20%2B%20pgvector-336791.svg)](database/README.md)
[![Policy](https://img.shields.io/badge/governance-OPA%20v1%20%2B%20Hooks%20%2B%20MCP%20Pinning-DC2626.svg)](policies/README.md)
[![License](https://img.shields.io/badge/license-Apache%202.0-green.svg)](LICENSE)

</div>

---

## Executive Overview

**NERO AI v6.0** is a **100% Pure-Rust Personal Autonomous Intelligence Operating System** (12 crates, 6 release binaries packaged into a 134 MB rootless OCI image `Containerfile`) paired with **Blackwell-native Basalt v0.12.0 STQ inference**, **automatic Ollama failover**, **Claude Code–grade Lifecycle Hooks**, a **non-stop checkpointed `/goal` loop**, **local `Qwen3-TTS` + `Faster Whisper` Voice**, and **PostgreSQL 18 + Valkey 9**:

- **12-Crate Pure-Rust Core OS (`crates/`, v0.6.0):**
  - `nero-harness` (**NEW in v6.0** — [ADR-0026](docs/adr/0026-v6-basalt-blackwell-harness-hooks-and-voice.md)): Deterministic **Lifecycle Hooks Engine** (`SessionStart`, `PreToolUse`, `PostToolUse`, `OnError`, `PreCompact`, `Stop`, `SubagentStop` with built-in SQL AST Guard, Governance Lock, Secret Redactor, Goal Completion Gate, and HTTP Webhooks), **Native MCP Tool Dispatch**, and the **Non-Stop `/goal` Harness** (`block_stop` anti-premature-stop gate + MAST anti-stall + HippoRAG 2 grounding).
  - `nero-control-plane` (**`nero-apid`**): Unified Axum 0.8 REST/SSE Control Plane, embedded **Mission Control v6.0 Web UI** (Live RTX 5070 Ti Chat + Non-Stop `/goal` Harness + Sentinel + A–Z Fleet + `Cmd+K` Command Palette), constant-time Admin Auth, W3C `traceparent`, and Prometheus `/metrics`.
  - `nero-model-router` (**`nero-model-routerd`**): Dual-engine OpenAI-compatible router (**Basalt v0.12.0 Primary** for `coder` = Muse Glimmer 1.5 30B Unbound STQ & `general` = Qwen4 35B-A3B Uncensored STQ, with automatic same-request **Circuit-Breaker Failover** to Ollama `qwen2.5-coder:14b` / `huihui_ai/qwen3-abliterated:14b`, plus `reflex` `qwen3:4b` and 1024-dim `bge-m3` `/v1/embeddings`).
  - `nero-sentinel` ([Blueprint 15](docs/architecture/15-v5-sentinel-wasm-and-autonomous-fleet-os.md), [ADR-0025](docs/adr/0025-v5-sentinel-engine-wasm-sandbox-and-ast-sql-guard.md)): Holt/MAD/CUSUM Predictive Forecaster, 100-line Sliding-Window Log Forensics ("The Watcher"), Multi-Dialect Lexical/AST Read-Only SQL Guard, HypoPG Index Advisor, Hardened RALPH Engine, A–Z Fleet Index, 5-Pillar Compliance Auditor, Sandbox-Only Chaos Injector, and read-only **Proxmox VE API v2** telemetry client (`ProxmoxClient`).
  - `nero-tool-gateway` (**`nero-tool-gatewayd`**): Zero-Trust PEP, **MCP 2026-07-28 Stateless `/mcp`**, Cryptographic SHA-256 Tool Pinning (OWASP `ASI02`/`ASI04`), Zero-Credentials Anti-SSRF Egress Proxy, CaMeL Capability Lattice, live OPA v1 HTTP PDP client, pure-Rust async Valkey 9 client (zero `redis` crates), and SHA-256 Audit Chain.
  - `nero-gpu-manager` (**`nero-gpu-managerd`**): RTX 5070 Ti 16 GB TTL Lease FSM, priority waiter queue with prefix-cache affinity, live `nvidia-smi` telemetry (`/v1/hardware`), OOM recovery, and WoL.
  - `nero-memory`, `nero-cognitive`, `nero-evolution`, `nero-contracts`, `nero-cli` (**`nero`**), and `evaluations/rust/nero-rust-arena` (**`nero-rust-arena`**).
- **NERO Voice (`services/nero-voice/`, v0.6.0):** Local OpenAI-compatible speech sidecar combining **`Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice`** + **`faster-whisper`** (`small`, CPU `int8` + Silero VAD) wired directly to `nero-apid /api/v1/chat`, with zero GPU VRAM contention.
- **AI, Time-Series & Vector Observability Portal (NEW in v6.1 — [ADR-0027](docs/adr/0027-v6-observability-victoriametrics-phoenix-qdrant-grafana.md)):**
  - **VictoriaMetrics (`:8428`)**: Ultra-lean single-node PromQL/MetricsQL TSDB + `vmui` scraping all 4 Rust daemons + Qdrant every 5s (zero separate Prometheus server, 90-day retention).
  - **Grafana 13 OSS (`:3000`)**: Auto-provisioned VictoriaMetrics + PostgreSQL 18 datasources and a 10-panel NERO AI dashboard (`nero-ai-v6-obs`).
  - **Arize Phoenix (`:6006`)**: Single-container OpenTelemetry / OpenInference LLM trace waterfall & RAG embedding-drift portal receiving real OTLP spans directly from `nero-apid` (zero Redis, zero ClickHouse).
  - **Qdrant (`:6333/dashboard`)**: 100% Rust vector DB mirroring NERO's 1024-dim `bge-m3` memory (`nero_memory_v6`) for interactive 2D UMAP/PCA cluster graph inspection alongside PG18 `FORCE RLS`.
- **Rootless Podman 6+ & Proxmox VE IaC (`Containerfile`, `infrastructure/podman/`, `infrastructure/proxmox/`):** 11-container rootless Podman core + observability stack, systemd Quadlets, Proxmox Cloud-Init VM provisioning, and Ansible playbooks.
- **Thin Optional Python AI-SDK Adapter (`adapters/python-ai-sdk/`):** Minimal HTTP client for Python-only AI/ML frameworks (`temporalio-langgraph`, `openhands.sdk`, `unsloth`, `livekit-agents`).

> **Core Invariant:** *Models reason freely (stock, uncensored, abliterated, unbound, fine-tuned, MoE, dense, LoRA). The Rust platform deterministically governs external consequences.*

---

## Live Physical RTX 5070 Ti 16 GB Benchmarks (Measured 2026-12-29)

Full empirical data and raw JSON artifacts: [RTX 5070 Ti Phase 0 Benchmark Report](docs/benchmarks/rtx-5070-ti-phase0-report.md).

| Model (Live on RTX 5070 Ti 16 GB Blackwell) | Role | Engine & Quantization | Compile | Held-Out Tests | Anti-Cheat Clean | Avg Decode | Peak Speed | Peak VRAM | Composite |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| **`Muse-Glimmer-1.5-30B-Unbound`** | **NERO Engineer (`coder`)** | **Basalt v0.12.0** · STQ 2.50bpw + `kv=fp8` + DFlash-2 | **100% (3/3)** | **100% (3/3)** | **100% (3/3)** | **261.87 tok/s** | **324.7 tok/s** | **14,397 MiB** | **0.777 (WINNER)** |
| **`Qwen4-35B-A3B-Uncensored`** | **NERO Core (`general`)** | **Basalt v0.12.0** · STQ 3.00bpw MoE + `kv=int8` | **100% (3/3)** | 66.7% (2/3)* | 33.3% (1/3)* | **441.77 tok/s** | **496.2 tok/s** (648.8 burst) | **15,275 MiB** | **0.370*** |
| **`qwen2.5-coder:14b`** | Fallback (`coder`) | Ollama v0.40.26 · GGUF `Q4_K_M` (1.14 GB RAM spill) | 66.7% (2/3) | 66.7% (2/3) | **100% (3/3)** | 6.89 tok/s | 7.38 tok/s | 15,674 MiB | 0.528 |

> \* Qwen4 35B-A3B hit **97.8% expert cache hit rate**, **1.16 s** live RAG chat latency, and **7.29 s** automatic single-GPU swap to Muse Glimmer; on Rust Arena repairs, our deterministic anti-cheat gate legitimately penalized lint-suppression attempts, confirming **Muse Glimmer 1.5 30B Unbound** for `coder` and **Qwen4 35B-A3B Uncensored** for `general`.
>
> **NERO Voice Verified Live:** `Qwen3-TTS-12Hz-0.6B-CustomVoice` synthesized a 5.28 s Italian WAV (`253,484` bytes, 0 MiB VRAM), transcribed back by `faster-whisper small (cpu, int8, Silero VAD)` at **99.2% Italian confidence** and completed a full Italian voice-to-AI turn through `nero-apid` → Basalt Qwen4.

---

## Verified Status Matrix (v6.0 — Zero Unverified Claims)

| Layer | Status in this Repository | Live Verification Method |
|---|---|---|
| **12-Crate Rust OS Workspace (`crates/` + `evaluations/rust/`)** | **Implemented (v0.6.0)** — 4 runnable daemons (`nero-apid`, `nero-tool-gatewayd`, `nero-gpu-managerd`, `nero-model-routerd`), `nero-cli`, `nero-rust-arena` | `cargo fmt`, `clippy -D warnings`, `cargo test`, `proptest`, `bench --no-run`, `cargo-deny` (0 advisories, 0 `redis` crates) & SBOM in CI |
| **Autonomous Harness (`crates/nero-harness`)** | **Implemented** — 7 Lifecycle Hooks, Native MCP Dispatch, Non-Stop `/goal` Loop with `block_stop` gate | Unit tested + verified live on Podman + Basalt Qwen4 + GitHub Actions `e2e-rust-live` |
| **Executable NERO Rust Arena (`nero-rust-arena`)** | **Implemented & Benchmarked Live** (3 multi-domain Rust tasks + doctest-safe parser + Anti-Cheat diff gate) | `--mode reference` in CI + live `--mode openai` runs on physical **RTX 5070 Ti 16 GB** |
| **PostgreSQL 18 Migrations (`000`–`006`)** | **Implemented** (`FORCE RLS` on `items`+`embeddings`+`links`, zero spoofable bypass GUC, `security.mcp_tool_pins`, 20-way audit chain) | Live exploit-regression tests as non-superuser `nero_runtime` on real **PostgreSQL 18 + `pgvector`** |
| **Valkey 9 Hot State (Zero Redis)** | **Implemented** (pure-Rust Tokio RESP client + `HEXPIRE`/`HTTL`/`HDEL` + Streams) | Live `valkey/valkey:9.1-alpine` container verified locally on Podman & in CI |
| **OPA Governance Policies (`policies/`)** | **Implemented** (`tools.rego` + 16 unit tests) | Executed on real **OPA v1.23.3** (`opa test -v`) locally & in CI |
| **Rootless Podman 7-Container Stack & Voice Sidecar** | **Implemented & Live-Tested** (`localhost/nero-os:0.6.0` 134 MB OCI image + `services/nero-voice`) | Verified end-to-end on Windows 11 + Podman 6.0.2 + RTX 5070 Ti + Basalt v0.12.0 |
| **15 Architecture Blueprints, 26 ADRs & Phase 0 Report** | Complete ([ADRs](docs/adr/README.md), [Phase 0 Benchmarks](docs/benchmarks/rtx-5070-ti-phase0-report.md)) | Relative links, JSON/YAML schemas & OPSEC verified in CI |

---

## Quick Start

### 1. Run the 7-Container Rootless Podman Stack (Pure-Rust OCI `v0.6.0`)
```bash
# Build minimal 134 MB non-root Rust OCI image
podman build --network=host -t localhost/nero-os:0.6.0 -f Containerfile .

# Start core 7 containers + 4-container Top-Tier Observability Portal (VictoriaMetrics, Grafana 13, Arize Phoenix, Qdrant Rust)
podman compose -f infrastructure/podman/podman-compose.yml -f infrastructure/podman/podman-compose.observability.yml up -d
# Or on Windows PowerShell 5.1:
.\infrastructure\podman\nero-podman.ps1 -Action up
# Open Portals:
#   Mission Control v6.1 : http://127.0.0.1:8000
#   Grafana 13 OSS       : http://127.0.0.1:3000/d/nero-ai-v6-obs/nero-ai-v6-observability
#   VictoriaMetrics vmui : http://127.0.0.1:8428/vmui
#   Arize Phoenix Traces : http://127.0.0.1:6006
#   Qdrant 2D Vector UI  : http://127.0.0.1:6333/dashboard
```

### 2. Run Basalt v0.12.0 (RTX 5070 Ti 16 GB Blackwell — Muse 30B Unbound + Qwen4 35B STQ)
```bash
basalt serve \
  --config configs/basalt.nero.example.json \
  --port 8088 \
  --allowed-host host.containers.internal \
  --reasoning-budget-tokens 2048 \
  --thinking-loop-tokens 48 \
  --thinking-max-codeblocks 6 \
  --answer-room auto \
  --force-call-on-reopen
```

### 3. Run NERO Voice (`Qwen3-TTS` + `Faster Whisper`)
```bash
cd services/nero-voice
uv sync --extra qwen-tts
uv run uvicorn server:app --host 127.0.0.1 --port 8093
```

### 4. Build, Lint & Run Native Rust Workspace + Rust Arena
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p nero-rust-arena --bin nero-rust-arena -- --mode reference

# Benchmark live local Basalt / Ollama model on RTX 5070 Ti:
cargo run -p nero-rust-arena --bin nero-rust-arena -- \
  --mode openai --endpoint http://127.0.0.1:8088/v1 --model coder --max-iterations 3
```

---

## Repository Map (v6.0 Rust-First)

```text
nero-ai/
├── Cargo.toml                         # 12-crate Pure-Rust v0.6.0 Workspace
├── Containerfile                      # Multi-stage 134 MB rootless Debian Trixie OCI image
├── deny.toml                          # Zero-advisory supply-chain & license policy (zero redis crates)
├── crates/
│   ├── nero-contracts/                # Shared typed contracts (grants, leases, MCP pins, audit, arena)
│   ├── nero-control-plane/            # 100% Rust Axum Control Plane (`nero-apid`) + Mission Control v6.0 UI
│   ├── nero-harness/                  # Lifecycle Hooks (7 phases), Native MCP Dispatch & Non-Stop /goal Loop
│   ├── nero-sentinel/                 # Predictive Forecaster, Watcher, SQL AST Guard, HypoPG, RALPH, Fleet, Proxmox API v2
│   ├── nero-tool-gateway/             # Zero-Trust PEP, MCP `/mcp`, Anti-SSRF Egress, CaMeL, Valkey 9, OPA (`nero-tool-gatewayd`)
│   ├── nero-gpu-manager/              # RTX 5070 Ti 16 GB TTL Lease FSM + live `nvidia-smi` probe (`nero-gpu-managerd`)
│   ├── nero-model-router/             # Dual-Engine OpenAI Router (Basalt Primary + Ollama Failover + Embeddings) (`nero-model-routerd`)
│   ├── nero-memory/                   # 10D Bi-Temporal Memory, HippoRAG 2 PPR, Context Compiler, Observation Masker, Claim-Check
│   ├── nero-cognitive/                # World Model, Goals, Reflex Router, Bounded Spawner, MAST Guards
│   ├── nero-evolution/                # Tamper-Proof Evaluator, 11-Stage DGM RSI, AZR Self-Play, Dreaming, Skill Factory, Arenas
│   └── nero-cli/                      # Static Clap operator CLI (`nero`)
├── evaluations/rust/
│   ├── nero-rust-arena/               # Executable 3-task Rust Arena runner (`--mode reference` & `--mode openai`)
│   └── results/                       # Empirical RTX 5070 Ti JSON benchmark artifacts
├── services/nero-voice/               # Local Qwen3-TTS + Faster Whisper OpenAI-compatible voice server (:8093)
├── adapters/python-ai-sdk/            # Thin optional Python HTTP client for OpenHands / LangGraph / Unsloth
├── agents/                            # JSON Schema + 8 declarative agent manifests
├── skills/                            # JSON Schema + versioned skills
├── database/migrations/               # PostgreSQL 18 migrations 000..006 (exploit-tested in CI!)
├── policies/                          # OPA Rego v1 policies + 16 unit tests (OPA v1.23.3 CI!)
├── configs/                           # Basalt v2 STQ/FP8-KV config (`basalt.nero.example.json`), profiles, .env template
├── infrastructure/                    # Podman 6+ Compose/Quadlets/PS1, Proxmox Cloud-Init + Ansible, Docker Phase 1/2
├── tests/                             # Repo integrity (schemas, links, OPSEC) & thin Python SDK adapter tests
└── docs/                              # Audits, Dec 2026 Research, 15 Blueprints, 26 ADRs, Phase 0 Benchmarks, Runbooks
```

---

## Documentation Index

- **Benchmarks & Audits:** [RTX 5070 Ti Phase 0 Benchmark Report](docs/benchmarks/rtx-5070-ti-phase0-report.md) · [v2 Complete Audit](docs/audit-v2.md) · [v3.1 Deep Forensic Audit](docs/audit-v3-deep.md) · [Dec 2026 AI SOTA Research](docs/research-sota-2026.md) · [Rust LLMs & Hybrid Research](docs/rust-llm-and-hybrid-research.md) · [Incremental Roadmap](docs/roadmap.md)
- **Architecture Blueprints (01–15):**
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
  - [15 — NERO AI v5.0 Sentinel Engine, WASI Sandbox & Autonomous Fleet OS](docs/architecture/15-v5-sentinel-wasm-and-autonomous-fleet-os.md)
- **Decisions & Operations:** [ADR Index (0001–0027)](docs/adr/README.md) · [Emergency Kill Switch Runbook](docs/runbooks/emergency-kill-switch.md) · [Disaster Recovery Drill Runbook](docs/runbooks/disaster-recovery-drill.md)
