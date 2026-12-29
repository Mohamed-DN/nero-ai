# ADR-0001: Temporal as Single Source of Truth for Execution State

- **Status:** Superseded in v0.10.0 / v1.0.0 by Pure-Rust PostgreSQL 19.0 `PgStore` (`tasks.missions`, `tasks.harness_sessions`, `tasks.goal_runs`, `tasks.scheduled_jobs`); Temporal remains supported as an optional enterprise adapter.
- **Date:** 2026-12-25 (Superseded notice added 2026-12-29)

## Context
NERO executes autonomous missions spanning hours, days, or months. Writing execution state simultaneously to Temporal, a LangGraph checkpointer, and PostgreSQL `execution.*` tables guarantees split-brain inconsistencies after worker crashes or network retries.

## Decision
- **Temporal** is the sole source of truth for mission execution state, retries, timeouts, schedules, and zero-compute human-in-the-loop waits (`Signals`).
- PostgreSQL `execution.*` tables act strictly as an **idempotent CQRS read model** for Mission Control dashboards and historical queries.
- Long-horizon missions decompose into **Child Workflows per phase** and invoke `continue_as_new` well below Temporal's 50k-event / 50 MB history cap.

## Rejected Alternatives
- **Custom PostgreSQL + Celery state machine:** reimplements deterministic replay, zero-compute waits, and workflow versioning poorly.
- **Dual synchronous writes (Temporal + PG):** lacks atomic two-phase commit and diverges on crashes.

## Consequences
- **Pros:** Native crash recovery, zero-compute HITL waits, clean state ownership.
- **Cons:** Requires workflow determinism discipline and DBA tuning on `temporal_visibility` (retention & `autovacuum`).
