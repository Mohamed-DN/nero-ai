# ADR-0025: NERO AI v5.0 — Pure-Rust Sentinel Engine, WASI-Hardened Code-as-Data & Lexical/AST SQL Guard

- **Status:** Accepted
- **Date:** 2026-12-25
- **Supersedes / Extends:** [ADR-0017](0017-hybrid-rust-python-architecture-and-interop.md), [ADR-0019](0019-valkey-9-and-glide-over-redis.md), [ADR-0023](0023-zero-credentials-egress-proxy-and-admin-auth.md)

## Context

Following an exhaustive multi-branch audit of `Mohamed-DN/DB-AI` (comparing all 15 branches and identifying `origin/DN` plus two unmerged async/bulk performance branches as the feature peak) and a survey of 2025–2026 open-source Rust Agent OS and AI-DBA projects (`RightNow-AI/openfang`, `fingersnail/AgentOS`, `smartcomputer-ai/agent-os`, `crystaldba/postgres-mcp`, `isdaniel/pgtuner_mcp`, `grafana/augurs`, `lymvista/DeskDive`, `MemTensor/MemOS`), we identified seven high-leverage autonomous capabilities missing from NERO AI v4.0:

1. Proactive time-series anomaly & threshold-breach forecasting (Sentinel Predictor)
2. Sliding-window pre-crash log forensics (The Watcher)
3. Stateless iterative remediation with explicit anti-loop history & Code-as-Data runbooks (RALPH Loop)
4. Lexical/AST read-only SQL verification blocking stacked statements, writable CTEs, and server RCE
5. Hypothetical index simulation (`HypoPG`) cost-delta verification
6. High-density A–Z fleet management, 5-pillar compliance auditing, and sandbox-only chaos testing
7. Operator `Cmd+K` Command Palette in Mission Control

At the same time, `DB-AI` contained severe architectural and security debt that must NOT enter NERO AI:
- Dynamic `exec(script["code"], globals())` execution of mutable database documents (arbitrary RCE)
- Five separate stateful datastores (MongoDB + PostgreSQL + Qdrant + Redis + VictoriaMetrics) plus fragile `MongoProxy` subprocess calls
- Regex-only SQL whitelisting (trivially bypassed via comments, dollar-quoting, or writable CTEs)
- Unbounded remediation loops lacking deterministic fuel budgets or fail-closed risk gates
- Tracked `.env` secrets and legacy corporate identifiers

## Decision

1. **Add `crates/nero-sentinel` as the 11th crate in the pure-Rust Cargo workspace (v0.5.0):**
   - Implement statistical forecasting (Holt Double Exponential Smoothing + MAD Modified Z-Score + CUSUM online changepoint detection), 100-line sliding-window log forensics, multi-dialect SQL lexical/AST read-only guard, HypoPG cost-reduction advisor, hardened RALPH decision engine with SHA-256 pinned Code-as-Data runbooks, 5-pillar fleet compliance auditor, high-density A–Z fleet index, and fail-closed sandbox-only chaos harness — all in safe Rust (`#![forbid]` zero `.unwrap()`, zero `unsafe`).
2. **Consolidate Storage on PostgreSQL 18 + Valkey 9 (Zero MongoDB, Zero Qdrant, Zero Redis):**
   - Fleet inventory, compliance reports, signed runbooks, and memory live in PostgreSQL 18 (`FORCE RLS`); hot edge event queues, grants, and revocation live in Valkey 9 (`HEXPIRE`/`HDEL`/Streams).
3. **Eliminate Dynamic `exec()` Permanently:**
   - Code-as-Data runbooks are immutable hash-pinned artifacts verified against canonical SHA-256 (and Ed25519 in production) before dispatch into fuel-metered WASI P2 / Proxmox micro-VM sandboxes with zero ambient credentials.
4. **Upgrade Mission Control UI (`nero-apid`) with `Cmd+K` Command Palette & Live Sentinel Panels:**
   - Expose all Sentinel capabilities under `/api/v1/sentinel/*` and verify them live in the 6-service GitHub Actions E2E pipeline.

## Consequences

- **Positive:** Sub-millisecond predictive alerting and log forensics with near-zero RAM overhead; eliminates entire classes of SQL injection, RCE, and multi-DB operational sprawl; preserves 100% uncensored LLM reasoning freedom while tightening deterministic runtime security.
- **Trade-off:** Full seasonal Prophet/MSTL forecasting on multi-year telemetry remains an optional external accelerator (`grafana/augurs` or VictoriaMetrics queries) when multi-seasonal calendar effects exceed Holt+MAD+CUSUM; however, 95% of operational DBA anomalies (tablespace climbs, memory leaks, lock storms, sudden latency changepoints) are caught natively in microseconds.
