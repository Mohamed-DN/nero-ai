# 12 — Operations, Progressive Complexity & PostgreSQL 18 DBA Playbook

## 1. Three-Tier Complexity Discipline (Single-Operator Sustainable)

| Tier | Components | Activation Policy |
|---|---|---|
| **Tier 0 — Core Hybrid OS (Phases 0–2)** | PostgreSQL 18 + `pgvector` + `pg_trgm`, **Valkey 9 + Valkey GLIDE** (BSD-3-Clause; zero Redis — [ADR-0019](../adr/0019-valkey-9-and-glide-over-redis.md)), Temporal Server, Rust `nero-gpu-manager` + `nero-tool-gateway` + `nero-cli`, Python `nero-api` + Mission Control UI, `NERO Reflex` (CPU), `Basalt`/`ExLlamaV3`/`ik_llama.cpp`/`llama.cpp`, OPA v1, Prometheus + Grafana + OTel, `pgBackRest` + `Restic`, WireGuard | Immediate |
| **Tier 1 — Full Autonomous Engineering & Voice (Phases 3–4)** | Forgejo + Runner + separate `nero-governance`, OpenBao, OpenHands SDK + full Rust toolchain + `VLAN sandbox` + Egress Proxy, SearXNG, Playwright + Virtual Desktop CUA, LiveKit + Faster-Whisper + Qwen3-TTS/Piper | Phases 3–4 |
| **Tier 2 — Scale-Out (Measured Triggers Only)** | **Langfuse v3/v4** *(pulls ClickHouse +8 GB RAM + TTL ops, backed by Valkey 9)*: >100 runs/day · **Apache AGE 1.8.0**: >100k edges or ≥4-hop CTE >50 ms p95 · **`pgvectorscale`**: >5M vectors · **NATS JetStream / SeaweedFS / n8n**: measured triggers ([ADR-0009](../adr/0009-progressive-stack-promotion-triggers.md)) | Measured triggers only |

---

## 2. Critical PostgreSQL 18 DBA Hardening (Audited & CI-Verified)

1. **Non-Superuser Runtime + `FORCE ROW LEVEL SECURITY`:**
   - `000_init_roles_and_databases.sql` creates `nero_runtime (NOSUPERUSER NOBYPASSRLS)` plus dedicated databases `temporal`, `temporal_visibility`, and `forgejo` all forced to **`UTC`**.
   - `002_memory_and_knowledge.sql` applies both `ENABLE ROW LEVEL SECURITY` and **`FORCE ROW LEVEL SECURITY`** on `memory.items`.
2. **Concurrency-Safe SHA-256 Audit Chain:**
   - `security.audit_chain_head` holds a single row locked via `SELECT ... FOR UPDATE` inside a `SECURITY DEFINER` `BEFORE INSERT` trigger, allocating monotonic `seq_id`, `prev_hash`, and `event_hash` atomically even under heavy parallel inserts.
3. **Partitioned `halfvec(1024)` Embeddings + Iterative HNSW:**
   - `memory.embeddings` is partitioned `BY LIST (model_id)` so each embedding model maintains an uncontaminated HNSW graph.
   - `memory.hybrid_search()` enables `hnsw.iterative_scan = 'relaxed_order'` to eliminate filtered recall collapse.
4. **Temporal PostgreSQL Visibility Store Tuning (`temporal_visibility`):**
   - Temporal's upstream visibility table indexes unused search attributes with standard B-trees containing `NULL` entries, causing heavy index bloat and write amplification.
   - Mandatory mitigations: short Temporal namespace retention (14–30 days), minimal custom search attributes, aggressive `autovacuum` (`scale_factor = 0.02`, `fillfactor = 80`), and scheduled `REINDEX TABLE CONCURRENTLY executions_visibility`.

---

## 3. Backup 3-2-1, RPO/RTO & CI Verification

- **PostgreSQL 18:** `pgBackRest` continuous WAL archiving (**RPO < 5 min**), weekly full + daily differential backups.
- **Git (`nero-ai` & `nero-governance`), Artefact Store, encrypted OpenBao snapshots:** `Restic` client-side encrypted + off-site replica.
- **Monthly DR Drill:** Automated bare-metal/clean-VM restore drill ([disaster-recovery-drill.md](../runbooks/disaster-recovery-drill.md)) targeting **RTO < 4 hours**.
- **CI Data & Hot-State Gates:** Every PR runs migrations `000`–`005` on a real **PostgreSQL 18 + `pgvector`** container (asserting non-superuser `FORCE RLS`, concurrent audit chain integrity, and `memory.hybrid_search()`) **plus** a real **`valkey/valkey:9-alpine`** container verifying `HEXPIRE` per-field TTL and Streams.
