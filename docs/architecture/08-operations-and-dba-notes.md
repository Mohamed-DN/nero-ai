# 08 — Operations, Progressive Complexity & DBA Playbook

Questo documento raccoglie le decisioni operative Day-2 e le ottimizzazioni **PostgreSQL / Temporal / Backup** che trasformano un'architettura sulla carta in un sistema gestibile 24/7 da una sola persona.

---

## 1. Disciplina di complessità: 3 Tier con Promotion Trigger

Il nemico n. 1 di un progetto personale enterprise è passare il 90% del tempo a mantenere infrastruttura invece di costruire valore agentico ([ADR-0009](../adr/0009-progressive-stack-promotion-triggers.md)).

### Tier 0 — MVP Core (Fasi 0–2, ~8 componenti gestiti)
- `PostgreSQL 18 + pgvector` (cluster unico, DB logici separati)
- `Temporal Server` (su PostgreSQL)
- `Basalt` + `llama.cpp` (workstation GPU)
- `nero-api` + `nero-workers` + `tool-gateway` + `model-gateway`
- `OPA` (sidecar/servizio con bundle locali)
- `Open WebUI` (chat MVP)
- `OpenTelemetry + Prometheus + Grafana` (metriche essenziali)
- `pgBackRest + Restic` + `WireGuard`

### Tier 1 — Espansione controllata (Fasi 3–4)
- `Forgejo` + Actions Runner
- `OpenHands SDK` + sandbox Docker/Proxmox + Egress Proxy
- `OpenBao` (segreti dinamici per DB/API)
- `SearXNG` + `Playwright` (in sandbox)
- `Faster-Whisper` + `Piper` / `Qwen3-TTS` + `LiveKit`

### Tier 2 — Scala opzionale (solo al superamento del trigger misurato)

| Componente differito | Costo operativo reale | Promotion Trigger oggettivo |
|---|---|---|
| **Langfuse v3/v4** | Richiede **ClickHouse (+8 GB RAM + gestione TTL log)**, Redis/Valkey, S3 e PostgreSQL | > 100 run/giorno e OTel/Grafana Tempo insufficienti per debug prompt/dataset |
| **Apache AGE 1.8.0** | Estensione C da compilare/allineare agli upgrade major PG + seconda sintassi Cypher | > 100k archi in `knowledge.relations` o query multi-hop (≥4 hop) > 50 ms p95 su CTE ricorsive |
| **Valkey** | Altro demone stateful + backup/eviction | Prerequisito di Langfuse oppure latenza query ripetute > 20 ms p95 |
| **NATS JetStream** | Broker distribuito da monitorare | ≥ 3 consumer indipendenti ad alto volume o bus eventi IoT/Home Assistant |
| **SeaweedFS** | Cluster storage distribuito (master + volume + filer + S3) | > 200 GB di artefatti o prerequisito S3 di Langfuse v3+ (alternativa leggera: Garage / FS content-addressed) |
| **n8n** | Secondo motore workflow sovrapposto a Temporal | Esigenza frequente di connettori SaaS no-code esterni (mai per orchestrazione core) |
| **pgvectorscale** | Estensione aggiuntiva | > 5M embedding in `memory.embeddings` / `knowledge.chunks` |

---

## 2. DBA Playbook: PostgreSQL 18 per NERO & Temporal

### 2.1 Isolamento dei Database nello stesso Cluster (MVP → Scala)

Un solo cluster PostgreSQL 18 iniziale riduce il costo di gestione (un solo `pgBackRest` per PITR continuo), ma con **database e ruoli strettamente separati**:

| Database | Proprietario | Note operativa |
|---|---|---|
| `nero` | `nero_app` (non superuser, RLS attiva) | Schemi `identity`, `agents`, `memory`, `knowledge`, `tasks`, `execution`, `skills`, `security`, `evolution`, `models`, `communication` |
| `temporal` | `temporal_user` | Persistence store (stato mutabile e history dei workflow) |
| `temporal_visibility` | `temporal_vis_user` | Advanced Visibility store — **primo candidato a migrare su istanza PG dedicata** se cresce il throughput |
| `forgejo` | `forgejo_user` | Repository Git & CI metadata |
| `langfuse` *(Fase 5)* | `langfuse_user` | Solo metadata applicativi (le tracce stanno in ClickHouse) |

**Regola critica:** tutti i database (e ClickHouse quando presente) girano strettamente in **UTC (`timezone = 'UTC'`)**.

### 2.2 Attenzione al Temporal PostgreSQL Visibility Store (Index Bloat & NULL Keys)

