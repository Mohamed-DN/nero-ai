---
updated: 2026-12-29
sources:
  - crates/nero-control-plane/src/lib.rs
  - crates/nero-control-plane/src/pg_store.rs
  - crates/nero-contracts/src/lib.rs
  - crates/nero-tool-gateway/src/lib.rs
  - crates/nero-harness/src/mcp_bridge.rs
  - .github/workflows/ci.yml
  - HANDOVER.md
status: verified-in-memory-and-pg19-live
---

# Private tool dispatch & PG 19.0 Zero-Write Verification (v0.8.1)

The [control-plane test](../../crates/nero-control-plane/src/lib.rs) calls `harness_execute_tool` across all four Ghost and Blackbox cases plus a `Standard` positive control. Reproduce with `cargo test --locked -p nero-control-plane --lib private_tool_calls`.

| [Mode](../../crates/nero-contracts/src/lib.rs) | Search | Write | Hook Counters & History | Gateway Policy Audit | PG 19.0 SQL Writes |
|---|---|---|---|---|---|
| Ghost (`secret_readonly`) | Allowed (`E0382` hit) | Denied | Unchanged (`0`) | **Unchanged (`0`)** | **Unchanged (`0`)** |
| Blackbox (`detached`) | Denied | Denied | Unchanged (`0`) | **Unchanged (`0`)** | **Unchanged (`0`)** |
| Standard (positive control) | Allowed | Allowed | Incremented (`+1`) | Incremented (`+1`) | Incremented (`+1`) |

## What Changed After Peer Review (`#319` / `#321` / `1e93d76`)

1. **Closed the Ghost `+1` policy audit & Valkey publish leak:** [ToolGateway::evaluate_with_audit](../../crates/nero-tool-gateway/src/lib.rs) keeps 100% of Zero-Trust checks active (Kill-Switch, OPA v1, Persistent Grants, MCP SHA-256 Pinning, CaMeL, R5 Lock) while suppressing audit-chain append and Valkey Stream `XADD` when `memory_mode` is `secret_readonly` or `detached`.
2. **Closed `P0` PostgreSQL 19.0 persistence:** [PgStore](../../crates/nero-control-plane/src/pg_store.rs) hydrates `memory.items`, `tasks.missions`, and `goals.items` on boot under `FORCE RLS` (`SET LOCAL app.allowed_scopes`) and persists `Standard`-mode writes plus `security.audit_events`. Both live workstation tests and CI `e2e-rust-live` (on `pgvector/pgvector:pg19`) assert zero SQL row changes during Ghost/Blackbox calls and positive increments during `Standard` calls.
3. **Remaining scope note:** Remote OTLP exporter network traffic and `ModelRouter` cache behavior are guarded separately (`no_cache: true`, `emit_openinference_span` skipped when `!allows_memory_write()`).
