# Valutazione Critica dell'Architettura (v1 → v2)

Questo documento analizza in modo diretto e senza sconti la proposta originale di **NERO AI (v1)** e motiva ogni miglioramento introdotto nella **v2**.

---

## 1. Giudizio sintetico

| Dimensione | Valutazione v1 | Valutazione v2 | Note |
|---|---|---|---|
| Visione strategica (model-agnostic, 24/7) | ⭐⭐⭐⭐⭐ | ⭐⭐⭐⭐⭐ | Intuizione centrale eccellente: sopravvivere al turnover dei modelli |
| Durable Execution (Temporal + LangGraph) | ⭐⭐⭐⭐☆ | ⭐⭐⭐⭐⭐ | Scelta brillante; in v2 eliminato lo split-brain di stato e definita la gerarchia |
| Realismo hardware (RTX 5070 Ti 16 GB) | ⭐⭐☆☆☆ | ⭐⭐⭐⭐⭐ | Risolto il mismatch VRAM su modelli densi 30B e il thrashing da swap |
| Sicurezza agentica (prompt injection / MCP) | ⭐⭐⭐☆☆ | ⭐⭐⭐⭐⭐ | Aggiunti Threat Model, Taint Tracking, Lethal Trifecta, OAuth 2.1, Hash-Chain Audit |
| Controllabilità operativa (solo operator) | ⭐⭐☆☆☆ | ⭐⭐⭐⭐⭐ | Da ~35 servizi immediati a stack progressivo con *promotion triggers* |
| Qualità dati & DBA engineering | ⭐⭐⭐☆☆ | ⭐⭐⭐⭐⭐ | Memoria bitemporale unificata, RLS, `halfvec`, tuning Temporal PG Visibility |
| Self-Evolution sicura | ⭐⭐⭐☆☆ | ⭐⭐⭐⭐⭐ | Introdotto Eval-First (Fase 0), Guardian indipendente e repo governance separato |

---

## 2. Cosa era già eccellente nella v1 (da preservare)

1. **Separazione tra identità/memoria/skill e pesi LLM:** è la differenza tra un giocattolo legato al modello del mese e una piattaforma che accumula valore per anni.
2. **Temporal + LangGraph:** l'integrazione ufficiale Python (`temporalio-langgraph`, GA dal 30 ottobre 2026) copre il divario reale tra prototipo agentico e esecuzione produttiva (crash recovery, retry selettivi, attese HITL a costo zero).
3. **Separazione Control Plane (Proxmox always-on) vs Intelligence Plane (Workstation GPU):** consente al sistema di schedulare, ricordare, ricevere richieste e attendere la GPU senza tenere accesa una scheda da 300W 24/7.
4. **PostgreSQL come spina dorsale applicativa:** riduce drasticamente la complessità e valorizza competenze DBA reali (transazioni ACID, RLS, backup PITR con pgBackRest).
5. **Apprendimento tramite memoria, procedure e software (Dreaming):** molto più controllabile, spiegabile, reversibile ed economico rispetto al fine-tuning continuo.
6. **Proxmox + WireGuard invece di Kubernetes:** scelta matura per un singolo operatore.

---

## 3. I 9 problemi critici risolti nella v2

### Problema 1 — "Distributed Systems Graveyard" (~35 componenti per una persona sola)
La v1 elencava: PostgreSQL, pgvector, Apache AGE, Valkey, NATS JetStream, SeaweedFS, Temporal, Langfuse, OpenBao, OPA, Forgejo, Prometheus, Grafana, OpenTelemetry, LiveKit, n8n, SearXNG, OpenHands, Basalt, llama.cpp, Open WebUI, Playwright, gVisor/Proxmox, pgBackRest, Restic, WireGuard.
A questo va aggiunto un dettaglio operativo spesso ignorato: **Langfuse v3/v4 self-hosted richiede obbligatoriamente ClickHouse (+8 GB RAM e gestione manuale dei TTL dei log), Redis/Valkey, S3 e PostgreSQL**.

**Soluzione v2:** Stack diviso in 3 livelli (MVP Fasi 0–2, Espansione Fasi 3–4, Scala Fasi 5–6). Ogni componente extra (Apache AGE, NATS, Valkey, SeaweedFS, Langfuse+ClickHouse, n8n) entra **solo al verificarsi di un trigger quantitativo misurato** ([ADR-0009](adr/0009-progressive-stack-promotion-triggers.md)).

### Problema 2 — Split-Brain di stato tra Temporal, LangGraph e PostgreSQL
Avere contemporaneamente la event history di Temporal, un checkpointer LangGraph (`PostgresSaver`) e le tabelle `execution.runs/steps` aggiornate dal codice porta inevitabilmente a stati divergenti dopo un crash o un retry.

