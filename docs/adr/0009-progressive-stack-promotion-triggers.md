# ADR-0009: Stack progressivo a 3 tier con promotion trigger quantitativi

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
Lo stack target originale comprende ~35 servizi (tra cui Langfuse v3/v4 che introduce ClickHouse + Redis + S3, Apache AGE, NATS JetStream, Valkey, SeaweedFS, n8n, LiveKit). Avviarli tutti nella Fase 1 causerebbe un sovraccarico manutentivo insostenibile per un solo operatore.

## Decisione
- Adottare una gerarchia a **3 tier** (MVP Core → Espansione → Scala).
- Ogni componente del Tier 2 resta escluso finché non viene superato un **promotion trigger misurato** (documentato in `docs/architecture/08-operations-and-dba-notes.md`), ad esempio:
  - Apache AGE: > 100k archi o query ≥ 4 hop > 50 ms p95 su CTE ricorsive;
  - Langfuse + ClickHouse: > 100 run/giorno e limiti evidenti di OTel + Grafana;
  - SeaweedFS: > 200 GB di artefatti o prerequisito S3 di Langfuse;
  - NATS JetStream: ≥ 3 consumer indipendenti ad alto volume / IoT;
  - Valkey: latenza misurata > 20 ms p95 su query ripetute o prerequisito Langfuse.

## Alternative scartate
- **"Big Bang" deployment di tutto lo stack target:** alto rischio di abbandono del progetto prima di avere il primo agente utile.

## Conseguenze
- **Pro:** time-to-value rapido, budget RAM Proxmox controllato, manutenzione sostenibile.
- **Contro:** alcune interfacce (es. Artefact Store) devono essere astratte fin dal giorno 1 dietro un protocollo Python così da rendere indolore il passaggio da filesystem a S3/SeaweedFS.
