---
updated: 2026-12-29
sources:
  - crates/nero-control-plane/src/lib.rs
  - crates/nero-contracts/src/lib.rs
  - crates/nero-tool-gateway/src/lib.rs
  - HANDOVER.md
status: verified-in-memory
---

# Private tool dispatch

The [control-plane test](../../crates/nero-control-plane/src/lib.rs) calls the tool handler with synthetic inputs on a fresh instance. Reproduce with `cargo test --locked -p nero-control-plane --lib private_tool_calls`.

| [Mode](../../crates/nero-contracts/src/lib.rs) | Search | Write |
|---|---|---|
| Ghost | Allowed | Denied |
| Blackbox | Denied | Denied |

The test checks item count, hook history length and both hook counters after each call. A standard-mode search increases history and the fired counter. Ghost returns an E0382 result without changing those counters. The [gateway](../../crates/nero-tool-gateway/src/lib.rs) records one in-memory policy decision for that permitted search. All three calls denied by the pre-hook leave the audit count unchanged.

This contradicts a blanket zero-trace claim for Ghost. The test characterizes current behavior. It does not require future designs to retain identifiable policy data. The gateway also has an optional Valkey publishing path. This test ran without external exporters. The [persistence backlog](../../HANDOVER.md) still requires SQL write checks. Run those checks against populated PostgreSQL with an isolated test role and a positive standard-mode control. Check exporter traffic and model cache behavior separately before making end-to-end privacy claims.
