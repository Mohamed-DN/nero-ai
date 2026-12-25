# Database Layer — PostgreSQL 18 + `pgvector` + `pg_trgm` (v3)

PostgreSQL 18 is the transactional, bi-temporal memory, world model, evaluation, and tamper-evident audit core of **NERO AI v3**.

## 1. Critical Hardening Applied in v3

- **Non-superuser RLS enforcement (`000` + `002`):** Creates least-privilege role `nero_runtime (NOSUPERUSER NOBYPASSRLS)` and enforces **`FORCE ROW LEVEL SECURITY`** on `memory.items`.
- **Cluster database isolation (`000`):** Pre-creates `temporal`, `temporal_visibility`, and `forgejo` databases plus dedicated non-superuser roles all pinned to `UTC`.
- **Concurrency-safe SHA-256 audit chain (`003`):** `seq_id`, `prev_hash`, and `event_hash` are allocated atomically inside a `SECURITY DEFINER` trigger locking `security.audit_chain_head` via `SELECT ... FOR UPDATE`.
- **Partitioned multi-model embeddings & recall (`002`):** `memory.embeddings` is partitioned `BY LIST (model_id)` using `halfvec(1024)`; `memory.hybrid_search()` activates `hnsw.iterative_scan = 'relaxed_order'` and fuses vector, FTS, and `pg_trgm` hits via RRF across all **10 memory dimensions**.
- **New v3 domains (`003`–`005`):** `security.grants`, `world.*`, `goals.*`, `dreaming.sessions`, `agents.ephemeral_instances`, `evolution.archive_nodes` (DGM), `arena.runs` (IT/EN/AR + Rust Arena), and tamper-proof `evaluation.suites`.

## 2. Migration Order

| File | Scope |
|---|---|
| [000_init_roles_and_databases.sql](migrations/000_init_roles_and_databases.sql) | Non-superuser roles & isolated databases (`temporal`, `temporal_visibility`, `forgejo`) |
| [001_schemas_and_identity.sql](migrations/001_schemas_and_identity.sql) | Extensions (`pgcrypto`, `vector`, `pg_trgm`), schemas, `identity`, `agents`, `communication` |
| [002_memory_and_knowledge.sql](migrations/002_memory_and_knowledge.sql) | 10D bi-temporal memory, `FORCE RLS`, quarantine, decay/compression, partitioned `halfvec(1024)`, `hybrid_search()`, `knowledge` |
| [003_tasks_execution_and_audit.sql](migrations/003_tasks_execution_and_audit.sql) | `tasks`, CQRS `execution`, `security.grants`, `idempotency_keys`, `approvals`, serialized SHA-256 audit chain |
| [004_skills_models_evolution.sql](migrations/004_skills_models_evolution.sql) | `skills`, `models`, `arena.runs`, tamper-proof `evaluation.suites`, DGM `evolution.archive_nodes` |
| [005_world_model_and_goals.sql](migrations/005_world_model_and_goals.sql) | `world.*`, `goals.*`, `dreaming.sessions`, `agents.ephemeral_instances`, least-privilege `nero_runtime` grants |

All migrations are automatically executed and tested against a real **PostgreSQL 18 + `pgvector`** container in CI.
