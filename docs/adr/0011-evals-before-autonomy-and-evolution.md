# ADR-0011: Eval-First Discipline — Tamper-Proof Regression Gates Before Promotion

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
Without independent quantitative evaluation suites, prompt edits, newly extracted skills, model swaps, and autonomous self-modifications silently introduce behavioral regressions or reward-hack their own tests.

## Decision
- Make Phase 0 **Eval-First** (golden suites across tool calling, coding, Rust, DBA/ops, memory, IT/EN/AR multilingual, and red-team security).
- Enforce 0% security regression tolerance and baseline non-regression before promoting any prompt, skill, code change, or model profile.
- Lock held-out suites in read-only storage verified by SHA-256 (`evaluation.suites`) and reject partial/cherry-picked case coverage.

## Consequences
- **Pros:** Objective evidence-driven upgrades, safe model replacement every 6 months, trustworthy recursive self-improvement.
- **Cons:** Requires ongoing curation of held-out evaluation sets as NERO's goals expand.
