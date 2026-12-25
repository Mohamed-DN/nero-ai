# ADR-0001: Temporal come Single Source of Truth dell'esecuzione

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
NERO esegue missioni lunghe ore o giorni. Mantenere lo stato di esecuzione contemporaneamente in Temporal, in un checkpointer LangGraph e nelle tabelle applicative `execution.*` di PostgreSQL produce inevitabilmente split-brain dopo crash, retry o timeout di rete.

## Decisione
- **Temporal** è l'unica source of truth per lo stato di esecuzione di missioni, step, retry, timeout, schedule e attese umane (`Signals`).
- Le tabelle `execution.*` in PostgreSQL sono strettamente un **read model CQRS** aggiornato in modo idempotente per alimentare Mission Control e query analitiche.
- Le missioni lunghe si decompongono in **Child Workflows per fase** e applicano `continue_as_new` ben prima dei limiti di history (50k eventi / 50 MB).

## Alternative scartate
- **Custom state machine su PostgreSQL + Celery/Dramatiq:** richiede reimplementare replay deterministico, segnali HITL a costo zero, versioning e recovery.
- **Scrittura duale sincrona (Temporal + PG):** impossibile garantire atomicità senza two-phase commit; garantisce divergenze in caso di crash.

## Conseguenze
- **Pro:** crash recovery nativo, attese umane a costo zero, nessun conflitto di stato.
- **Contro:** curva iniziale di apprendimento sul determinismo dei workflow; necessaria cura DBA sul database `temporal_visibility` (retention e `autovacuum`).
