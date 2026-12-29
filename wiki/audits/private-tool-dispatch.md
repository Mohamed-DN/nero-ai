---
updated: 2026-12-29
sources:
  - crates/nero-control-plane/src/lib.rs
  - crates/nero-contracts/src/lib.rs
  - HANDOVER.md
status: verified-in-memory
---

# Private tool dispatch

The [control-plane test](../../crates/nero-control-plane/src/lib.rs) calls the tool handler with synthetic inputs on a fresh instance. Reproduce with `cargo test --locked -p nero-control-plane --lib private_tool_calls`.

| [Mode](../../crates/nero-contracts/src/lib.rs) | Search | Write |
|---|---|---|
| Ghost | Allowed | Denied |
| Blackbox | Denied | Denied |

After each call the test checks that item count, hook history length and telemetry sample count match the baseline. This measures the in-memory handler. The [persistence backlog](../../HANDOVER.md) still requires SQL write checks. Run those checks against populated PostgreSQL with an isolated test role and a positive standard-mode control. Check exporter traffic and model cache behavior separately before making end-to-end privacy claims.
