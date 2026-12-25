# 03 — Unified Bitemporal Memory & Knowledge Engine

## 1. Tassonomia cognitiva vs Modello fisico

La distinzione in **7 tipi di memoria** è preziosa a livello concettuale per ragionare su *cosa* ricordare, ma implementarla come 7 storage indipendenti crea duplicazioni, incoerenze e query complesse. NERO separa chiaramente modello logico e modello fisico ([ADR-0007](../adr/0007-unified-bitemporal-memory-engine.md)):

| Tipo cognitivo | Significato | Implementazione fisica in NERO |
|---|---|---|
| **Working** | Contesto attivo del task corrente | Stato del grafo LangGraph / Temporal Workflow (effimero, **non** in `memory.items`) |
| **Episodic** | Esperienze, conversazioni, esiti di missioni | `memory.items` con `kind = 'episode'` |
| **Semantic** | Fatti, concetti, documentazione estratta | `memory.items` con `kind = 'fact'` + `knowledge.documents/chunks` |
| **Personal** | Preferenze utente, obiettivi, stile, progetti | `memory.items` con `kind = 'preference'` + `identity.preferences` |
| **Reflective** | Errori ricorrenti, lezioni apprese, post-mortem | `memory.items` con `kind = 'lesson'` |
| **Procedural** | Runbook, workflow collaudati, competenze | Bozze in `memory.items (kind = 'procedure')` → promosse a **Skill firmate** in Git (`skills.*`) |
| **Prospective** | Impegni, scadenze, promesse, follow-up futuri | Indice in `tasks.schedules` → eseguite nativamente da **Temporal Schedules** |

---

## 2. Proprietà chiave del modello dati

Lo schema completo è definito in [database/migrations/002_memory_and_knowledge.sql](../../database/migrations/002_memory_and_knowledge.sql). Le sue 5 caratteristiche ingegneristiche principali:

### 2.1 Bitemporalità reale
Ogni fatto ha due assi temporali distinti:
- **Valid Time (`valid_from`, `valid_to`)**: quando quel fatto era vero nel mondo reale (es. *"Il homelab gira su PostgreSQL 16"* dal 2025-01 al 2026-06).
- **Transaction Time (`recorded_at`)**: quando NERO ne è venuto a conoscenza.

Quando un fatto cambia (es. upgrade a PostgreSQL 18), non si sovrascrive il record: si chiude `valid_to = now()` sul vecchio record e si collega `superseded_by` al nuovo record. Questo abilita audit storico e *Time Machine* senza corrompere il presente.

### 2.2 Provenienza e livelli di fiducia (`trust`)
Ogni record ha obbligatoriamente `source_type`, `source_ref` e `trust`:

| Livello `trust` | Origine tipica | Può influenzare decisioni? | Può promuovere preferenze/procedure? |
|---|---|---|---|
| `user` | Dichiarato o confermato esplicitamente dall'utente | Sì (priorità massima) | Sì |
| `verified` | Verificato da test deterministici, DB/infra read-only o review approvata | Sì | Sì (via PR/review) |
| `internal` | Sintesi/riflessione interna generata da agenti NERO | Sì, con peso `confidence` | Solo dopo validazione |
| `untrusted` | Web, paper esterni, email, issue di terzi | Solo come citazione contestuale | **Mai** direttamente |

### 2.3 Embedding versionati con `halfvec`
In `memory.embeddings`, la chiave primaria è `(item_id, model_id)` e la colonna vettoriale usa `halfvec(1024)` (pgvector half-precision):
- **-50% RAM** sugli indici HNSW rispetto a `vector(1024)` (2 byte/dim invece di 4).
- **Re-embedding senza downtime:** quando esce un modello migliore di BGE-M3, un job Temporal calcola in background i nuovi embedding con il nuovo `model_id`, testa la recall sulla eval suite e poi fa switch atomico.

### 2.4 Isolamento con PostgreSQL Row-Level Security (RLS)
Ogni memoria possiede uno `scope` (`global`, `agent:<name>`, `project:<slug>`, `private:user`). PostgreSQL applica policy RLS basate sui parametri di sessione (`app.current_scopes`, `app.max_sensitivity`) impostati dal middleware DB: anche un bug nel codice applicativo di un agente non può leggere ricordi fuori dal suo scope autorizzato.

