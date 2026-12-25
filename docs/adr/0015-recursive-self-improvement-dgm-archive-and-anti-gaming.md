# ADR-0015: 11-Stage Recursive Self-Improvement with DGM Archive & Anti-Eval-Gaming

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
Naive linear self-modification loops without versioned branching or independent evaluators degrade via local optima, prompt drift, or test tampering (*Goodhart's Law*).

## Decision
- Implement the 11-stage RSI loop (`Observe → Reflect → Diagnose → Research → Hypothesize → Experiment → Evaluate → Improve → Deploy → Monitor → Repeat`) backed by a **Darwin Gödel Machine (arXiv:2505.22954)** evolutionary archive (`evolution.archive_nodes`) and reflective optimization (**GEPA**, ICLR 2026 / **DSPy**).
- Guard every evaluation against gaming via: (1) read-only held-out suites, (2) SHA-256 digest verification before execution, (3) 100% case-coverage check (no cherry-picking), and (4) Shadow/Canary monitoring with automatic rollback.
- Distinguish software/prompt/skill evolution (effective locally on all models) from weight updates (local Unsloth QLoRA ≤14B / GRPO ≤8B on RTX 5070 Ti; 30B+ requires external multi-GPU compute).

## Consequences
- **Pros:** Cumulative, verifiable, reversible self-improvement without runaway drift.
- **Cons:** Requires maintaining fresh, representative held-out test cases over time.
