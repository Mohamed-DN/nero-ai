---
updated: 2026-12-29
sources:
  - Cargo.toml
  - .github/workflows/ci.yml
  - evaluations/rust/results/rtx-5070-ti-phase0-live.json
  - crates/nero-control-plane/src/lib.rs
  - services/nero-voice/server.py
status: honest-baseline
---

# Honest 4-Axis Evaluation — NERO AI v0.8.0

Scores are intentionally separated across four axes without grade inflation. Every deduction names the exact missing piece.

| Axis | Score | What Is Proven Today | Concrete Gaps Holding the Score Back |
|---|---:|---|---|
| **1. Idea** | **8.5 / 10** | Clear differentiation: single-operator 100% Rust OS, uncensored local Blackwell models paired with deterministic external Zero-Trust governance (`OPA + Hooks + MCP Pinning + PG19 FORCE RLS`), Valkey 9 over Redis, real 4-portal observability. | Broad ambition (15 cognitive modules + DBA Sentinel + Voice + RSI) risks maintenance drag for a solo operator if unessential layers grow. |
| **2. Specification** | **8.0 / 10** | 27 ADRs, 15 blueprints, machine-validated JSON schemas for agents/skills, formal `DESIGN.md`, `CONTEXT.md` glossary, Karpathy `wiki/`, and 16 OPA Rego tests enforced in CI. | Several earlier ADRs (0001–0020) still describe Python/Temporal/PG18 phase plans that evolved into the Rust-first PG19 architecture; full historical ADR pruning is still pending. |
| **3. Implementation** | **8.0 / 10** | 12 Rust crates compiling with `clippy -D warnings` (53+ tests, `cargo-deny` 0 advisories, 0 `redis` crates), **real ReAct tool-calling loop with 11 real tools** (`SearXNG web_search`, `rustls-tls` Anti-SSRF `web_fetch`, live MCP JSON-RPC 2.0 `/mcp`, disk-backed `SkillCatalog`, 9 Lifecycle Hooks), **verified Ghost (read-only) & Blackbox (detached) memory isolation**, local-only `*.darknero.com` Caddy proxy, live PG19.0 + `pgvector 1.0.0` RLS exploit tests, live Basalt STQ (`261.9` / `441.8 tok/s`), live Qwen3-TTS + Faster Whisper, live Phoenix + Qdrant + VM + Grafana, 6/6 CI green. | **Honest gaps:** (1) `nero-apid` still keeps runtime missions, `/goal` checkpoints, and memory in RAM rather than writing through SQLx to PG19 tables; (2) full headless browser automation (Playwright) is not embedded in the Rust container (only `web_search` + `web_fetch`); (3) Temporal + OpenHands + LiveKit remain optional external adapters; (4) `ProxmoxClient` API v2 is unit-tested on JSON fixtures, not verified on live `192.168.1.150`; (5) `wasmtime` WASI runbook execution is spec-only; (6) Rust Arena benchmarks 3 single-file tasks, not multi-file PRs yet. |
| **4. Product** | **7.2 / 10** | Real downloadable release (`v0.8.0`), bilingual EN/IT Mission Control workbench with Private Vault (Ghost/Blackbox), Live Tool Runner & `*.darknero.com` local routing, public site adhering to `DESIGN.md`, live 6-portal observability + private SearXNG search. | Windows `hosts` mapping requires running `setup-darknero-hosts.ps1` once in Admin PowerShell; Windows Podman still uses SSH loopback bridges for Basalt/Ollama; no multi-day autonomous overnight run log verified yet; Qwen3-TTS runs on CPU unless Basalt pauses for CUDA handoff. |

## Priority Order to Reach 9/10 Across All Four Axes

1. Wire `sqlx` persistence from `nero-apid` directly into PostgreSQL 19 tables (`memory.items`, `tasks.goals`, `security.audit_events`) so restarts preserve state.
2. Add a 5-task multi-file repository benchmark to `nero-rust-arena` and run it against Muse 30B Unbound vs Qwen4 35B.
3. Connect live Proxmox VE read-only API token (`NERO_PVE_URL`, `NERO_PVE_TOKEN`) and verify real VM telemetry.
4. Package a single Windows PowerShell launcher that starts Basalt, tunnels, Podman core + observability, and NERO Voice cleanly with graceful shutdown.
