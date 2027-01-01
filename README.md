# NERO AI v1.0.0

Self-hosted personal AI operating system written in Rust (13 crates, 7 release binaries, rootless OCI image) for an NVIDIA RTX 5070 Ti 16 GB Blackwell GPU, PostgreSQL 19.0 (`PgStore` live persistence + `FORCE RLS`), Valkey 9, self-hosted SearXNG, and rootless Podman 6+.

Models reason without refusal filters (`Muse-Glimmer-1.5-30B-Unbound`, `Qwen4-35B-A3B-Uncensored`). The **NERO Native Rust Harness** synthesizes the best verified patterns from `NousResearch/hermes-agent`, `deepseek-ai/deepseek-harness`, and `ryanalberts/best-of-agent-harnesses` cleanly in pure Rust: 3-tier KV-cacheable `PromptCompiler` (`SOUL.md`), DeepSeek `reasoning_content` + `reasoning_effort`, **22 built-in tools** (8 for databases, Hermes `session_search`, autonomous `skill_create`, and fuel-metered `wasmi 2.0` `wasm_exec`), SSE streaming chat (`/api/v1/chat/stream`), MCP `2026-07-28` Origin/stateless hardening, parallel read-only `JoinSet` fan-out, runaway duplicate-call guard, PG 19.0 durable append-only session fork/compact/ShareGPT export, durable `/goal` checkpoints, background 30s 5-field UTC cron worker, opt-in Playwright MCP sidecar, and `GET /llms.txt` — all under 9 Lifecycle Hooks, OPA v1, PostgreSQL 19 `FORCE RLS`, and zero-audit/zero-SQL **Ghost** (`secret_readonly`) & **Blackbox** (`detached`) isolation.

