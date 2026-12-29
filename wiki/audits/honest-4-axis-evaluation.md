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

# Honest 4-Axis Evaluation — NERO AI v0.9.0

Scores are intentionally separated across four axes without grade inflation. Every deduction names the exact missing piece.

| Axis | Score | What Is Proven Today | Concrete Gaps Holding the Score Back |
|---|---:|---|---|
| **1. Idea** | **8.7 / 10** | Clear differentiation: single-operator 100% pure-Rust OS combining uncensored local Blackwell models, external deterministic Zero-Trust (`OPA + Hooks + MCP Pinning + PG19 FORCE RLS`), Valkey 9, Ghost/Blackbox isolation, and the 7 best harness patterns from `Hermes`, `DeepSeek dsh`, and `best-of-agent-harnesses` without Node/Python daemon bloat. | Broad ambition (15 cognitive modules + DBA Sentinel + Voice + RSI + Harness) still risks maintenance drag for a solo operator if unessential layers grow. |
| **2. Specification** | **8.2 / 10** | 27 ADRs, 15 blueprints, machine-validated JSON schemas for agents/skills, formal `DESIGN.md`, `CONTEXT.md` glossary, `SOUL.md`, machine-readable `llms.txt`, Karpathy `wiki/` (including Hermes/DeepSeek synthesis & private dispatch matrix), and 16 OPA Rego tests enforced in CI. | Several earlier ADRs (`0001–0020`) still describe Python/Temporal/PG18 phase plans that evolved into the pure-Rust PG19 architecture; full historical ADR pruning is still pending. |
| **3. Implementation** | **8.6 / 10** | 12 pure-Rust crates compiling with `clippy -D warnings` (`unwrap_used = "deny"`, `cargo-deny` 0 advisories, 0 `redis` crates), **real PostgreSQL 19.0 write-through & restart hydration (`PgStore` via `tokio-postgres` + `FORCE RLS` on `memory.items`, `tasks.missions`, `goals.items`, `security.audit_events`)**, **zero-audit / zero-SQL Ghost & Blackbox isolation verified on live PG 19.0 + CI**, real ReAct tool loop with **12 tools** (adding `skill_create` with Ghost/Blackbox hook block), **3-tier KV-cacheable `PromptCompiler` (`SOUL.md`, `stable_prefix_sha256`)**, DeepSeek `reasoning_content` + `reasoning_effort`, **parallel read-only tool fan-out (`JoinSet`) + runaway duplicate-call guard**, **append-only session fork/compact/ShareGPT export**, **native cron scheduler**, `GET /llms.txt`, local-only `*.darknero.com` Caddy proxy, live Basalt STQ (`261.9` / `441.8 tok/s`), live Qwen3-TTS + Faster Whisper, live Phoenix + Qdrant + VM + Grafana, 6/6 CI green. | **Honest gaps:** (1) Full headless browser automation (Playwright) is not embedded in the Rust container (only `web_search` + `web_fetch`); (2) Session logs, `/goal` checkpoints, and schedules stay in RAM until migrated into PG 19.0 tables (memories/missions/goals/audit now persist in PG 19.0); (3) Cron scheduler evaluates manual/on-demand runs rather than a background cron tick loop yet; (4) `ProxmoxClient` API v2 is unit-tested on JSON fixtures, not verified on a live PVE host; (5) `wasmtime` WASI runbook execution is spec-only; (6) Rust Arena benchmarks 3 single-file tasks, not multi-file PRs yet. |
| **4. Product** | **7.7 / 10** | Real downloadable release (`v0.9.0`), state surviving `nero-apid` restarts via PG 19.0, bilingual `EN \| IT` Mission Control workbench with Private Vault (Ghost/Blackbox), Reasoning Effort selector, Sessions (Fork/Compact/ShareGPT), Cron Scheduler, 12-tool Live Runner, `*.darknero.com` local routing, public site adhering to `DESIGN.md`, live 6-portal observability + private SearXNG search. | Windows `hosts` mapping requires running `setup-darknero-hosts.ps1` once in Admin PowerShell; Windows Podman still uses SSH loopback bridges for Basalt/Ollama; no multi-day autonomous overnight run log verified yet; Qwen3-TTS runs on CPU unless Basalt pauses for CUDA handoff. |

## Priority Order to Reach 9/10 Across All Four Axes

1. Persist append-only session logs (`SessionLogStore`), `/goal` checkpoints, and cron tick history into PostgreSQL 19.0 + enable background cron tick worker.
2. Add a 5-task multi-file repository benchmark to `nero-rust-arena` and run it against `Muse 30B Unbound` vs `Qwen4 35B`.
3. Connect live Proxmox VE read-only API token (`NERO_PVE_URL`, `NERO_PVE_TOKEN`) and verify real VM telemetry.
4. Package a single Windows PowerShell launcher that starts Basalt, tunnels, Podman core + observability, and NERO Voice cleanly with graceful shutdown.
