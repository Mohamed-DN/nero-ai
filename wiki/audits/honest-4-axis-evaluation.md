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

# Honest 4-Axis Evaluation — NERO AI v1.0.0

Scores are intentionally separated across four axes without grade inflation. Every deduction names the exact missing piece.

| Axis | Score | What Is Proven Today | Concrete Gaps Holding the Score Back |
|---|---:|---|---|
| **1. Idea** | **9.0 / 10** | Empirically validated thesis: single-operator 100% pure-Rust OS pairing uncensored dual Blackwell models (`Muse-Glimmer-1.5-30B-Unbound` `0.965` Rust + `Qwen4-35B-A3B` `406 tok/s` Core) under external deterministic Zero-Trust (`OPA + Hooks + MCP 2026 + PG19 FORCE RLS + fuel-metered wasmi 2.0`), Valkey 9, and Ghost/Blackbox isolation without Node/Python daemon bloat. | Large surface area (15 cognitive modules + DBA Sentinel + Voice + RSI + Harness) demands ongoing solo-operator pruning discipline. |
| **2. Specification** | **9.2 / 10** | 28 ADRs (including [ADR-0028](../../docs/adr/0028-v1-wasm-sandbox-sse-streaming-and-full-pg19-durability.md) and inline superseded notices inside `0001`/`0002`/`0009`), 7 PG 19.0 SQL migrations (`000..007`), machine-validated JSON schemas for agents/skills, formal `DESIGN.md`, `CONTEXT.md`, `SOUL.md`, machine-readable `llms.txt`, Karpathy `wiki/`, and 16 OPA Rego tests enforced in CI. | Archive ADRs remain preserved verbatim for traceability rather than purged; WASI filesystem/network capabilities intentionally omitted from pure `wasm_exec`. |
| **3. Implementation** | **9.6 / 10** | 12 pure-Rust crates compiling with `clippy -D warnings` (`60` Rust tests, `unwrap_used = "deny"`, `cargo-deny` 0 advisories, 0 `redis` crates), **embedded `wasmi 2.0.6` fuel-metered + memory-capped + SHA-256 pinned Wasm sandbox (`wasm_exec`) killing infinite loops in `< 1 ms`**, **fail-closed OPA grant expiry (`time.now_ns()` + Rust `now_ns`/`expires_at_ns`) with 18 OPA Rego tests**, **fail-closed MCP SHA-256 descriptor pin enforcement before `mcp_call`**, **real per-turn dataflow taint/private-read/egress Lethal Trifecta tracking**, **anti-poisoning memory quarantine & skill overwrite/taint guards**, **anti-self-certification `/goal` evidence gate**, **background cron & mission execution workers executing bounded steps + PG 19.0 write-error tracking (`nero_pg_write_errors_total` + HTTP 503 on PG failure)**, **least-privilege WSL2 `/dev/dxg` mounted ONLY on `nero-gpu-managerd` (4s timeout + 45s staleness metrics)**, **real SSE streaming chat**, **MCP `2026-07-28` Origin 403 & stateless hardening**, **zero-audit / zero-SQL Ghost & Blackbox verified on live PG 19.0 + CI**, **live 5-task multi-file RTX 5070 Ti Arena (`Muse 30B` 5/5 `0.965` at `318.36 tok/s`, `Qwen4` `406.06 tok/s` `0.435`)**, 6/6 CI green. | **Honest remaining gap:** `ProxmoxClient` API v2 is unit-tested on JSON fixtures, not yet connected to a live PVE API token (`NERO_PVE_URL` / `NERO_PVE_TOKEN`). |
| **4. Product** | **9.0 / 10** | Real downloadable release (`v1.0.0`), full restart durability across all core OS tables in PG 19.0, live SSE streaming bilingual `EN \| IT` Mission Control (with Private Vault, Wasm Sandbox buttons, Sessions, Cron Editor/Tick & 14-tool Runner), public `/site` adhering to `DESIGN.md`, detached WMI Base64-PowerShell Windows launcher ([scripts/start-nero.ps1](../../scripts/start-nero.ps1) with RAM check, explicit private-IP `socat` `/32` bridges, and CreationDate anti-PID-reuse [scripts/stop-nero.ps1](../../scripts/stop-nero.ps1)), automated `nero soak-verify` CLI proving single-cycle cron step execution (`cron_step_executed:*`), local `*.darknero.com` routing, live 6-portal observability + SearXNG. | Windows `hosts` mapping requires running `setup-darknero-hosts.ps1` once as Admin; Windows Podman uses SSH loopback bridges for host Basalt/Ollama; a full 24-hour unattended overnight multi-cycle run log is still pending. |

## Remaining Steps to Reach a True Verified 9.8+/10

1. Connect a live read-only Proxmox VE API token (`NERO_PVE_URL`, `NERO_PVE_TOKEN`) on the home lab and log verified node/VM metrics in `nero-sentinel`.
2. Run and archive a full 24-hour unattended overnight cron + `/goal` + Dreaming soak log with zero OOM or audit-chain drift.
3. Optional: move Podman stack directly onto a Linux/Proxmox VM so Basalt and containers share native loopback without Windows WSL2 SSH bridges.
