# ADR-0004: Action × Risk Class × Taint × Grant Authorization via OPA

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
Static per-agent permission labels fail against indirect prompt injection, parameter abuse, and sensitive data exfiltration (*Lethal Trifecta*), while coarse manual gates cripple autonomy.

## Decision
- Route every tool invocation through Rust **`nero-tool-gateway` (PEP)** querying **OPA v1 (PDP)** fail-closed (`default decision := "deny"`).
- Evaluate decisions over: `system.kill_switch`, `action.risk_class (R0–R5)`, `agent.autonomy (L0–L4)`, `grants` (Persistent Granular Grants), `target.environment/project/classification`, `run.tainted`, `run.read_private_data`, `action.egress`, and budget/spawn invariants.
- Permanently deny `R5` (governance/policy/secrets/held-out evals) and the `Lethal Trifecta` (`read_private_data && tainted && egress`) for all agents.

## Consequences
- **Pros:** Deterministic, unit-tested (`opa test`), model-independent enforcement with full auditability.
- **Cons:** Every new tool must declare its `risk_class`, `egress` flag, and JSON Schema before registration.