**Soluzione v2:**
- **Temporal è l'unica Source of Truth dell'esecuzione** ([ADR-0001](adr/0001-temporal-single-source-of-truth.md)).
- LangGraph gira *dentro* Temporal tramite `temporalio-langgraph`, senza checkpointer secondario ([ADR-0002](adr/0002-langgraph-inside-temporal.md)).
- `execution.*` su PostgreSQL è un **read model CQRS** idempotente pensato solo per la dashboard Mission Control.
- Le missioni multi-giorno usano **Child Workflows per fase + `continue_as_new`** per evitare il limite di dimensione della workflow history (50k eventi / 50 MB).

### Problema 3 — Matematica della VRAM su RTX 5070 Ti (16 GB) e thrashing da swap
- **Qwen4-35B-A3B** (MoE, 3B parametri attivi, Apache 2.0) gira benissimo su 16 GB VRAM con offload degli expert in RAM di sistema (64 GB DDR5 consigliati) tramite **Basalt** (`sm_120`, NVFP4 + INT8 KV cache) o `llama.cpp` (`--cpu-moe` + engram table `--ple` su NVMe).
- **Muse Glimmer 30B** invece è un modello **denso ~30B**: a `Q4_K_M` i soli pesi richiedono ~17–18 GB → **va in OOM su 16 GB VRAM** ancora prima di allocare KV cache o vision encoder. Comprimerlo a `IQ3_XXS` con contesto 4K–8K ne degrada proprio il ragionamento e il coding per cui era stato scelto.
- Inoltre, swappare modelli ad ogni cambio agente introduce latenze di 20–60 secondi e distrugge la UX.

**Soluzione v2:**
- **Profili modello astratti** (`general`, `coder`, `reviewer`) dietro `nero-model-gateway`.
- **Single Resident Model** (`Qwen4-35B-A3B`) per il 90% del traffico interattivo; eventuale secondo modello solo in **finestre batch notturne** dopo validazione su eval reali ([ADR-0006](adr/0006-single-resident-gpu-model-and-batch-swap.md)).
- **Escape hatch cloud opzionale (off di default)**: profilo `frontier-cloud` con PII redaction e approvazione esplicita per problemi eccezionali.

### Problema 4 — Rischi dei modelli "Unbound" (abliterated) in architetture agentiche
Rimuovere le direzioni di rifiuto (abliteration) riduce la resistenza all'indirect prompt injection quando un agente legge pagine web, issue GitHub, email o log non fidati e dispone di tool.

**Soluzione v2:** Nessun modello abliterated per `nero-guardian` o agenti con tool di scrittura/rete ([ADR-0008](adr/0008-no-abliterated-models-for-privileged-agents.md)). La difesa primaria resta deterministica nel Tool Gateway + OPA, ma non si indebolisce inutilmente la difesa in profondità.

### Problema 5 — Threat Model incompleto: Indirect Prompt Injection, Lethal Trifecta, MCP Two-Hop
Il modello `L0–L4` della v1 assegnava permessi *all'agente* ma non affrontava:
- l'esecuzione di istruzioni malevole lette da web/email/issue (*Indirect Prompt Injection*);
- la **Lethal Trifecta** (accesso a dati privati + contenuto non fidato + canale di uscita);
- l'autenticazione **two-hop** dei server MCP esposti via Streamable HTTP (OAuth 2.1, RFC 8707/9728, validazione header `Origin`).

**Soluzione v2:**
- Enforcement centralizzato nel **Tool Gateway (PEP)** con **OPA (PDP)** su `Azione × Classe di rischio (R0–R5) × Taint State × Autonomia (L0–L4)`.
- **Taint Tracking**: leggere contenuto `untrusted` marca il run come *tainted* e forza `require_approval` su azioni `R3+`, bloccando la Lethal Trifecta.
- **OpenBao dynamic secrets**: credenziali effimere (es. ruoli PostgreSQL read-only con TTL 5 minuti), mai visibili all'LLM.
- **Audit append-only con hash chain SHA-256** e **Emergency Kill Switch** globale.

### Problema 6 — Self-Evolution senza Eval Harness = entropia automatizzata
Lasciare che un LLM modifichi prompt, estragga skill o apra PR di miglioramento senza benchmark riproducibili porta a regressioni silenti.

**Soluzione v2:** Introdotta la **Fase 0 (Eval-First)**: prima di costruire autonomia si costruisce una golden suite (tool calling, SQL/DBA, retrieval memoria, red-team injection). Ogni PR di `nero-evolution` passa 5 gate: `CI deterministica -> Eval Gate -> Guardian indipendente -> Approvazione & Firma umana -> Rollback automatico` ([ADR-0011](adr/0011-evals-before-autonomy-and-evolution.md)).