[![CI](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml/badge.svg)](https://github.com/Mohamed-DN/nero-ai/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Mohamed-DN/nero-ai)](https://github.com/Mohamed-DN/nero-ai/releases)
[![License](https://img.shields.io/badge/license-Apache%202.0-141619.svg)](LICENSE)

---

## Measured RTX 5070 Ti 16 GB Results — 5-Task Multi-File Arena (2026-12-29)

All runs executed inside isolated temporary Cargo crates (`cargo check`, `clippy -D warnings`, `cargo test`, `inspect_rust_diff` anti-cheat), including 2 real multi-file module integration tasks (`src/types.rs + src/policy.rs + src/lib.rs`, `src/events.rs + src/lib.rs`). Raw JSON lives in [rtx-5070-ti-v1-multifile-muse30b.json](evaluations/rust/results/rtx-5070-ti-v1-multifile-muse30b.json), [rtx-5070-ti-v1-multifile-qwen4-35b.json](evaluations/rust/results/rtx-5070-ti-v1-multifile-qwen4-35b.json), and [rtx-5070-ti-phase0-live.json](evaluations/rust/results/rtx-5070-ti-phase0-live.json).

| Model | Role | Engine & KV | Compile | Tests (Multi-File) | Anti-Cheat | Avg / Peak tok/s | VRAM | Score |
|---|---|---|---:|---:|---:|---:|---:|---:|
| `Muse-Glimmer-1.5-30B-Unbound` | NERO Engineer (`coder`) | Basalt v0.12.0 · STQ + `kv=fp8` + DFlash-2 | **5/5** | **5/5 (2/2 1st try)** | **5/5 clean** | **318.36** / 460.3 | 14,397 MiB | **0.965** |
| `Qwen4-35B-A3B-Uncensored` | NERO Core (`general`) | Basalt v0.12.0 · STQ MoE + `kv=int8` | 3/5 | 3/5 (0/2 multi-file) | 1/5 (4× caught) | **406.06** / 441.6 | 15,275 MiB | 0.435 |
| `qwen2.5-coder:14b` | Fallback (`coder`) | Ollama v0.40.26 · `Q4_K_M` (Phase 0 3-task) | 2/3 | 2/3 | 3/3 clean | 6.89 / 7.38 | 15,674 MiB | 0.528 |

This live 5-task multi-file benchmark proves quantitatively why NERO separates roles on a single 16 GB Blackwell GPU: `Qwen4 35B-A3B` excels as the ultra-fast `406 tok/s` orchestrator/chat brain, while `Muse-Glimmer-1.5-30B-Unbound` solves 5/5 Rust tasks cleanly (including both multi-file tasks on the first try at `318.36 tok/s`, `49.67s` total).

---

## Honest 4-Axis Status (No Inflated Scores)

Full audit with evidence and gaps: [wiki/audits/honest-4-axis-evaluation.md](wiki/audits/honest-4-axis-evaluation.md).

| Axis | Score | Verified Today | Open Gaps (Not Proven Yet) |
|---|---:|---|---|
| **Idea** | **9.0 / 10** | Empirically proven thesis: pure-Rust OS pairing uncensored dual Blackwell models (`Muse 0.965 Rust` + `Qwen4 406 tok/s Core`) under external deterministic Zero-Trust + fuel-metered Wasm | Broad solo-operator surface area requires strict feature discipline |
| **Specification** | **9.2 / 10** | 28 ADRs ([ADR-0028](docs/adr/0028-v1-wasm-sandbox-sse-streaming-and-full-pg19-durability.md) + inline superseded notices in `0001`/`0002`/`0009`), 7 PG19 migrations, JSON schemas, [DESIGN.md](DESIGN.md), [CONTEXT.md](CONTEXT.md), [SOUL.md](SOUL.md), [llms.txt](llms.txt), [wiki/](wiki/index.md), 16 OPA tests | Historical ADR archive retained intentionally rather than deleted |
| **Implementation** | **9.5 / 10** | 12 pure-Rust crates (`57` tests, `clippy -D warnings`, 0 `redis` crates), **embedded `wasmi 2.0` fuel-metered Wasm sandbox (`wasm_exec`)**, **SSE streaming chat (`/api/v1/chat/stream`)**, **MCP `2026-07-28` Origin 403/stateless hardening**, **full PG 19.0 durability (`000..007`) + Ghost/Blackbox zero-SQL**, **live 30s background Cron Worker verified via `nero soak-verify`**, **live 5-task multi-file RTX 5070 Ti Arena (`Muse 5/5 0.965`)**, **Playwright MCP sidecar profile**, live Basalt STQ, Phoenix, Qdrant, VM, Grafana, Voice, 6/6 CI | Proxmox VE API v2 verified on fixtures, not yet connected to a live PVE API token |
| **Product** | **8.9 / 10** | Downloadable [v1.0.0 release](https://github.com/Mohamed-DN/nero-ai/releases), full PG 19.0 restart durability, SSE streaming bilingual `EN \| IT` Mission Control & `/site`, one-click Windows launcher ([scripts/start-nero.ps1](scripts/start-nero.ps1)), automated `nero soak-verify` CLI, local `*.darknero.com` proxy | Windows `hosts` mapping requires one Admin run; Windows Podman still uses SSH bridges for host Basalt/Ollama; 24-hour unattended overnight log still pending |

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
Grab `nero-ai-v1.0.0-linux-x86_64.tar.gz` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/Mohamed-DN/nero-ai/releases).

### Run the Rootless Podman Stack (PG 19.0 + Valkey 9 + SearXNG + `*.darknero.com` + Observability + Optional Browser MCP)
```bash
# Windows one-click launcher (RAM check + Podman core/observability + SSH bridges; optional -WithBasalt -WithVoice):
powershell -ExecutionPolicy Bypass -File scripts/start-nero.ps1

# Or manual Podman build & compose (add -f infrastructure/podman/podman-compose.browser.yml for Playwright MCP):
podman build --network=host -t localhost/nero-os:1.0.0 -f Containerfile .
podman compose \
  -f infrastructure/podman/podman-compose.yml \
  -f infrastructure/podman/podman-compose.observability.yml up -d

# Optional: map local-only *.darknero.com subdomains to 127.0.0.1 (Windows Admin PowerShell)
powershell -ExecutionPolicy Bypass -File infrastructure/local-domains/setup-darknero-hosts.ps1
```

Local portals once running (loopback `127.0.0.1` ONLY — zero public exposure):
- **Mission Control (`EN | IT`, Standard + Ghost + Blackbox):** `http://app.darknero.com:8080/` (or `http://127.0.0.1:8000/`)
- **Public Site & Wiki (`EN | IT`):** `http://darknero.com:8080/` (or `http://127.0.0.1:8000/site`)
- **API & Built-In MCP JSON-RPC 2.0:** `http://api.darknero.com:8080/mcp` (or `http://127.0.0.1:8000/mcp`)
- **SearXNG Private Web Search:** `http://search.darknero.com:8080` (or `http://127.0.0.1:8888`)
- **Grafana 13 OSS:** `http://grafana.darknero.com:8080/d/nero-ai-v6-obs/nero-ai-v6-observability` (or `http://127.0.0.1:3000`)
- **VictoriaMetrics `vmui`:** `http://metrics.darknero.com:8080/vmui` (or `http://127.0.0.1:8428/vmui`)
- **Arize Phoenix (OTLP Traces):** `http://traces.darknero.com:8080` (or `http://127.0.0.1:6006`)
- **Qdrant Rust (2D Vector Graph):** `http://vector.darknero.com:8080/dashboard` (or `http://127.0.0.1:6333/dashboard`)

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

- **Handover (Start Here for Any AI / Engineer):** [HANDOVER.md](HANDOVER.md)
- **Standards:** [DESIGN.md](DESIGN.md) · [CONTEXT.md](CONTEXT.md) · [AGENTS.md](AGENTS.md) · [SOUL.md](SOUL.md) · [llms.txt](llms.txt)
- **LLM Wiki:** [wiki/index.md](wiki/index.md) · [Hermes × DeepSeek Synthesis](wiki/concepts/hermes-deepseek-harness-synthesis.md) · [wiki/log.md](wiki/log.md) · [Honest 4-Axis Evaluation](wiki/audits/honest-4-axis-evaluation.md)
- **Benchmarks & ADRs:** [RTX 5070 Ti Report](docs/benchmarks/rtx-5070-ti-phase0-report.md) · [ADR Index (0001–0027)](docs/adr/README.md) · [Emergency Kill Switch Runbook](docs/runbooks/emergency-kill-switch.md)
