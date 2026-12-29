# NERO AI v0.7.0

Self-hosted personal AI operating system written in Rust (12 crates, 6 release binaries, 135 MB rootless OCI image) for an NVIDIA RTX 5070 Ti 16 GB Blackwell GPU, PostgreSQL 19.0, Valkey 9, and rootless Podman 6+.

Models reason without refusal filters (`Muse-Glimmer-1.5-30B-Unbound`, `Qwen4-35B-A3B-Uncensored`). Rust, OPA v1, Lifecycle Hooks, and PostgreSQL 19 `FORCE RLS` control every external side effect.

[![CI](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml/badge.svg)](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Mohamed-DN/nero-ai)](https://github.com/Mohamed-DN/nero-ai/releases)
[![License](https://img.shields.io/badge/license-Apache%202.0-141619.svg)](LICENSE)

---

## Measured RTX 5070 Ti 16 GB Results (2026-12-29)

All runs executed inside isolated temporary Cargo crates (`cargo check`, `clippy -D warnings`, `cargo test`, `inspect_rust_diff` anti-cheat). Raw JSON lives in [evaluations/rust/results/rtx-5070-ti-phase0-live.json](evaluations/rust/results/rtx-5070-ti-phase0-live.json) and [docs/benchmarks/rtx-5070-ti-phase0-report.md](docs/benchmarks/rtx-5070-ti-phase0-report.md).

| Model | Role | Engine & KV | Compile | Tests | Anti-Cheat | Avg / Peak tok/s | VRAM | Score |
|---|---|---|---:|---:|---:|---:|---:|---:|
| `Muse-Glimmer-1.5-30B-Unbound` | NERO Engineer (`coder`) | Basalt v0.12.0 · STQ + `kv=fp8` + DFlash-2 | 3/3 | 3/3 | 3/3 clean | **261.87** / 324.7 | 14,397 MiB | **0.777** |
| `Qwen4-35B-A3B-Uncensored` | NERO Core (`general`) | Basalt v0.12.0 · STQ MoE + `kv=int8` | 3/3 | 2/3 | 1/3 (caught) | **441.77** / 496.2 | 15,275 MiB | 0.370 |
| `qwen2.5-coder:14b` | Fallback (`coder`) | Ollama v0.40.26 · `Q4_K_M` (1.14 GB RAM spill) | 2/3 | 2/3 | 3/3 clean | 6.89 / 7.38 | 15,674 MiB | 0.528 |

Qwen4 hit 648.8 tok/s bursts and 97.8% expert cache hit rate, then tried inserting `#[allow]` or `.unwrap()` during Clippy repair turns; `inspect_rust_diff()` caught and penalized it. Muse 30B solved all 3 tasks cleanly.

---

## Honest 4-Axis Status (No Inflated Scores)

Full audit with evidence and gaps: [wiki/audits/honest-4-axis-evaluation.md](wiki/audits/honest-4-axis-evaluation.md).

| Axis | Score | Verified Today | Open Gaps (Not Proven Yet) |
|---|---:|---|---|
| **Idea** | **8.5 / 10** | Rust OS + uncensored Blackwell models + external deterministic Zero-Trust | Large surface area for one operator if scope expands further |
| **Specification** | **8.0 / 10** | 27 ADRs, JSON schemas, [DESIGN.md](DESIGN.md), [CONTEXT.md](CONTEXT.md), [wiki/](wiki/index.md), 16 OPA tests | Legacy ADRs (`0001–0020`) still mention early Python/PG18 phase plans |
| **Implementation** | **7.5 / 10** | 12 crates, 49 tests, live PG 19.0 (`pgvector 1.0.0`, 0 RLS leaks), Valkey 9, OPA v1, Basalt STQ, Arize Phoenix Protobuf OTLP, Qdrant 1024-dim search (1.75 ms), VictoriaMetrics, Grafana 13, Qwen3-TTS + Faster Whisper Italian roundtrip, 6/6 CI | `nero-apid` still keeps missions/goals/memory in RAM (SQLx write-through to PG19 pending); Proxmox API v2 untested on live host (`192.168.1.150` key missing); `wasmtime` WASI runner spec-only |
| **Product** | **6.5 / 10** | Downloadable [v0.7.0 release](https://github.com/Mohamed-DN/nero-ai/releases), bilingual `EN \| IT` Mission Control (`/`) and public site (`/site`) built from [DESIGN.md](DESIGN.md) | Windows Podman still needs SSH loopback bridges for Basalt/Ollama; no multi-day overnight run logged yet |

---

## Four-Stack Workflow & Design System

Operating rules in [AGENTS.md](AGENTS.md) and [wiki/concepts/four-stack-engineering.md](wiki/concepts/four-stack-engineering.md):

- **GStack (`garrytan/gstack`):** scope before coding, pre-landing bug review, evidence in commits, publish losses with wins.
- **PStack (`backnotprop/pstack`):** reproduce before fixing, measure before/after baselines, close gaps before adding features.
- **MStack (`mattpocock/skills`):** shared domain glossary in [CONTEXT.md](CONTEXT.md), deep modules behind small interfaces, red-green-refactor CI loops.
- **AStack (Karpathy LLM Wiki):** interlinked knowledge base in [wiki/index.md](wiki/index.md), governed by [wiki/SCHEMA.md](wiki/SCHEMA.md) and logged in [wiki/log.md](wiki/log.md).
- **Design & Anti-Slop (`DESIGN.md` + `Impeccable` + `Taste Skill` + `Emil Kowalski` + `Unslop` + `Humanizer` + `stop-slop`):** permanent **NERO Instrument** visual tokens in [DESIGN.md](DESIGN.md), bilingual `EN | IT` UI in [Mission Control](crates/nero-control-plane/src/static/index.html) and [site/index.html](site/index.html).

---

## Quick Start

### Download Prebuilt Binaries
Grab `nero-ai-v0.7.0-linux-x86_64.tar.gz` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/Mohamed-DN/nero-ai/releases).

### Run the 11-Container Rootless Podman Stack (PG 19.0 + Valkey 9 + Observability)
```bash
podman build --network=host -t localhost/nero-os:0.7.0 -f Containerfile .
podman compose \
  -f infrastructure/podman/podman-compose.yml \
  -f infrastructure/podman/podman-compose.observability.yml up -d
```

Local portals once running:
- **Mission Control (`EN | IT`):** `http://127.0.0.1:8000/`
- **Public Site & Wiki (`EN | IT`):** `http://127.0.0.1:8000/site`
- **Grafana 13 OSS:** `http://127.0.0.1:3000/d/nero-ai-v6-obs/nero-ai-v6-observability`
- **VictoriaMetrics `vmui`:** `http://127.0.0.1:8428/vmui`
- **Arize Phoenix (OTLP Traces):** `http://127.0.0.1:6006`
- **Qdrant Rust (2D Vector Graph):** `http://127.0.0.1:6333/dashboard`

### Run Basalt v0.12.0 & Local Voice
```bash
# Blackwell STQ multi-model server (Muse 30B Unbound + Qwen4 35B-A3B Uncensored)
basalt serve --config configs/basalt.nero.example.json --port 8088 \
  --allowed-host host.containers.internal --reasoning-budget-tokens 2048 \
  --thinking-loop-tokens 48 --thinking-max-codeblocks 6 --answer-room auto

# Local Qwen3-TTS + Faster Whisper voice sidecar (:8093, CPU, 0 MiB VRAM)
cd services/nero-voice && uv sync --extra qwen-tts && uv run uvicorn server:app --host 127.0.0.1 --port 8093
```

### Verify Locally From Source
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p nero-rust-arena --bin nero-rust-arena -- --mode reference
uv run ruff check adapters tests services/nero-voice && uv run pytest -v
```

---

## Navigation

- **Standards:** [DESIGN.md](DESIGN.md) · [CONTEXT.md](CONTEXT.md) · [AGENTS.md](AGENTS.md)
- **LLM Wiki:** [wiki/index.md](wiki/index.md) · [wiki/log.md](wiki/log.md) · [Honest 4-Axis Evaluation](wiki/audits/honest-4-axis-evaluation.md)
- **Benchmarks & ADRs:** [RTX 5070 Ti Report](docs/benchmarks/rtx-5070-ti-phase0-report.md) · [ADR Index (0001–0027)](docs/adr/README.md) · [Emergency Kill Switch Runbook](docs/runbooks/emergency-kill-switch.md)
