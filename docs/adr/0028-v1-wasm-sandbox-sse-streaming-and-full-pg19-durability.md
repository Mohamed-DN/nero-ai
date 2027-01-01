# ADR-0028: NERO AI v1.0.0 — Embedded Fuel-Metered WebAssembly Sandbox (`wasmi 2.0`), SSE Streaming, MCP 2026-07-28 Hardening & Full PG 19.0 Durability

- **Status:** Accepted (`v1.0.0`)
- **Date:** 2026-12-29
- **Supersedes / Completes:** Wasm execution gap in [ADR-0025](0025-v5-sentinel-engine-wasm-sandbox-and-ast-sql-guard.md) and RAM-only runtime state gap in [ADR-0026](0026-v6-basalt-blackwell-harness-hooks-and-voice.md)

## Context
By `v0.10.0`, NERO AI ran 12 pure-Rust crates with full PostgreSQL 19.0 durability (`memory.items` FORCE RLS, `tasks.missions`, `goals.items`, `tasks.harness_sessions`, `tasks.goal_runs`, `tasks.scheduled_jobs`, `security.audit_events`), a 30s background Tokio cron worker, and a 5-task multi-file Rust Arena. Four concrete engineering gaps still held back a production `v1.0.0` release:
1. ADR-0025's sandboxed WebAssembly executor remained spec-only.
2. Control-plane chat returned buffered JSON only (no Server-Sent Events streaming).
3. `nero-apid`'s built-in `POST /mcp` needed the same MCP `2026-07-28` DNS-rebinding `Origin` (HTTP 403) and stateless `Mcp-Session-Id` (HTTP 400) hardening enforced on `nero-tool-gatewayd`.
4. Interactive browser automation lacked an explicit opt-in Playwright MCP Compose profile, and autonomous background cron execution lacked an automated CLI soak verifier (`nero soak-verify`).

## Decision
1. **Embed `wasmi 2.0` + `wat` directly in `crates/nero-harness/src/wasm_sandbox.rs`:**
   - Pure-Rust deterministic interpreter (zero LLVM/Cranelift bloat, Apache-2.0/MIT).
   - Empty `Linker` (zero host FS, network, env, or clock capabilities).
   - Mandatory `Config::consume_fuel(true)` (`<= 500_000` instructions) killing infinite loops via `OutOfFuel` trap in `< 1 ms`, plus `StoreLimitsBuilder` linear memory cap (`<= 1 MiB`) and pre-instantiation SHA-256 digest pin verification.
   - Exposed as the **14th real built-in tool `wasm_exec`** and `POST /api/v1/harness/wasm/run`.
2. **Add native Axum SSE streaming (`POST /api/v1/chat/stream`):**
   - Streams `status`, `meta` (`stable_prefix_sha256`), `tool_trace`, `delta`, and `done` events while preserving exact Ghost (`secret_readonly`) & Blackbox (`detached`) zero-write headers and `Cache-Control: no-store`.
3. **Harden `nero-apid POST /mcp` to MCP `2026-07-28`:**
   - Reject non-local `Origin` headers with HTTP `403 Forbidden` (allowing only `localhost`, `127.0.0.1`, `[::1]`, `*.nero.localhost`).
   - Reject legacy `Mcp-Session-Id` headers with HTTP `400 Bad Request`.
4. **Ship opt-in `infrastructure/podman/podman-compose.browser.yml` (`mcr.microsoft.com/playwright/mcp:latest` over Streamable HTTP on `127.0.0.1:8931`) and `nero soak-verify --live-cron-tick` in `crates/nero-cli`.**

## Consequences
- **Pros:** Closes the last spec-only execution gap in Rust with <2 MB binary overhead, adds live streaming UX, hardens MCP against browser DNS rebinding, and proves autonomous cron firing + zero-SQL Ghost/Blackbox invariants automatically.
- **Cons:** Pure-sandbox `wasm_exec` intentionally omits host I/O (WASI filesystem/network); network or file actions continue going through Zero-Trust `ToolGateway` + OPA v1 tools.
