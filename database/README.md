# Database Layer — PostgreSQL 18 + pgvector

PostgreSQL 18 è la spina dorsale applicativa di **NERO AI**.

## 1. Topologia dei database nel cluster

| Database | Ruolo applicativo | Note DBA |
|---|---|---|
| `nero` | `nero_app` (non-superuser, RLS enforced) | Tutti gli schemi definiti in `migrations/` |
| `temporal` | `temporal_user` | Temporal Persistence Store |
| `temporal_visibility` | `temporal_vis_user` | Temporal Advanced Visibility (retention aggressiva + tuning `autovacuum`) |
| `forgejo` | `forgejo_user` | Repository Git `nero-ai` e CI |

> **Obbligatorio:** tutto il cluster gira con `timezone = 'UTC'`.

## 2. Schemi del database `nero`

| Schema | File migrazione | Responsabilità |
|---|---|---|
| `identity`, `agents`, `communication` | [001_schemas_and_identity.sql](migrations/001_schemas_and_identity.sql) | Utenti, preferenze, manifest agenti pubblicati, conversazioni multi-device |
| `memory`, `knowledge` | [002_memory_and_knowledge.sql](migrations/002_memory_and_knowledge.sql) | Memoria bitemporale unificata, quarantena, `halfvec(1024)` versionati, RLS, `hybrid_search` RRF, documenti/entità |
| `tasks`, `execution`, `security` | [003_tasks_execution_and_audit.sql](migrations/003_tasks_execution_and_audit.sql) | Indice missioni/schedule, read model CQRS da Temporal, `idempotency_keys`, audit append-only con hash chain SHA-256 |
| `skills`, `models`, `evolution` | [004_skills_models_evolution.sql](migrations/004_skills_models_evolution.sql) | Skill firmate, profili/benchmark modelli, proposte di evoluzione e risultati eval |

## 3. Applicazione manuale delle migrazioni (sviluppo)

```bash
psql "$NERO_DB_URL" -v ON_ERROR_STOP=1 -f database/migrations/001_schemas_and_identity.sql
psql "$NERO_DB_URL" -v ON_ERROR_STOP=1 -f database/migrations/002_memory_and_knowledge.sql
psql "$NERO_DB_URL" -v ON_ERROR_STOP=1 -f database/migrations/003_tasks_execution_and_audit.sql
psql "$NERO_DB_URL" -v ON_ERROR_STOP=1 -f database/migrations/004_skills_models_evolution.sql
```

Per i dettagli su `autovacuum` di `executions_visibility`, `hnsw.iterative_scan` e backup PITR con `pgBackRest`, vedi [docs/architecture/08-operations-and-dba-notes.md](../docs/architecture/08-operations-and-dba-notes.md).