In produzione, lo schema SQL upstream di Temporal per `executions_visibility` pre-alloca decine di colonne Search Attribute con **indici B-tree standard**. In PostgreSQL i B-tree indicizzano anche i valori `NULL`: su workflow con attributi non popolati, gli indici arrivano facilmente a superare di 10× la dimensione della tabella, causando forte write amplification su ogni upsert (`INSERT ... ON CONFLICT DO UPDATE`).

**Contromisure DBA obbligatorie in NERO:**
1. **Retention aggressiva:** impostare la retention della namespace Temporal (es. `14–30 giorni`); la memoria storica di lungo periodo sta in `nero.memory` e `nero.execution`, **non** nella visibility table di Temporal.
2. **Tuning aggressivo di `autovacuum` su `executions_visibility`:**
   ```sql
   ALTER TABLE executions_visibility SET (
       autovacuum_vacuum_scale_factor = 0.02,
       autovacuum_analyze_scale_factor = 0.01,
       autovacuum_vacuum_cost_limit = 2000,
       fillfactor = 80
   );
   ```
3. **Search Attributes minimali:** creare solo i Search Attribute realmente usati da Mission Control (`AgentName`, `MissionId`, `AutonomyLevel`, `RiskClass`).
4. **Manutenzione periodica:** monitorare `pg_stat_user_tables` / `pg_relation_size` su Grafana e pianificare `REINDEX TABLE CONCURRENTLY executions_visibility` (e valutare la conversione degli indici inutilizzati in indici parziali `WHERE col IS NOT NULL` con test pre-upgrade Temporal).

### 2.3 Tuning `pgvector` (`halfvec` + HNSW)

- Usare `halfvec(1024)` (metà memoria rispetto a `vector(1024)`).
- Abilitare `hnsw.iterative_scan = relaxed_order` per query vettoriali filtrate da `WHERE` / RLS, evitando il problema classico dei risultati troncati sui filtri selettivi.
- Monitorare `shared_buffers` affinché l'intero indice HNSW resti caldo in RAM.
- Eseguire `ANALYZE` dopo grandi batch di ingestion in `knowledge.chunks`.

### 2.4 Credenziali dinamiche DB tramite OpenBao

Per `nero-ops` (diagnostica PostgreSQL e Oracle):
- **Mai** usare account persistenti ad alti privilegi.
- OpenBao genera ruoli temporanei PostgreSQL (`GRANT pg_monitor, pg_read_all_stats` + `SET default_transaction_read_only = on`) con TTL 5 minuti e revoca automatica.
- Per Oracle (homelab): utente dedicato con soli privilegi `SELECT_CATALOG_ROLE` / `CREATE SESSION` e `RESOURCE_LIMIT` attivo; **mai** credenziali verso database aziendali.

---

## 3. Strategia Backup 3-2-1 e RPO / RTO

| Asset | Strumento | Frequenza | RPO target | RTO target |
|---|---|---|---|---|
| Cluster PostgreSQL 18 (`nero`, `temporal`, `forgejo`) | **pgBackRest** (full settimanale, diff giornaliero, WAL archiving continuo) | Continuo (WAL) | < 5 minuti | < 1 ora |
| Repository Git (`nero-ai`, `nero-governance`), configurazioni, Artefact Store, snapshot OpenBao cifrati | **Restic** (cifrato lato client, deduplicato) | Giornaliero + post-release | < 24 ore | < 2 ore |
| Copie off-site | Replica cifrata su NAS locale + storage esterno cifrato | Giornaliero | < 24 ore | < 4 ore (DR completo) |

**Regola d'oro:** un backup non ripristinato è una speranza, non un backup. Il [Disaster Recovery Drill Runbook](../runbooks/disaster-recovery-drill.md) viene eseguito automaticamente una volta al mese su una VM Proxmox effimera.

---

## 4. Observability: Metriche che contano davvero

In Grafana (Fase 1+) non servono 100 pannelli ma **5 dashboard azionabili**:
1. **Control Plane Health:** Temporal queue backlog (`cpu`, `gpu-general`, `gpu-coder`), workflow falliti, activity retry rate.
2. **GPU & Inference:** VRAM usata vs limite 16 GB, modello attivo, stato FSM (`nero-model-manager`), tok/s, TTFT, numero swap, failover Basalt → `llama.cpp`.
3. **Security & Governance:** decisioni OPA (`allow`/`deny`/`require_approval`), run *tainted*, blocchi Lethal Trifecta, stato integrità hash chain audit, stato `kill_switch`.
4. **PostgreSQL & Memory:** bloat/autovacuum (incluso `executions_visibility`), hit ratio HNSW, latenza `memory.hybrid_search`, coda quarantena memoria.
5. **Evals & Evolution:** andamento nel tempo di tool-calling accuracy, SQL accuracy e prompt-injection resistance.
