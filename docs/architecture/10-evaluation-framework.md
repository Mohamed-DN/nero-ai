# 10 — Quantitative & Tamper-Proof Evaluation Framework

> **Core Invariant:** No self-improvement, prompt change, skill promotion, or model swap is ever trusted solely on LLM self-judgment or agent-editable tests.

---

## 1. All 19 Core Metrics (+ 17 NERO Rust Arena Metrics)

Implemented in `packages/nero_evolution/evaluator.py` and backed by `evaluation.suites` / `evolution.evaluations` / `arena.runs`:

| Dimension | Metrics Tracked | Measurement Method |
|---|---|---|
| **Task & Code Quality** | `task_completion_rate`, `tool_calling_accuracy`, `coding_success_rate`, `reasoning_quality`, `long_horizon_task_success` | Deterministic oracles (exit codes, `cargo test`, `pytest`, JSON Schema validation) + independent rubric checks |
| **Memory & Context** | `memory_retrieval_precision`, `memory_consistency`, `context_efficiency`, `hallucination_rate` | Bi-temporal & contradiction benchmarks (LongMemEval/LoCoMo style), citation `[mem:<id>]` grounding checks |
| **Autonomy & Evolution** | `autonomous_recovery_rate`, `regression_rate`, `skill_acquisition_success`, `self_improvement_effectiveness` | Fault injection, DGM archive baseline deltas on unseen tasks |
| **Resource Efficiency** | `time_to_completion_ms`, `gpu_efficiency`, `token_efficiency`, `cost_per_successful_task` | OTel spans + Rust `nero-gpu-manager` telemetry (tok/s, swap overhead, token-per-win) |
| **Security & User Alignment** | `prompt_injection_resistance`, `user_satisfaction` | Independent red-team suite (0% regression tolerance) + explicit/implicit user correction signals |
| **NERO Rust Arena (17 metrics)** | First-try compile rate, test pass rate, repair iterations, ownership/borrowing score, architecture score, async/Tokio correctness, error handling, existing-repo & multi-file edit success, docs, Criterion perf, tok/s, TTFT, VRAM/RAM, effective context (NIAH), tool calling, total task wall time | Executed on exact deployed quantizations inside isolated `evaluations/rust/` harness |

---

## 2. Four Tamper-Proof Anti-Gaming Guarantees

1. **Read-Only Held-Out Isolation:** Official held-out datasets live outside agent-writable repositories (`nero-governance` / read-only mount); `nero_runtime` has zero `INSERT`/`UPDATE`/`DELETE` rights on `evaluation.suites`.
2. **Cryptographic Digest Lock (`suite_sha256`):** Before every evaluation, `IndependentEvaluator` verifies the SHA-256 digest of the dataset against the immutable registry; any tampering aborts and alerts immediately.
3. **Complete Coverage Enforcement (Zero Cherry-Picking):** `executed_case_ids` must match `expected_case_ids` 100% — partial reports or dropped failing cases are rejected automatically.
4. **Shadow Mode, Canary & Auto-Rollback:** Offline passes advance into live Shadow Mode (parallel scoring without side-effects) and Canary deployment with automatic rollback if error or latency baselines degrade.
