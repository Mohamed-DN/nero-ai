<div align="center">

# NERO AI — Architecture Blueprint

**Personal Autonomous Agent Operating System**

*Piattaforma personale, modulare, persistente, self-hosted e model-agnostic per agenti AI capaci di operare 24/7 sotto controllo deterministico.*

[![Validate Blueprint](https://github.com/Mohamed-DN/nero-ai/actions/workflows/validate-blueprint.yml/badge.svg)](https://github.com/Mohamed-DN/nero-ai/actions/workflows/validate-blueprint.yml)
[![Architecture Status](https://img.shields.io/badge/status-architecture%20blueprint%20v2-blue.svg)](#13-roadmap-con-exit-criteria)
[![Python](https://img.shields.io/badge/python-3.13%2B-3776AB.svg)](https://www.python.org/)
[![Orchestration](https://img.shields.io/badge/durable%20execution-Temporal%20%2B%20LangGraph-6366F1.svg)](docs/architecture/02-orchestration-and-state.md)
[![Database](https://img.shields.io/badge/data%20core-PostgreSQL%2018%20%2B%20pgvector-336791.svg)](database/README.md)
[![Security](https://img.shields.io/badge/policy-OPA%20%2B%20OpenBao%20%2B%20Zero--Trust-DC2626.svg)](docs/architecture/05-security-and-governance.md)
[![License](https://img.shields.io/badge/license-Apache%202.0-green.svg)](LICENSE)

</div>

---

## Cos'è questo repository

Questo repository contiene l'**architettura completa e ingegnerizzata (v2)** di **NERO AI**: un sistema operativo personale per agenti autonomi pensato per girare su infrastruttura **Proxmox self-hosted** abbinata a una **workstation GPU singola (RTX 5070 Ti 16 GB)**.

Non è una lista di tecnologie o una collezione di script Python: è un **blueprint di platform engineering** completo di:

- **[Valutazione critica e miglioramenti v1 → v2](docs/evaluation-and-improvements.md)** — analisi onesta dei punti di forza, dei 9 rischi strutturali risolti e dei trade-off.
- **[8 documenti architetturali di dettaglio](docs/architecture/01-system-overview.md)** — topologia, stato/CQRS, memoria bitemporale, GPU/VRAM, sicurezza/threat model, dreaming/evolution, voce, DBA & operations.
- **[12 Architecture Decision Records (ADR)](docs/adr/README.md)** — ogni scelta critica documentata con contesto, alternative scartate e conseguenze.
- **[Migrazioni SQL PostgreSQL 18 pronte](database/migrations/)** — memoria unificata bitemporale, `halfvec` + FTS + RRF, Row-Level Security, audit log append-only con hash chain SHA-256.
- **[Policy OPA Rego + test suite](policies/)** — controllo per azione, classe di rischio (`R0–R5`), livello autonomia (`L0–L4`), *taint tracking*, blocco *Lethal Trifecta* e kill switch.
- **[Manifest dichiarativi e JSON Schema](agents/)** — agenti e skill definiti come *dati versionati*, non codice monolitico.
- **[Blueprint infrastrutturali & Runbook](infrastructure/)** — Docker Compose progressivi (Fase 1 & 2), topologia Proxmox/VLAN, config Basalt, kill switch e Disaster Recovery drill.

> **Principio cardine:** *il modello propone, la piattaforma dispone.*
> Personalità, memoria, competenze, policy e missioni appartengono alla piattaforma e sopravvivono a qualunque sostituzione del modello LLM.

---

## Indice rapido

1. [Sintesi della valutazione architetturale](#1-sintesi-della-valutazione-architetturale)
2. [Principi non negoziabili](#2-principi-non-negoziabili)
3. [Architettura a piani (Master Blueprint)](#3-architettura-a-piani-master-blueprint)
4. [Single Source of Truth: chi possiede cosa](#4-single-source-of-truth-chi-possiede-cosa)
5. [Roster incrementale degli agenti](#5-roster-incrementale-degli-agenti)
6. [Realtà hardware 16 GB VRAM e GPU Lease Manager](#6-realtà-hardware-16-gb-vram-e-gpu-lease-manager)
7. [Memoria permanente bitemporale](#7-memoria-permanente-bitemporale)
8. [Sicurezza Zero-Trust, Taint Tracking e Governance](#8-sicurezza-zero-trust-taint-tracking-e-governance)
9. [Dreaming, Skill Factory ed Eval-Gated Evolution](#9-dreaming-skill-factory-ed-evolution)
10. [Infrastruttura Proxmox + GPU Workstation](#10-infrastruttura-proxmox--gpu-workstation)
11. [Stack progressivo: MVP vs Target con trigger misurati](#11-stack-progressivo-mvp-vs-target-con-trigger-misurati)
12. [Struttura del repository](#12-struttura-del-repository)
13. [Roadmap con Exit Criteria (Fasi 0–6)](#13-roadmap-con-exit-criteria-fasi-06)
14. [Navigazione completa dei documenti](#14-navigazione-completa-dei-documenti)
15. [Riferimenti verificati](#15-riferimenti-verificati)

---

## 1. Sintesi della valutazione architetturale

La proposta iniziale ha basi strategiche eccellenti (indipendenza dal modello, Temporal + LangGraph, PostgreSQL centrale, separazione GPU / control plane, learning tramite memoria/software anziché fine-tuning continuo, Proxmox invece di Kubernetes). Tuttavia, portata così com'è in produzione da un solo operatore, presentava **9 criticità strutturali** che questa architettura v2 risolve alla radice:

| # | Problema nella v1 | Soluzione nella v2 | Approfondimento |
|---|---|---|---|
| 1 | **~35+ componenti simultanei** (inclusa la dipendenza nascosta ClickHouse di Langfuse v3/v4) → paralisi operativa | **Stack progressivo a 3 tier** con *promotion trigger* quantitativi | [Operations & DBA](docs/architecture/08-operations-and-dba-notes.md) · [ADR-0009](docs/adr/0009-progressive-stack-promotion-triggers.md) |
| 2 | **Split-brain di stato** tra Temporal, LangGraph checkpointer e `execution.*` su PostgreSQL | **Single Source of Truth**: Temporal possiede l'esecuzione (`temporalio-langgraph`), `execution.*` è solo read-model CQRS | [Orchestration](docs/architecture/02-orchestration-and-state.md) · [ADR-0001](docs/adr/0001-temporal-single-source-of-truth.md) |
| 3 | **16 GB VRAM vs modello denso 30B** (`Muse Glimmer 30B` a Q4 richiede ~17–18 GB prima del KV cache) + thrashing da swap | **Un modello MoE residente** (`Qwen4-35B-A3B` via Basalt + RAM offload) + secondo modello solo in finestre batch dopo benchmark | [GPU & Routing](docs/architecture/04-gpu-and-model-routing.md) · [ADR-0006](docs/adr/0006-single-resident-gpu-model-and-batch-swap.md) |
| 4 | **Rischio modelli "Unbound" (abliterated)** su agenti con tool/review → esposizione a prompt injection | **Divieto** di modelli abliterated per Guardian e agenti con scrittura; sicurezza spostata nel Tool Gateway + OPA | [Security](docs/architecture/05-security-and-governance.md) · [ADR-0008](docs/adr/0008-no-abliterated-models-for-privileged-agents.md) |
| 5 | **Permessi per agente e assenza di threat model** (prompt injection indiretta, *Lethal Trifecta*, MCP two-hop auth) | **Tool Gateway (PEP)** + **OPA (PDP)** su `Azione × Rischio (R0–R5) × Taint × Autonomia (L0–L4)` + OAuth 2.1 + OpenBao TTL brevi | [Security](docs/architecture/05-security-and-governance.md) · [tools.rego](policies/tools.rego) |
| 6 | **Self-Evolution senza eval harness** → entropia e deriva silente di prompt e skill | **Fase 0 Eval-First**: nessun prompt, modello o skill entra in produzione senza superare eval + Guardian + firma | [Evolution](docs/architecture/06-dreaming-skills-evolution.md) · [ADR-0011](docs/adr/0011-evals-before-autonomy-and-evolution.md) |
| 7 | **11 agenti dal giorno 1** + Voice modellata come agente | **Agenti come manifest dichiarativi**; si parte con **4 archetipi** (`core`, `engineer`, `ops`, `guardian`); Voice è un **canale I/O** | [Agent Manifests](agents/) · [Voice](docs/architecture/07-voice-and-presence.md) |
| 8 | **7 tabelle memoria separate** esposte a *memory poisoning* | **Motore unificato bitemporale** (`memory.items` + `halfvec(1024)` + `model_id` + `trust` + quarantena + RLS) | [Memory](docs/architecture/03-memory-and-knowledge.md) · [002_memory.sql](database/migrations/002_memory_and_knowledge.sql) |
| 9 | **Trappole DBA trascurate**: index bloat del Temporal PG Visibility store (NULL keys), idempotenza, kill switch, DR non testato | **DBA Playbook dedicato**, idempotency keys nel Tool Gateway, Emergency Kill Switch, DR drill mensile < 4h RTO | [DBA Notes](docs/architecture/08-operations-and-dba-notes.md) · [Runbooks](docs/runbooks/) |

> Leggi il report completo della valutazione in [docs/evaluation-and-improvements.md](docs/evaluation-and-improvements.md).

---

## 2. Principi non negoziabili

| # | Principio | Applicazione concreta |
|---|---|---|
| **P1** | **Model-Agnostic by Construction** | Gli agenti richiedono *profili* (`general`, `coder`, `reviewer`), mai nomi di modello hardcoded. |
| **P2** | **Durable by Default** | Ogni task più lungo di una richiesta HTTP è un workflow Temporal con retry, timeout e segnali umani. |
| **P3** | **Agents as Data** | Un agente è un file `agent.yaml` validato da JSON Schema (prompt, tool, scope memoria, budget, eval). |
| **P4** | **Deny by Default & Separation of Powers** | Chi propone non autorizza; chi scrive codice non lo approva; NERO non ha permessi di scrittura sul repo di governance. |
| **P5** | **Evals Before Evolution** | Ogni modifica a prompt, skill o modello è bloccata se peggiora la golden suite o i test red-team. |
| **P6** | **Boring Tech First** | Ogni nuovo servizio distribuito entra solo al superamento di un *promotion trigger* misurato. |
| **P7** | **Idempotency Everywhere** | Ogni side-effect passa una `idempotency_key` deterministica nel Tool Gateway: i retry non creano duplicati. |
| **P8** | **Provenance, Trust & Forgetting** | Ogni memoria registra origine, livello di fiducia (`user`/`verified`/`internal`/`untrusted`), validità temporale e diritto all'oblio. |
| **P9** | **Hard Personal / Corporate Air-Gap** | Zero credenziali, zero documenti e zero rotte di rete verso ambienti aziendali esterni. |

---

## 3. Architettura a piani (Master Blueprint)

```mermaid
flowchart TB
    subgraph IX["Interaction Plane (Multi-Device)"]
        WEB["Web UI / Mission Control"]
        CLI["nero-cli"]
        VOICE["Voice Channel<br/>(LiveKit + Silero VAD + Whisper + TTS)"]
        NOTIF["Briefing & Alerting"]
    end

    subgraph CP["Control Plane (Proxmox — Always-On 24/7)"]
        API["nero-api<br/>(FastAPI + AuthN)"]
        TMP["Temporal Server<br/>(Durable Workflows & Schedules)"]
        WRK["CPU Agent Workers<br/>(LangGraph via temporalio-langgraph)"]
    end

    subgraph TP["Tool & Policy Plane (Zero-Trust PEP/PDP)"]
        TGW["Tool / MCP Gateway<br/>(PEP + Idempotency + Taint + Kill Switch)"]
        OPA["Open Policy Agent<br/>(PDP — Bundle firmati)"]
        APPR["Approval Service<br/>(Temporal Signals)"]
        MCP["MCP Servers<br/>(Streamable HTTP + OAuth 2.1)"]
        SBX["Ephemeral Sandboxes<br/>(Proxmox VM / gVisor + Egress Proxy)"]
    end

    subgraph IP["Intelligence Plane (Workstation RTX 5070 Ti — On-Demand)"]
        MGW["nero-model-gateway<br/>(OpenAI-compatible Routing)"]
        MM["nero-model-manager<br/>(GPU Lease FSM & Preemption)"]
        BAS["Basalt (sm_120 Primario)"]
        LCPP["llama.cpp (Fallback & Eval Baseline)"]
        GWRK["GPU Temporal Workers<br/>(Queues: gpu-general, gpu-coder)"]
    end

    subgraph DP["Data & Governance Plane"]
        PG[("PostgreSQL 18<br/>nero | temporal | forgejo")]
        OBJ[("Artefact Store<br/>FS + Hash -> SeaweedFS")]
        GIT["Forgejo<br/>(nero-ai repo)"]
        GOV["Governance Repo<br/>(nero-governance — Read-Only per NERO)"]
    end

    subgraph SEC["Security & Observability"]
        BAO["OpenBao<br/>(Dynamic Short-TTL Secrets)"]
        AUD["Tamper-Evident Audit<br/>(Append-Only SHA-256 Hash Chain)"]
        OTEL["OpenTelemetry -> Prometheus/Grafana<br/>(+ Langfuse in Fase 5)"]
    end

    IX --> API
    API --> TMP
    TMP <--> WRK
    TMP <--> GWRK
    WRK --> MGW
    GWRK --> MGW
    MGW --> MM
    MM --> BAS
    MM --> LCPP
    WRK --> TGW
    TGW --> OPA
    OPA -.-> GOV
    TGW --> APPR
    APPR -.-> TMP
    TGW --> BAO
    TGW --> AUD
    TGW --> MCP
    MCP --> SBX
    MCP --> GIT
    WRK --> PG
    WRK --> OBJ
    TMP --> PG
    WRK -.-> OTEL
    TGW -.-> OTEL
```

### Flusso di esecuzione di una Tool Call (PEP / PDP / Taint / OpenBao)

```mermaid
sequenceDiagram
    participant LLM as Agente (LangGraph Node)
    participant ACT as Temporal Activity
    participant GW as Tool Gateway (PEP)
    participant OPA as OPA (PDP)
    participant HUM as Admin (HITL)
    participant BAO as OpenBao
    participant MCP as MCP Server / Sandbox
    participant AUD as Audit Hash-Chain

    LLM->>ACT: propone tool_call(tool, args)
    ACT->>GW: call + run_id + taint_level + idempotency_key
    GW->>GW: verifica kill_switch, schema args, cache idempotenza
    GW->>OPA: valuta {agent, action, risk_class, target, taint, budgets}
    OPA-->>GW: allow | deny | require_approval
    alt require_approval
        GW->>HUM: richiesta con diff, motivazione, blast radius
        HUM-->>GW: approve / reject (via Temporal Signal)
    end
    GW->>BAO: richiedi credenziale dinamica (TTL 5m, scope minimo)
    BAO-->>GW: credenziale effimera
    GW->>MCP: esegue azione (OAuth 2.1 + Resource Indicator)
    MCP-->>GW: output + metadata
    GW->>GW: marca output con trust_level (aggiorna taint se untrusted)
    GW->>AUD: append evento firmato (prev_hash -> curr_hash)
    GW-->>ACT: risultato normalizzato
```

---

## 4. Single Source of Truth: chi possiede cosa

| Dominio | Unico proprietario (Source of Truth) | Proiezioni / Note |
|---|---|---|
| Stato di missioni, step, retry, attese umane | **Temporal** (`event history`) | `execution.*` in PostgreSQL è un **read model CQRS** per la UI |
| Ragionamento interno a una fase | **LangGraph** dentro Temporal (`temporalio-langgraph`) | Nessun checkpointer LangGraph separato in produzione |
| Memoria, identità, registry skill/modelli, audit | **PostgreSQL 18** (`nero` DB) | Indici vettoriali `halfvec` + FTS `tsvector` nello stesso cluster |
| Codice, prompt, agent manifest, skill | **Git (`nero-ai` su Forgejo)** | Le tabelle DB indicizzano solo versioni pubblicate/firmate |
| Policy OPA, chiavi di firma, matrice permessi | **Git (`nero-governance`, repo separato)** | NERO ha accesso **0** in scrittura; bundle firmati |
| Artefatti pesanti (patch, log, audio, PDF) | **Object / Artefact Store** | In PostgreSQL solo URI + SHA-256 + metadata |
| Segreti e credenziali DB/API | **OpenBao** | Mai in `.env` di produzione, DB, log o prompt |

---

## 5. Roster incrementale degli agenti

Gli agenti sono **manifest YAML versionati** ([vedi `agents/`](agents/)), non sottoprogetti di codice. Si parte con **4 archetipi ad alto impatto** e si espande solo quando le eval e la governance sono solide:

| Fase | Agente | Profilo modello | Responsabilità chiave |
|---|---|---|---|
| **MVP (Fase 1–3)** | `nero-core` | `general` | Interfaccia principale, conversazione, decomposizione missioni, delega |
| **MVP (Fase 2–3)** | `nero-ops` | `general` / `coder` | Unisce Operator + DBA in **sola lettura (R1)** su Proxmox, Linux, PostgreSQL, Oracle; propone runbook |
| **MVP (Fase 3)** | `nero-engineer` | `coder` | Sviluppo autonomo via **OpenHands SDK** in sandbox isolata, branch, test, PR su Forgejo |
| **MVP (Fase 3)** | `nero-guardian` | `reviewer` *(famiglia diversa da coder)* | **Prima deterministico** (pytest, ruff, SAST, secret scan, OPA), poi review LLM indipendente |
| Fase 3–4 | `nero-researcher` | `general` | Ricerca web (SearXNG), paper, CVE, confronto tecnologie con citazioni verificate |
| Fase 4 | `nero-secretary` | `general` | Calendario, promemoria, scadenze, triaging notifiche (R4 per invii esterni) |
| Fase 5 | `nero-librarian` | `general` | Consolidamento memoria notturno, deduplica, risoluzione conflitti, obsolescenza |
| Fase 5–6 | `nero-evolution` | `coder` | Proposta di nuove skill, benchmark modelli e PR di miglioramento su `nero-ai` |
| Fase 6 | `nero-professor` | `general` | Piano di studio, esercizi mirati, verifica apprendimento |
| *Canale I/O* | `nero-voice` | STT / TTS | **Non è un agente**: trasporto audio multi-device collegato alla stessa sessione/memoria di `nero-core` |

---

## 6. Realtà hardware 16 GB VRAM e GPU Lease Manager

Con una **RTX 5070 Ti (16 GB VRAM, Blackwell `sm_120`)** il vero nemico non è la velocità di inferenza ma l'**OOM sul KV cache** e lo **swap continuo tra modelli**.

- **Modello primario residente (`general`)**: **Qwen4-35B-A3B** (open-weight Apache 2.0, MoE 35B totali / 3B attivi, architettura ibrida Gated DeltaNet + sparse attention). Con **Basalt** (NVFP4/DQ6_K + INT8 KV cache + offload expert su 64 GB DDR5 RAM) o `llama.cpp` (`--cpu-moe`, engram table su NVMe), gira stabilmente in 16 GB VRAM con finestra operativa 32K–64K token.
- **Attenzione a modelli densi 30B (es. Muse Glimmer 30B)**: a `Q4_K_M` i soli pesi occupano ~17–18 GB → **non entra in 16 GB** senza scendere a 3-bit (`IQ3_XXS`) e 4K–8K contesto, con perdita sensibile su coding/reasoning. Qualunque modello secondario (`coder` / `reviewer`) va validato in Fase 0 sul benchmark NERO (es. modelli MoE o densi 14B–24B che entrino in 16 GB con almeno 32K contesto).
- **Politica anti-thrashing**: un solo modello residente durante il giorno; swap verso il profilo `coder` solo in **finestre batch dedicate** (notte o missioni engineering lunghe), coordinato da **`nero-model-manager`** tramite una macchina a stati con **lease e preemption checkpointata su Temporal**.
- **Workstation spenta**: il worker GPU si connette in **pull** alle queue `gpu-*` di Temporal. Se la workstation è spenta, il Control Plane su Proxmox continua a lavorare e accoda le activity GPU (con supporto opzionale **Wake-on-LAN**).
- **Escape hatch cloud opzionale (off di default)**: profilo `frontier-cloud` attivabile solo per singole missioni ad alta complessità con approvazione umana e PII scrubbing obbligatorio.

> Dettagli completi, tabelle VRAM e FSM di preemption in [docs/architecture/04-gpu-and-model-routing.md](docs/architecture/04-gpu-and-model-routing.md).

---

## 7. Memoria permanente bitemporale

Le **7 tipologie cognitive** (Working, Episodic, Semantic, Procedural, Personal, Prospective, Reflective) restano la tassonomia logica, ma convergono in un **modello fisico pulito** su PostgreSQL 18:

- **Working Memory** → stato del grafo/workflow in Temporal (non in tabella DB).
- **Episodic / Semantic / Personal / Reflective** → `memory.items` unificata con `kind`, **bitemporalità** (`valid_from`/`valid_to` vs `recorded_at`), **`trust`** (`user`, `verified`, `internal`, `untrusted`), `confidence`, `scope` protetto da **Row-Level Security**, e soft-delete + purge reale.
- **Embeddings** → `memory.embeddings` con `halfvec(1024)` (metà RAM per indice HNSW rispetto a `vector`) e chiave `(item_id, model_id)` per re-embedding progressivo a zero downtime.
- **Procedural Memory** → `skills.*` versionate e firmate in Git (con bozze in `memory.items`).
- **Prospective Memory** → compilata in **Temporal Schedules** (non polling manuale).
- **Retrieval ibrido** → FTS (`tsvector`) + vettoriale (`halfvec` HNSW) → **Reciprocal Rank Fusion (RRF)** in SQL → BGE Reranker v2 M3 (CPU) → citazione obbligatoria della provenienza.
- **Anti Memory-Poisoning** → nessun agente scrive direttamente in memoria condivisa: ogni estrazione entra in **quarantena** (`untrusted`) e viene consolidata/promossa con controllo conflitti.

> Schema SQL eseguibile in [database/migrations/002_memory_and_knowledge.sql](database/migrations/002_memory_and_knowledge.sql).

---

## 8. Sicurezza Zero-Trust, Taint Tracking e Governance

La sicurezza di un agente autonomo non risiede nel system prompt ma nell'**architettura di enforcement**:

1. **Classi di rischio per azione (`R0–R5`) × Autonomia (`L0–L4`)**:
   - `R0` lettura locale · `R1` lettura esterna · `R2` scrittura in sandbox · `R3` scrittura reversibile reale · `R4` irreversibile / alto impatto (sempre HITL) · `R5` governance/policy/segreti (**sempre `deny`** per qualunque agente).
2. **Taint Tracking contro Prompt Injection indiretta**:
   - Appena un run legge contenuto `untrusted` (web, email, issue, repo esterni), il contesto viene marcato `tainted = true`. Un run *tainted* non può eseguire azioni `R3+` o esfiltrazione senza approvazione umana esplicita.
3. **Blocco della "Lethal Trifecta"**:
   - OPA vieta che nello stesso run coesistano *lettura dati privati* + *input non fidato* + *egress non in allowlist*.
4. **Credenziali dinamiche & MCP Two-Hop**:
   - L'agente non vede mai password o token. Il Tool Gateway ottiene credenziali effimere (TTL 5 min, es. ruoli PostgreSQL read-only dinamici) da **OpenBao** e parla con server MCP remoti via **Streamable HTTP + OAuth 2.1 (RFC 8707/9728)**.
5. **Audit Tamper-Evident + Emergency Kill Switch**:
   - Ogni chiamata tool è registrata in una tabella append-only con **hash chain SHA-256** replicata fuori dal DB; un singolo comando attiva il kill switch globale nel Tool Gateway.
6. **Governance separata**:
   - Il repository `nero-governance` (policy Rego, chiavi pubbliche di firma, limiti) è fisicamente separato da `nero-ai` e non scrivibile da alcun token NERO.

> Vedi [docs/architecture/05-security-and-governance.md](docs/architecture/05-security-and-governance.md) e le policy eseguibili in [policies/tools.rego](policies/tools.rego).

---

## 9. Dreaming, Skill Factory ed Evolution

La notte (tramite **Temporal Schedules**, interrompibili se richiedi la GPU) NERO esegue una pipeline deterministica di miglioramento tramite **memoria, procedure e software**:

1. **01:00 Consolidamento memoria** → estrazione candidati, deduplica, rilevamento contraddizioni in quarantena.
2. **02:00 Reflection** → analisi dei run falliti o corretti → lezioni strutturate con provenienza.
3. **03:00 Skill Extraction** → procedure riuscite ripetutamente trasformate in bozze di skill versionate (JSON Schema I/O, permessi espliciti, test).
4. **04:00 Research** → monitoraggio release, CVE, paper pertinenti ai tuoi progetti.
5. **05:00 Evolution** → sviluppo in branch Git isolato dentro sandbox + esecuzione test + eval regression suite.
6. **07:00 Morning Briefing** → report sintetico (testo o voce) con risultati, PR pronte e approvazioni pendenti.

**Nessuna auto-modifica va mai in produzione da sola**: ogni PR di Evolution deve superare `CI deterministica -> Eval Gate -> Guardian indipendente -> Approvazione & Firma umana`.

---

## 10. Infrastruttura Proxmox + GPU Workstation

```mermaid
flowchart LR
    subgraph PVE["Proxmox VE (Always-On)"]
        direction TB
        V1["vm-control (VLAN core)<br/>nero-api, Temporal, CPU workers,<br/>Tool Gateway, OPA"]
        V2["vm-data (VLAN core)<br/>PostgreSQL 18 + pgvector,<br/>Artefact Store, pgBackRest"]
        V3["vm-sec (VLAN mgmt)<br/>OpenBao, Forgejo + Runner"]
        V4["vm-obs (VLAN core)<br/>Prometheus, Grafana, OTel<br/>(+ Langfuse Fase 5)"]
        V5["sandbox-* (VLAN sandbox)<br/>VM/gVisor effimere + Egress Proxy"]
    end

    subgraph WS["Workstation GPU (VLAN gpu — On-Demand)"]
        GPU["RTX 5070 Ti 16 GB + 64 GB RAM<br/>Basalt / llama.cpp<br/>model-manager + Temporal gpu-* worker"]
    end

    DEV["PC / Smartphone"] -- "WireGuard (VLAN remote)" --> V1
    GPU -- "Temporal Pull (TLS)" --> V1
    V1 --> V2
    V1 --> V3
    V1 --> V5
    V1 -.-> V4
```

> Topologia dettagliata, matrice firewall VLAN e dimensionamento hardware in [infrastructure/proxmox/topology.md](infrastructure/proxmox/topology.md).

---

## 11. Stack progressivo: MVP vs Target con trigger misurati

| Layer | MVP (Fasi 0–2) | Target (quando giustificato) | Promotion Trigger (quando attivarlo) |
|---|---|---|---|
| Runtime & Packaging | Python 3.13 + `uv` workspace | — | Giorno 0 |
| API & Contratti | FastAPI + Pydantic v2 | — | Giorno 1 |
| Orchestration | LangGraph + Temporal (`temporalio-langgraph`) | — | Fase 2 |
| Inference | Basalt (`sm_120`) + `llama.cpp` | + opt-in Cloud Escape Hatch | Giorno 0 (benchmark) |
| Database & Vector | PostgreSQL 18 + `pgvector` (`halfvec`) + FTS | + `pgvectorscale` / Apache AGE | >5M vettori oppure query grafo ≥4 hop >50ms p95 |
| Cache | Nessuna (PostgreSQL + in-memory) | Valkey | Latenza misurata o prerequisito Langfuse |
| Event Bus | Temporal + PG transactional outbox | NATS JetStream | Multi-consumer asincroni / integrazione IoT-Home Assistant |
| Object Storage | Filesystem + content-addressed SHA-256 | SeaweedFS (S3-compatibile) | >200 GB artefatti o prerequisito Langfuse v3+ |
| Coding Agent | OpenHands Software Agent SDK (Docker) | Workspace remoto Proxmox VM | Fase 3 |
| Tools & Security | MCP (Streamable HTTP) + Tool Gateway + OPA + OpenBao | + OAuth 2.1 + Bundle Signing | Fase 2–3 |
| Observability | OpenTelemetry + Prometheus + Grafana | + Langfuse v3/v4 *(richiede ClickHouse!)* | >100 run/giorno e necessità dataset/prompt UI |
| Automazioni | Temporal Schedules | + n8n | Integrazioni SaaS rapide no-code |
| Voice | Faster-Whisper + Piper (CPU) | + LiveKit Agents + Silero VAD + Qwen3-TTS + openWakeWord | Fase 4 |
| Backup & DR | pgBackRest + Restic (3-2-1 cifrato) | + DR restore drill mensile automatizzato | Fase 1 (backup), Fase 2 (drill) |

---

## 12. Struttura del repository

```text
nero-ai/
├── README.md                          # Master blueprint (questo file)
├── docs/
│   ├── evaluation-and-improvements.md # Audit v1 -> v2
│   ├── roadmap.md                     # Fasi 0-6 con exit criteria
│   ├── architecture/                  # 8 documenti di design approfonditi
│   ├── adr/                           # 12 Architecture Decision Records
│   └── runbooks/                      # Kill switch & Disaster Recovery drill
├── database/
│   ├── README.md                      # Guida schema + DBA tuning (incluso Temporal Visibility)
│   └── migrations/                    # 001..004 SQL eseguibili per PostgreSQL 18
├── policies/                          # Policy OPA Rego + test suite (da separare in nero-governance)
├── agents/                            # JSON Schema + manifest YAML (core, engineer, ops, guardian)
├── skills/                            # JSON Schema + esempio skill firmata (postgres-health-check)
├── configs/                           # Basalt v2, model-profiles, .env.example
└── infrastructure/
    ├── compose/                       # Docker Compose Fase 1 & Fase 2
    └── proxmox/                       # Topologia VM, VLAN, firewall, WoL
```

*(Quando inizierà l'implementazione del codice applicativo in Fase 1, si aggiungeranno `apps/` e `packages/` come workspace `uv`, mantenendo intatta questa separazione).*

---

## 13. Roadmap con Exit Criteria (Fasi 0–6)

Ogni fase produce una **vertical slice dimostrabile**, non solo container accesi:

| Fase | Nome | Exit Criterion verificabile |
|---|---|---|
| **0** | **Eval-First & Hardware Truth** | Benchmark documentato Basalt vs `llama.cpp` su RTX 5070 Ti (tok/s, VRAM, tool-calling accuracy su 50 task golden + test prompt injection) |
| **1** | **Foundation & Memory Core** | `nero-core` chatta via UI, salva/recupera memoria ibrida RRF con provenienza su PostgreSQL 18 e supera il primo backup+restore |
| **2** | **Durable Agents & Zero-Trust** | Kill del worker Temporal a metà missione → ripresa senza side-effect duplicati; OPA blocca azioni R4/R5 e run *tainted*; `nero-ops` R1 operativo |
| **3** | **Autonomous Engineering** | `nero-engineer` (OpenHands in sandbox) apre una PR reale su Forgejo; `nero-guardian` blocca automaticamente PR con test falliti o secret leak |
| **4** | **Voice & Multi-Device Presence** | Conversazione iniziata sul PC continuata vocalmente su smartphone via WireGuard; barge-in funzionante; `nero-secretary` attivo |
| **5** | **Dreaming & Skill Factory** | Pipeline notturna estrae una skill da procedure riuscite, la testa con eval, apre PR e dopo firma umana la promuove ad `active` |
| **6** | **Self-Evolution & Full OS** | Mission Control completo, `nero-evolution` operativo entro eval gate, **DR drill completo su hardware pulito < 4 ore RTO** |

> Piano dettagliato settimana-per-fase e metriche in [docs/roadmap.md](docs/roadmap.md).

---

## 14. Navigazione completa dei documenti

- **Audit & Strategia:** [Valutazione critica v1 → v2](docs/evaluation-and-improvements.md) · [Roadmap Fasi 0–6](docs/roadmap.md)
- **Architettura:**
  - [01 — System Overview & Trust Boundaries](docs/architecture/01-system-overview.md)
  - [02 — Orchestration, Temporal + LangGraph & State](docs/architecture/02-orchestration-and-state.md)
  - [03 — Unified Bitemporal Memory & Knowledge](docs/architecture/03-memory-and-knowledge.md)
  - [04 — GPU Resource Management & Model Routing](docs/architecture/04-gpu-and-model-routing.md)
  - [05 — Security, Threat Model & Governance](docs/architecture/05-security-and-governance.md)
  - [06 — Dreaming, Skill Factory & Self-Evolution](docs/architecture/06-dreaming-skills-evolution.md)
  - [07 — Voice & Multi-Device Presence](docs/architecture/07-voice-and-presence.md)
  - [08 — Operations, Scaling Triggers & DBA Playbook](docs/architecture/08-operations-and-dba-notes.md)
- **Decisioni:** [Indice ADR (0001–0012)](docs/adr/README.md)
- **Artefatti concreti:** [SQL Migrations](database/migrations/) · [OPA Policies & Tests](policies/) · [Agent Manifests](agents/) · [Skill Schema](skills/) · [Configs](configs/) · [Docker Compose & Proxmox](infrastructure/)
- **Operatività:** [Runbook Emergency Kill Switch](docs/runbooks/emergency-kill-switch.md) · [Runbook Disaster Recovery Drill](docs/runbooks/disaster-recovery-drill.md)

---

## 15. Riferimenti verificati

- **Temporal + LangGraph Python Integration** (`temporalio-langgraph`, GA ottobre 2026): [temporalio/samples-python](https://github.com/temporalio/samples-python) · [Temporal Docs](https://docs.temporal.io)
- **LangGraph**: [langchain-ai/langgraph](https://github.com/langchain-ai/langgraph)
- **OpenHands Software Agent SDK**: [OpenHands/software-agent-sdk](https://github.com/OpenHands/software-agent-sdk)
- **Basalt (Blackwell `sm_120` Inference Engine)**: [jesdga95/basalt](https://github.com/jesdga95/basalt)
- **llama.cpp**: [ggml-org/llama.cpp](https://github.com/ggml-org/llama.cpp)
- **PostgreSQL + pgvector + pgvectorscale + Apache AGE**: [pgvector](https://github.com/pgvector/pgvector) · [pgvectorscale](https://github.com/timescale/pgvectorscale) · [Apache AGE](https://github.com/apache/age)
- **Model Context Protocol (Streamable HTTP & OAuth 2.1)**: [modelcontextprotocol.io](https://modelcontextprotocol.io)
- **Open Policy Agent (OPA)**: [open-policy-agent/opa](https://github.com/open-policy-agent/opa)
- **OpenBao**: [openbao/openbao](https://github.com/openbao/openbao)
- **LiveKit Agents & Qwen3-TTS**: [livekit/agents](https://github.com/livekit/agents) · [QwenLM/Qwen3-TTS](https://github.com/QwenLM/Qwen3-TTS)
- **Langfuse**: [langfuse/langfuse](https://github.com/langfuse/langfuse)
- **Forgejo / SearXNG / pgBackRest / Restic**: [Forgejo](https://forgejo.org) · [SearXNG](https://github.com/searxng/searxng) · [pgBackRest](https://pgbackrest.org) · [Restic](https://restic.net)
