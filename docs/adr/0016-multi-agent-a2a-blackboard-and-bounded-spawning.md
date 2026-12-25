# ADR-0016: East-West A2A, Blackboard & Bounded Dynamic Specialist Spawning

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
Complex missions benefit from spawning specialized temporary agents (e.g., an async Rust debugger or PostgreSQL lock analyst) and sharing intermediate findings, yet unconstrained multi-agent spawning triggers runaway recursion, token burn, and privilege escalation.

## Decision
- Adopt **A2A (Agent2Agent, AAIF)** Agent Cards for East-West agent delegation alongside **MCP** for North-South tool execution.
- Provide a typed **Mission Blackboard** for asynchronous evidence sharing.
- Support **Dynamic Specialist Spawning** subject to 5 enforced runtime + OPA invariants:
  1. `max_spawn_depth <= 2`;
  2. `max_active_ephemeral_per_mission <= 6`;
  3. **Privilege monotonicity** (`child tools/scopes/autonomy/budget ⊆ parent`);
  4. Finite `ttl_seconds` and explicit `success_criteria`;
  5. `max_debate_rounds <= 2` in structured Agent Debate.

## Consequences
- **Pros:** High multi-agent adaptability with mathematical bounds against recursion and escalation.
- **Cons:** Specialists requiring tools outside their parent's grant must escalate delegation through `NERO Core`.