### 2.5 Diritto all'oblio reale
- Soft delete immediato (`deleted_at = now()`) che esclude il record da ogni query e retrieval.
- Job di **hard purge** schedulato che elimina fisicamente record, embedding, link e chunk associati dopo la finestra di grazia (es. 30 giorni, o immediato su comando esplicito `nero memory forget --hard`).

---

## 3. Pipeline di scrittura: difesa dal Memory Poisoning

```mermaid
flowchart LR
    SRC["Evento<br/>(Chat, Tool Output, Web, Reflection)"] --> EXT["Estrattore candidati<br/>(strutture JSON tipizzate)"]
    EXT --> Q["Quarantine Buffer<br/>(status=quarantined)"]
    Q --> DED["Dedup + Conflict Detector<br/>(vector + FTS similarity)"]
    DED --> GATE{"Policy di promozione"}
    GATE -->|"trust = user / verified<br/>nessun conflitto"| COMMIT["Commit in memory.items<br/>(status=active)"]
    GATE -->|"conflitto o trust = internal<br/>su preference/procedure"| REV["Coda Morning Briefing<br/>(conferma utente)"]
    GATE -->|"trust = untrusted"| KEEP["Resta citabile solo come<br/>knowledge esterna (non memory)"]
```

**Regola critica:** gli agenti operativi (`engineer`, `researcher`, `ops`) **non scrivono mai** direttamente in `memory.items` con stato `active`. Inviano proposte al servizio `nero_memory`, che applica quarantena, controllo conflitti e deduplica (consolidamento approfondito affidato a `nero-librarian` durante il Dreaming).

---

## 4. Pipeline di Retrieval Ibrido (RRF + Reranking)

La ricerca puramente vettoriale fallisce su identificatori esatti (codici errore Oracle `ORA-01555`, nomi tabelle, CVE, parametri `postgresql.conf`). La ricerca puramente lessicale fallisce sui concetti. NERO usa sempre **Hybrid Search**:

1. **Candidate Generation parallela (in una singola query SQL):**
   - Top-50 per similarità coseno su `memory.embeddings` (`halfvec` HNSW, filtrato per `status = 'active'`, `valid_to IS NULL`, `deleted_at IS NULL`, `scope` via RLS).
   - Top-50 per Full-Text Search su `memory.items.content_tsv` (GIN index).
2. **Reciprocal Rank Fusion (RRF):**
   $$\text{RRF}(d) = \frac{1}{k + r_{\text{vec}}(d)} + \frac{1}{k + r_{\text{fts}}(d)} \quad (k = 60)$$
   implementata direttamente nella funzione SQL `memory.hybrid_search(...)` ([vedi migrazione 002](../../database/migrations/002_memory_and_knowledge.sql)).
3. **Trust & Recency Boost:** leggero fattore moltiplicativo basato su `trust` (`user > verified > internal`) e `confidence`.
4. **Reranking selettivo (CPU):** `BGE Reranker v2 M3` riordina solo i top-20 candidati e passa i top-5/8 al contesto dell'agente.
5. **Citation Envelope:** ogni frammento inserito nel prompt include `[mem:<id> | trust:<level> | source:<ref> | date:<date>]` così l'agente può distinguere fatti confermati da ipotesi e citare sempre la fonte.

---

## 5. Knowledge Graph: perché prima relazionale e Apache AGE dopo

Nella v1, **Apache AGE** era inserito fin dall'inizio. Sebbene Apache AGE 1.8.0 supporti PostgreSQL 18 con RLS, introduce una seconda sintassi query (Cypher in SQL), manutenzione extra durante gli upgrade major di PostgreSQL e un'estensione C aggiuntiva da compilare/gestire.

**Strategia v2 ([ADR-0009](../adr/0009-progressive-stack-promotion-triggers.md)):**
- Fasi 1–4: le entità e relazioni vivono nelle tabelle relazionali `knowledge.entities` e `knowledge.relations` (con indici composti `(src_entity_id, relation_type)` e `(dst_entity_id, relation_type)` + `WITH RECURSIVE` CTE per traversal fino a 3 hop).
- **Promotion Trigger per Apache AGE:** si abilita l'estensione solo quando il grafo supera 100k archi o servono regolarmente query pattern-matching multi-hop (≥4 hop) con latenza p95 > 50 ms su CTE ricorsive.