### Problema 7 — Proliferazione di agenti (11 subito) e Voice modellata come agente
Mantenere 11 agenti distinti dal giorno 1 moltiplica prompt, eval, permessi e complessità di routing. Inoltre, `NERO Voice` non ha logica decisionale propria: è un trasporto multimodale verso `NERO Core`.

**Soluzione v2:**
- **Agents as Data**: ogni agente è un manifest YAML ([ADR-0003](adr/0003-agents-as-declarative-manifests.md)).
- Si parte con **4 archetipi core** (`core`, `ops`, `engineer`, `guardian`); gli altri si aggiungono come manifest nelle fasi successive.
- **Voice è un canale I/O** (`LiveKit Agents` + `Silero VAD` + `Faster-Whisper` + `Qwen3-TTS`/`Piper`) che accede alla stessa sessione e memoria di `nero-core`.

### Problema 8 — Frammentazione della memoria e rischio Memory Poisoning
Sette store/tabelle separati complicano retrieval, deduplica, GDPR/diritto all'oblio e provenienza. Peggio: se un agente scrive liberamente ciò che legge sul web nella memoria condivisa, una singola pagina malevola può avvelenare permanentemente il comportamento futuro (*Memory Poisoning*).

**Soluzione v2:**
- Motore unificato bitemporale (`memory.items` + `memory.embeddings` con `halfvec(1024)` e `model_id`) + Row-Level Security per `scope` ([ADR-0007](adr/0007-unified-bitemporal-memory-engine.md)).
- Pipeline di scrittura con **quarantena obbligatoria** (`trust = 'untrusted'`), deduplica, rilevamento contraddizioni e promozione controllata.
- **Prospective memory** delegata a Temporal Schedules; **Working memory** nello stato del workflow.

### Problema 9 — Trappole DBA & Operazioni Day-2 trascurate
Da un punto di vista sistemistico e DBA, tre dettagli fanno la differenza tra una demo e un sistema 24/7:
1. **Temporal PostgreSQL Visibility Store Index Bloat:** lo schema upstream indicizza decine di colonne Search Attribute con B-tree standard che memorizzano anche i `NULL`, causando indici enormi e forte write amplification. Servono DB separato, retention aggressiva, tuning `autovacuum` e manutenzione indici parziali.
2. **Idempotenza reale dei side-effect:** Temporal garantisce *at-least-once* sulle activity; senza una tabella `security.idempotency_keys` nel Tool Gateway, un retry può duplicare email, PR o restart VM.
3. **Backup non testato = backup inesistente:** inserito un **DR Drill mensile automatizzato** su VM Proxmox pulita con target RTO < 4 ore.

---

## 4. Verifiche web effettuate (stato dicembre 2026)

Tutte le scelte tecniche chiave di questo blueprint sono state verificate su fonti aggiornate a dicembre 2026:

- **Temporal + LangGraph Python (`temporalio-langgraph`):** Public Preview luglio 2026, **GA confermata dal 30 ottobre 2026** con supporto Graph API (`StateGraph`) e Functional API (`@entrypoint`/`@task`).
- **Basalt (`jesdga95/basalt`):** confermato engine ottimizzato per Blackwell (`sm_120`/`sm_121`), API OpenAI/Anthropic-compatibile, tool calling, INT8 KV cache e offload expert MoE in RAM. Rimane un progetto con un solo maintainer principale → `llama.cpp` è fallback obbligatorio.
- **Qwen4-35B-A3B:** rilasciato open-weight (Apache 2.0) il 4 dicembre 2026; MoE 35B/3B attivi con contesto fino a 1M token (Gated DeltaNet + sparse attention), eseguibile su 16 GB VRAM con offload MoE/engram.
- **OpenHands Software Agent SDK (`OpenHands/software-agent-sdk`):** confermata architettura modulare (`openhands.sdk`, `openhands.tools`, `openhands.workspace`, `openhands.agent_server`) con sandbox Docker/remota e supporto MCP nativo.
- **Apache AGE 1.8.0:** confermato supporto a PostgreSQL 18 con RLS e `shared_preload_libraries` (ma mantenuto differito in v2 fino a trigger misurato).
- **MCP (2025/2026):** **Streamable HTTP** + **OAuth 2.1** (RFC 9728 Protected Resource Metadata + RFC 8707 Resource Indicators) sono lo standard per MCP remoti dietro Gateway.
- **Qwen3-TTS:** confermato open-source (Apache 2.0, tagli 0.6B e 1.7B), supporto italiano nativo, voice cloning 3s e streaming a bassissima latenza (~97ms first-packet).
- **Langfuse v3/v4:** confermato requisito di **ClickHouse + Redis/Valkey + S3 + PostgreSQL** per self-hosting (motivo per cui è spostato alla Fase 5).
