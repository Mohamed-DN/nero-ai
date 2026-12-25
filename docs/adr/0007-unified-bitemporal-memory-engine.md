# ADR-0007: Motore di memoria unificato bitemporale con quarantena, `halfvec` e RLS

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
Gestire 7 storage o tabelle indipendenti per i 7 tipi cognitivi di memoria frammenta il retrieval, complica il diritto all'oblio e rende difficile prevenire il *memory poisoning* da fonti web o esterne.

## Decisione
- Conservare i 7 tipi come tassonomia logica ma consolidare lo storage persistente in `memory.items` (con discriminante `kind`), separando **Working Memory** (stato Temporal/LangGraph) e **Prospective Memory** (Temporal Schedules).
- Implementare **bitemporalità** (`valid_from`, `valid_to`, `recorded_at`, `superseded_by`), **provenienza obbligatoria**, colonna `trust` (`user`, `verified`, `internal`, `untrusted`) e **quarantena** in ingresso.
- Archiviare gli embedding in `memory.embeddings` usando `halfvec(1024)` con chiave primaria `(item_id, model_id)` per consentire re-embedding a zero downtime.
- Applicare **PostgreSQL Row-Level Security (RLS)** sullo `scope` e retrieval ibrido (HNSW + FTS + RRF in SQL + BGE Reranker).

## Alternative scartate
- **Vector DB esterno (Qdrant/Milvus/Weaviate):** aggiunge un secondo sistema stateful da sincronizzare e sottoporre a backup senza alcun vantaggio reale sotto i 5–10M di vettori.
- **7 tabelle distinte senza quarantena:** alta complessità di join e vulnerabilità al memory poisoning.

## Conseguenze
- **Pro:** consistenza ACID, backup unificato via `pgBackRest`, sicurezza enforceata dal DB, re-embedding indolore.
- **Contro:** richiede attenzione al tuning `shared_buffers` e `hnsw.iterative_scan` al crescere del dataset.
