---
updated: 2026-12-29
sources:
  - Cargo.toml
  - .github/workflows/ci.yml
  - evaluations/rust/results/rtx-5070-ti-phase0-live.json
  - crates/nero-control-plane/src/lib.rs
  - crates/nero-control-plane/src/pg_store.rs
  - crates/nero-harness/src/agent_loop.rs
  - services/nero-voice/server.py
status: honest-baseline
---

# Honest 4-Axis Evaluation — NERO AI v0.10.0

Scores are intentionally separated across four axes without grade inflation. Every deduction names the exact missing piece.

| Axis | Score | What Is Proven Today | Concrete Gaps Holding the Score Back |
|---|---:|---|---|
| **1. Idea** | **8.7 / 10** | Clear differentiation: single-operator 100% pure-Rust OS combining uncensored local Blackwell models, external deterministic Zero-Trust (`OPA + Hooks + MCP Pinning + PG19 FORCE RLS`), Valkey 9, Ghost/Blackbox isolation, and the 7 best harness patterns from `Hermes`, `DeepSeek dsh`, and `best-of-agent-harnesses` without Node/Python daemon bloat. | Broad ambition (15 cognitive modules + DBA Sentinel + Voice + RSI + Harness) still risks maintenance drag for a solo operator if unessential layers grow. |
| **2. Specification** | **8.6 / 10** | 27 ADRs (legacy Python/PG18 ADRs `0001`, `0002`, `0009`, `0017` now explicitly marked superseded in `docs/adr/README.md`), 7 PG 19.0 SQL migrations (`000..007`), machine-validated JSON schemas for agents/skills, formal `DESIGN.md`, `CONTEXT.md` glossary, `SOUL.md`, machine-readable `llms.txt`, Karpathy `wiki/`, and 16 OPA Rego tests enforced in CI. | Individual historical ADR body files are kept verbatim as archive history rather than rewritten. |
| **3. Implementation** | **9.0 / 10** | 12 pure-Rust crates compiling with `clippy -D warnings` (`unwrap_used = "deny"`, `cargo-deny` 0 advisories, 0 `redis` crates), **full PostgreSQL 19.0 write-through & restart hydration (`PgStore` on `memory.items` FORCE RLS, `tasks.missions`, `goals.items`, `tasks.harness_sessions`, `tasks.goal_runs`, `tasks.scheduled_jobs`, `security.audit_events`)**, **zero-audit / zero-SQL Ghost & Blackbox isolation verified on live PG 19.0 + CI** (including DB-level `CHECK (memory_mode = 'standard')`), **13 real tools** (adding Hermes `session_search` + `skill_create`), **3-tier KV `PromptCompiler` (`SOUL.md`)**, DeepSeek `reasoning_content` + `reasoning_effort`, **parallel `JoinSet` fan-out + runaway guard**, **background 30s 5-field UTC Cron Worker**, **5-task multi-file NERO Rust Arena**, `GET /llms.txt`, local-only `*.darknero.com` proxy, live Basalt STQ (`261.9` / `441.8 tok/s`), live Qwen3-TTS + Faster Whisper, live Phoenix + Qdrant + VM + Grafana, 6/6 CI green. | **Honest remaining gaps:** (1) Headless Playwright browser automation is optional external MCP, not embedded in Rust OCI; (2) `ProxmoxClient` API v2 is unit-tested on JSON fixtures, not yet connected to a live PVE host; (3) `wasmtime` WASI runbook execution is spec-only; (4) Live 5-task multi-file Rust Arena JSON run against Muse 30B vs Qwen4 on RTX 5070 Ti pending next GPU benchmark sweep. |
| **4. Product** | **8.2 / 10** | Real downloadable release (`v0.10.0`), full restart durability across all core OS tables in PG 19.0, one-click Windows launcher ([scripts/start-nero.ps1](../../scripts/start-nero.ps1) with host RAM health check + graceful [scripts/stop-nero.ps1](../../scripts/stop-nero.ps1)), bilingual `EN \| IT` Mission Control with Private Vault, Reasoning Effort, Sessions, Cron Editor/Tick & 13-tool Runner, `*.darknero.com` local routing, public `/site` adhering to `DESIGN.md`, live 6-portal observability + SearXNG. | Windows `hosts` mapping requires running `setup-darknero-hosts.ps1` once in Admin PowerShell; Windows Podman still uses SSH loopback bridges for Basalt/Ollama; no multi-day autonomous overnight run log verified yet; Qwen3-TTS runs on CPU unless Basalt pauses for CUDA handoff. |

## Priority Order to Reach 9.5/10 Across All Four Axes

1. Run the new 5-task multi-file `nero-rust-arena --mode openai` benchmark live against `Muse 30B Unbound` vs `Qwen4 35B-A3B` on RTX 5070 Ti and commit the raw JSON scorecard.
2. Connect live Proxmox VE read-only API token (`NERO_PVE_URL`, `NERO_PVE_TOKEN`) and verify live VM/LXC telemetry in `nero-sentinel`.
3. Add an optional Playwright MCP sidecar profile in `podman-compose` pinned by SHA-256 in `ToolGateway` for interactive browser automation.
4. Execute and log a real 24-hour unattended cron + `/goal` + Dreaming soak run with zero OOM or audit-chain drift.
