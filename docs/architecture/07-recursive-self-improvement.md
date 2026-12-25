# 07 — Recursive Self-Improvement, Dreaming Engine & Skill Factory

## 1. 11-Stage Recursive Self-Improvement (RSI) Engine

Grounded in **Darwin Gödel Machine (arXiv:2505.22954)**, **GEPA (ICLR 2026)**, **Absolute Zero Reasoner (AZR)**, **SEAL (MIT CSAIL, Phase 6+ Reflex LoRA)**, **DSPy**, and **AlphaEvolve**, NERO AI v3 implements a closed, versioned, reversible 11-stage RSI loop (`packages/nero_evolution/rsi.py`):

```mermaid
flowchart LR
    S1["1. Observe"] --> S2["2. Reflect"]
    S2 --> S3["3. Diagnose"]
    S3 --> S4["4. Research"]
    S4 --> S5["5. Hypothesize"]
    S5 --> S6["6. Experiment<br/>(Isolated Sandbox)"]
    S6 --> S7["7. Evaluate<br/>(Tamper-Proof Held-Out)"]
    S7 -->|"Verified gain"| S8["8. Improve<br/>(DGM Archive Node)"]
    S7 -->|"Regression / flat"| S2
    S8 --> S9["9. Deploy<br/>(Auto if Low-Risk Grant,<br/>else HITL)"]
    S9 --> S10["10. Monitor<br/>(Canary & Drift)"]
    S10 -->|"Degradation"| RB["Auto-Rollback"]
    S10 -->|"Healthy"| S11["11. Repeat"]
```

- **DGM Evolutionary Archive (`evolution.archive_nodes`):** Retains branching lineage across prompts, skills, workflows, Rust/Python code, configs, and model profiles with multi-objective Pareto tracking (accuracy, latency, tokens, security). If one branch stalls, evolution branches from a stronger ancestor.
- **Low-Risk Auto-Deploy + Auto-Rollback:** Pre-authorized low-risk improvements (docs, non-critical prompts, `R0`/`R1` skills, verified query/config optimizations) auto-deploy in Canary mode ONLY after passing CI + tamper-proof held-out evals + independent `NERO Guardian`, with instant automatic rollback on runtime drift.
- **Governance Separation:** Agents can never modify `nero-governance`, OPA policies, `nero-tool-gateway` auth invariants, or held-out evaluation suites.

---

## 2. Event-Driven + Idle + Nocturnal Dreaming Engine (`packages/nero_evolution/dreaming.py`)

Dreaming runs across three triggers — not solely a fixed 01:00 cron:
1. **Event-Driven:** `repeated_failure` (≥3 similar failures), `high_value_episode` (mission completion), `capability_gap` (missing skill detected by Metacognition), `world_anomaly` (persistent infra/DB issue).
2. **Idle GPU Micro-Batches:** When GPU is idle ≥20 min with no interactive sessions, processes memory consolidation, compression, and Arena benchmarks at `P3` (immediately preemptable).
3. **Deep Nocturnal Schedule:** Multi-hour GEPA/DGM experiments, research radar, and Morning Briefing synthesis.

Every session enforces hard `max_minutes`, `max_tokens`, `max_experiments`, and **diminishing-returns stop criteria** (halts after 2 consecutive experiments yield <0.5% gain).

---

## 3. General & Rust Skill Factory (`packages/nero_evolution/skills.py`)

A skill bundles executable code, prompts, Temporal workflows, MCP tools, API integrations, SQL queries, runbooks, tests, docs, and a validated permission manifest (`skills/schema/skill.schema.json`).

**NERO Rust Skill Factory** lets agents progressively synthesize reusable Rust competencies without spawning redundant LLMs:
`rust-expert`, `rust-debugger`, `rust-performance-engineer`, `rust-security-auditor`, `rust-async-specialist`, `rust-database-engineer`, `rust-network-engineer`, `rust-ffi-specialist`, `rust-dependency-manager`, `rust-test-generator`, `rust-refactoring-specialist`, `rust-architecture-reviewer`.

Every skill tracks live `usage_count`, `success_rate`, and `avg_latency_ms`; degrading skills automatically trigger an RSI repair cycle or deprecation.

---

## 4. Rust Self-Improvement Engine

After every Rust mission, NERO persists structured reflective & procedural records:
`initial_problem`, `strategy`, `compiler_errors (E0xxx)`, `logic_errors`, `attempted_fixes`, `final_solution`, `test_results`, `criterion_benchmarks`, `reusable_patterns`, `guardian_feedback`, and `lessons_learned`.

Future Rust tasks query this knowledge base by `rustc` error code and semantic topic, and true learning is measured strictly on **unseen held-out Rust tasks** (never memorizing benchmarks). During idle/nocturnal Dreaming, `SelfPlayChallengeGenerator` (**AZR pattern**) synthesizes fresh compiler-verifiable ownership/lifetime/Tokio drills directly from recurring `E0xxx` failures so `nero-rust-engineer` sharpens its procedural skill library with zero human labeling.
