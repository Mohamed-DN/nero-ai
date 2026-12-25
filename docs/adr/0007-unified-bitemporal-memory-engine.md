# ADR-0007: 10-Dimension Bi-Temporal Permanent Memory, `FORCE RLS` & Partitioned `halfvec`

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
The v2 audit revealed three production defects in `002_memory_and_knowledge.sql`: missing `FORCE ROW LEVEL SECURITY` combined with a superuser compose connection (silently bypassing RLS), a single HNSW index mixing embeddings across incompatible `model_id` spaces without `hnsw.iterative_scan`, and omission of 5 of the 10 cognitive memory dimensions plus selective decay, compression, and decision rationale.

## Decision
- Store all 9 persistent cognitive dimensions (`episode`, `fact`, `procedure`, `preference`, `prospective`, `lesson`, `autobiographical`, `project`, `shared_agent`) in unified bi-temporal `memory.items` (with `Working Memory` in Temporal/LangGraph state), adding `decision_rationale`, `outcome_score`, `importance_score`, `access_count`, `decay_rate`, and `compressed_into_id`.
- Enforce both `ENABLE` and **`FORCE ROW LEVEL SECURITY`** with non-superuser runtime role `nero_runtime (NOBYPASSRLS)`.
- Partition `memory.embeddings BY LIST (model_id)` using `halfvec(1024)` and enable `hnsw.iterative_scan = 'relaxed_order'` + `pg_trgm` inside `memory.hybrid_search()`.
- Retain mandatory quarantine, contradiction detection (A-MEM / Graphiti style), and SQL constraints barring `untrusted` promotion into privileged memory kinds.

## Consequences
- **Pros:** ACID durability, real DB-enforced agent isolation, zero-downtime re-embedding, and full memory portability across LLM swaps.
- **Cons:** Adding a new embedding model requires creating a dedicated list partition on `memory.embeddings`.
