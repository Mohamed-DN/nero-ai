---
updated: 2026-12-29
sources:
  - crates/nero-harness/src/hooks.rs
  - crates/nero-harness/src/goal_loop.rs
  - crates/nero-tool-gateway/src/lib.rs
  - policies/tools.rego
  - database/migrations/004_grants_pins_audit_hardening.sql
status: verified-in-ci-and-podman
---

# Zero-Trust Harness, Hooks & PG19 Security

NERO separates model freedom from execution control. Uncensored and unbound weights (`Muse Unbound`, `Qwen4 Uncensored`, `Qwen3 Abliterated`) reason without refusal filters, while deterministic Rust and OPA gates inspect every side effect.

## Enforcement Layers

1. **Lifecycle Hooks (`crates/nero-harness/src/hooks.rs`):** 7 deterministic hook points (`SessionStart`, `PreToolUse`, `PostToolUse`, `OnError`, `PreCompact`, `Stop`, `SubagentStop`). Built-in rules block stacked/destructive SQL via lexical AST parsing, block edits under `governance.*`, scrub secrets (`ghp_*`, `sk-*`, bearer tokens) from tool output, and block premature `/goal` completion (`block_stop`) until every acceptance criterion passes.
2. **Tool Gateway & OPA v1 (`crates/nero-tool-gateway`, `policies/tools.rego`):** Evaluates `Action × RiskClass (R0–R5) × Taint × PersistentGrant` against live OPA v1.23.3 (16 unit tests passing). Enforces MCP 2026-07-28 SHA-256 tool schema pinning to block rug-pull mutations and denies SSRF to `169.254.169.254` / RFC1918 ranges.
3. **Valkey 9 Hot State (Zero Redis):** Stores active grants with per-field `HEXPIRE` TTL and instant `HDEL` revocation. `deny.toml` bans all `redis` crates.
4. **PostgreSQL 19.0 + `FORCE RLS`:** Verified live on `docker.io/pgvector/pgvector:pg19` (`PostgreSQL 19.0`, `pgvector 1.0.0`). Even if an attacker runs `SET LOCAL app.bypass_rls = 'true'` as `nero_runtime`, private agent memory rows return `0` leaked rows.

## Known Gaps

- **In-memory control plane state:** Missions, `/goal` checkpoints, and memory seeded at startup inside `nero-apid` still live in RAM; full SQLx write-through to PG19 tables is not wired yet.
- **WASI sandbox runner:** `nero-sentinel` verifies SHA-256 digests of runbooks, but actual `wasmtime` WASI Preview 2 execution is designed (ADR-0025), not embedded in the binary yet.

Related: [Honest 4-Axis Audit](../audits/honest-4-axis-evaluation.md) · [Blackwell STQ Inference](blackwell-stq-inference.md)
