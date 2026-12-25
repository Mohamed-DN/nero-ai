# 03 — Durable Orchestration, Multi-Agent Intelligence & NERO Rust Engineer

## 1. Durable Execution Core: Temporal + LangGraph (`temporalio-langgraph`)

- **Temporal** is the single source of truth for execution state across hours, days, or months ([ADR-0001](../adr/0001-temporal-single-source-of-truth.md)): retries, heartbeats, zero-compute HITL Signals, Schedules, and CPU/GPU Task Queue routing (`cpu`, `sandbox`, `gpu-interactive`, `gpu-general`, `gpu-coder`).
- **LangGraph** handles structured reasoning inside each phase via `temporalio-langgraph` (GA October 30, 2026) with **no separate production checkpointer** ([ADR-0002](../adr/0002-langgraph-inside-temporal.md)).
- **Hierarchical Child Workflows + `continue_as_new`** keep individual workflow histories well below Temporal's 50k-event / 50 MB ceiling.
- **Idempotency + Reconciliation:** Every mutating external call carries a deterministic `idempotency_key` enforced in Rust `nero-tool-gateway` and checks live World Model state before retrying.

---

## 2. Six Multi-Agent Collaboration Patterns

| Pattern | When Selected | Mechanism |
|---|---|---|
| **1. Hierarchical Supervisor-Worker** | End-to-end engineering, research, or ops missions | `NERO Core` compiles a dynamic task DAG and delegates via **A2A** |
| **2. Dynamic Specialist Spawning** | Niche deep tasks (e.g., Tokio lock-free backpressure, Oracle 23ai tuning, eBPF diagnostics) | `AgentSpawner` creates a temporary specialist agent with derived scope, TTL, and success criteria |
| **3. Blackboard Architecture** | Cross-specialist investigation where evidence arrives asynchronously | Typed `MissionBlackboard` storing hypotheses, verified evidence, compiler outputs, and artifacts |
| **4. Parallel Exploration & Research** | Multi-repo / paper / crate comparison | Fan-out CPU/network workers while `nero-gpu-manager` multiplexes GPU inference cleanly |
| **5. Bounded Agent Debate** | High-stakes architectural or debugging disagreements | *Proposer* vs *Skeptic* capped at **max 2 rounds**, settled by deterministic benchmarks or tests |
| **6. Independent Verification** | Every code, skill, prompt, or infrastructure change | `NERO Guardian` runs deterministic gates FIRST, followed by independent semantic critique |

### Hard Anti-Runaway Spawning Invariants ([ADR-0016](../adr/0016-multi-agent-a2a-blackboard-and-bounded-spawning.md))
- `max_spawn_depth <= 2`
- `max_active_ephemeral_per_mission <= 6`
- **Privilege monotonicity:** A spawned child can ONLY receive a strict subset of its parent's tools, memory scopes, autonomy ceiling, and remaining budget.
- Mandatory finite `ttl_seconds` and explicit `success_criteria`.

---

## 3. NERO Rust Engineer & Autonomous Rust Development Loop

`nero-rust-engineer` (`agents/rust-engineer/agent.yaml`) is a dedicated Rust engineering specialist powered by:
- **Primary Model Profile:** `coder` (`Muse Glimmer 1.5 30B Unbound` STQ/EXL3, benchmarked against `Qwen4-35B-A3B Uncensored STQ`, `Qwen3.8-27B`, and `Qwen3-Coder-Next` in **NERO Rust Arena**).
- **Execution Harness:** OpenHands Software Agent SDK inside an isolated `VLAN sandbox` with full Rust toolchain + **`rust-analyzer`** (LSP diagnostics, type inference, trait impl lookup) + local `docs.rs` / `cargo doc` access so APIs are never hallucinated.

### 11-Stage Autonomous Rust Development Loop (`packages/nero_agents/rust_engineer.py`)

```mermaid
flowchart LR
    U["1. Understand"] --> R["2. Research<br/>(docs.rs, cargo doc, Rust KB)"]
    R --> P["3. Plan<br/>(Traits, Lifetimes, Crates)"]
    P --> I["4. Implement"]
    I --> C["5. Compile<br/>(cargo fmt / check / clippy -D warnings)"]
    C -->|"rustc diagnostics"| D["7. Diagnose<br/>(Structured Error Code E0xxx)"]
    D --> F["8. Fix"] --> C
    C -->|"Clean compile"| T["6. Test<br/>(nextest, proptest, miri, audit, deny)"]
    T -->|"Test failure"| D
    T -->|"All green"| B["9. Benchmark<br/>(Criterion vs baseline)"]
    B --> RV["10. Review<br/>(NERO Guardian + Anti-Cheat)"]
    RV --> L["11. Learn<br/>(Rust KB & Procedural Skill)"]
```

### Mandatory Verification Pipeline & Anti-Cheat Enforcement
Every autonomous Rust iteration enforces:
```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace          # or cargo nextest run --workspace
cargo audit
cargo deny check
```
Plus component-appropriate checks: **Miri** (unsafe/UB checks), **Proptest** (property invariants), **Loom** (concurrency permutations), **Criterion.rs** (performance regression), **cargo-mutants** (mutation score), **cargo-llvm-cov** (coverage), **cargo-fuzz** (parsers/gateways), and **cargo-semver-checks** (public crate APIs).

**Anti-Cheat Invariant (implemented and tested in `packages/nero_agents/rust_engineer.py`):**
The autonomous loop inspects the Git diff before accepting any "green" result and **automatically rejects** attempts to:
- delete or comment out existing `#[test]` / `#[tokio::test]` functions or add `#[ignore]`;
- inject `#[allow(warnings)]`, `#[allow(clippy::all)]`, or `#![allow(...)]` to silence compiler/lint errors;
- lower assertion strictness or remove `cargo-deny` / `cargo-audit` rules;
- loop unproductively (stagnation detector halts after repeated identical `rustc` error codes and triggers research/escalation).
