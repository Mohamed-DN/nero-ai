# 04 — GPU Resource Management & Model Routing

## 1. Il vincolo fisico reale: una sola RTX 5070 Ti (16 GB VRAM)

La **RTX 5070 Ti** porta vantaggi enormi (architettura Blackwell `sm_120`, supporto FP4 hardware nativo, alta banda GDDR7), ma **16 GB di VRAM** restano un confine fisico duro. Ignorarlo porta a OOM, swap su PCIe e latenze imprevedibili.

### Budget reale della VRAM (16.384 MiB)

| Voce | Consumo stimato | Note |
|---|---|---|
| Overhead OS / driver CUDA / desktop (se presente) | 0,8 – 1,5 GB | Su Linux headless scende a ~0,4 GB |
| **Budget utile per modello + KV cache + attivazioni** | **~14,5 – 15,2 GB** | Margine di sicurezza obbligatorio ≥ 1 GB |

### Confronto dei modelli candidati (dicembre 2026)

| Modello | Architettura | Peso quantizzato | Compatibilità 16 GB VRAM | Verdetto NERO v2 |
|---|---|---|---|---|
| **Qwen4-35B-A3B** (Apache 2.0) | MoE (35B tot / **3B attivi**), hybrid Gated DeltaNet + sparse attn, 1M ctx | NVFP4/DQ6_K (Basalt) o Q3_K_XL/IQ4 (llama.cpp) + **RAM MoE offload** | **Ottima** con 64 GB RAM DDR5 di sistema e contesto 32K–64K; alta velocità grazie ai soli 3B attivi | **Candidato primario residente (`general`)** |
| **Muse Glimmer 30B** | **Denso ~30B** (text + vision) | `Q4_K_M` ≈ **17,1–18,3 GB** (solo pesi); `IQ3_XXS` ≈ 10,4–14,1 GB | **Critica:** Q4 non entra in 16 GB; 3-bit + contesto 4K–8K degrada coding/reasoning e vision | **Non adottare a scatola chiusa**: testare solo dopo eval in Fase 0; preferire MoE o densi 14B–24B per `coder` |
| **Modelli "Unbound" (abliterated)** | Varianti senza refusal | Come base | Stessa VRAM, ma **sicurezza ridotta** contro prompt injection | **Vietati** su `guardian` e agenti con tool di scrittura ([ADR-0008](../adr/0008-no-abliterated-models-for-privileged-agents.md)) |
| **BGE-M3 + BGE Reranker v2 M3** | Encoder leggeri | ~1,5–2,5 GB RAM | **CPU dedicata** | Nessuna contesa VRAM |
| **Faster-Whisper + Piper / Qwen3-TTS 0.6B** | Audio STT/TTS | ~1–2 GB | **CPU di default** (Qwen3-TTS 0.6B opzionale su GPU solo in sessione voce dedicata) | Zero interferenze con LLM |

> **Nota chiave RAM workstation:** per sfruttare davvero l'offload degli expert MoE di `Qwen4-35B-A3B` su Basalt o `llama.cpp`, **64 GB di RAM di sistema** sulla workstation GPU sono il singolo upgrade più impattante dopo la GPU stessa.

---

## 2. Routing per Profili di Capacità (Model-Agnostic)

Nessun agente o workflow cita mai un nome di modello (`qwen4`, `muse`, ecc.). Ogni agente dichiara un **profilo di capacità** (`configs/model-profiles.example.yaml`):

| Profilo | Scopo | Target primario | Fallback locale | Escape Hatch Cloud *(off di default)* |
|---|---|---|---|---|
| `general` | Chat, pianificazione, ricerca, ops, reflection | `qwen4-35b-a3b` (Basalt) | `qwen4-35b-a3b` (llama.cpp) | Disabilitato |
| `coder` | Patch complesse, SQL avanzato, OpenHands | `qwen4-35b-a3b` o coder dedicato validato in Fase 0 | `qwen4-35b-a3b` (llama.cpp) | Opt-in per singolo task con approvazione + PII redaction |
| `reviewer` | Review indipendente di `nero-guardian` | Famiglia diversa da `coder` quando in batch | `general` + controlli deterministici obbligatori | Opt-in opzionale |
| `fast-classifier` | Estrazione memoria, classificazione taint/PII | Modello leggero 4B–8B su CPU/GPU o `general` | `general` | Disabilitato |
| `embed` | Vettorializzazione `memory.embeddings` | `bge-m3` (CPU) | — | Disabilitato |
| `rerank` | Reranking top-20 RRF | `bge-reranker-v2-m3` (CPU) | — | Disabilitato |

---

## 3. Strategia anti-thrashing: Single Resident + Batch Windows

Swappare continuamente modelli da 12–15 GB tra disco/RAM e GPU introduce 20–60 secondi di stallo e rovina l'interattività.

**Politica NERO ([ADR-0006](../adr/0006-single-resident-gpu-model-and-batch-swap.md)):**
1. **Fascia interattiva (giorno):** un solo modello residente (`general`) resta caldo in VRAM e serve tutti gli agenti tramite prompt/tool diversi.
2. **Finestre batch (notte o missioni engineering esplicite):** se il profilo `coder` usa un modello diverso da `general`, viene caricato una sola volta per l'intera finestra di lavoro.
3. **Preemption gentile con checkpoint:** se l'utente inizia una chat o chiamata vocale mentre è in corso una finestra batch con un altro modello, `nero-model-manager` non uccide brutalmente la richiesta: attende il completamento dello step atomico corrente (max 30–60 s), checkpointa su Temporal, scarica il modello batch e carica `general`. Al termine dell'inattività interattiva (es. 10 min), riprende il batch.

---

## 4. `nero-model-manager`: GPU Lease State Machine

Il servizio `nero-model-manager` gira sulla workstation GPU ed espone sia un'API di controllo locale sia metriche Prometheus (`gpu_vram_used_bytes`, `model_loaded`, `tokens_per_second`, `queue_depth`, `swap_count`):

```mermaid
stateDiagram-v2
    [*] --> Offline
    Offline --> Idle: workstation avviata + health OK
    Idle --> Loading: lease concesso (priority queue)
    Loading --> Serving: warmup completato (/health 200)
    Loading --> Fallback: crash / timeout Basalt -> avvia llama.cpp
    Fallback --> Serving: fallback pronto
    Serving --> Serving: richieste compatibili con modello carico
    Serving --> Draining: richiesta priorità superiore per altro modello
    Draining --> Unloading: inflight = 0 (o grace timeout)
    Unloading --> Loading: VRAM liberata -> carica nuovo modello
    Serving --> Idle: idle_timeout (es. 30 min -> risparmio energetico)
    Idle --> Offline: shutdown / sleep workstation
    Serving --> Offline: heartbeat perso (>30s)
```

### Ordine di priorità dei lease

1. `P0 — Interactive Voice` (latenza critica < 1s)
2. `P1 — Interactive Chat` (utente attivo)
3. `P2 — Active Mission Step` (missioni approvate dall'utente)
4. `P3 — Nightly Dreaming` (consolidamento, reflection, research)
5. `P4 — Model Benchmarks / Tournament` (preemptable in qualsiasi momento)

---

## 5. Dual Engine: Basalt (primario) + llama.cpp (fallback)

| Caratteristica | Basalt (`jesdga95/basalt`) | `llama.cpp` (`llama-server`) |
|---|---|---|
| Punto di forza | Kernel CUDA custom per **Blackwell `sm_120`**, NVFP4, INT8 KV cache, offload MoE velocissimo | Standard industriale, ultra-stabile, supporto immediato a nuovi formati GGUF, community enorme |
| Rischio principale | Progetto giovane, bus factor = 1 (un maintainer principale), formato `.basalt` dedicato | Meno spinto su kernel Blackwell NVFP4 custom |
| Ruolo in NERO | **Engine primario** dietro `nero-model-gateway` | **Fallback automatico** + **baseline di riferimento** per tutte le eval di Fase 0 |

### Health check & Failover automatico
`nero-model-gateway` interroga `/health` ogni 5 secondi e valida il formato JSON delle tool call:
- Se Basalt restituisce errori 5xx consecutivi, OOM o tool call malformate oltre soglia, il gateway promuove automaticamente `llama.cpp` per quel profilo e invia alert a Grafana.
- La Fase 0 misura esplicitamente **tool-calling accuracy** e **structured output validity** su entrambi gli engine prima di sceglierne i parametri di produzione.

---

## 6. Gestione Workstation Spenta & Wake-on-LAN (Opzionale)

Quando la workstation GPU è spenta:
1. I worker Temporal `gpu-*` smettono di fare polling sulle queue `gpu-general` / `gpu-coder`.
2. Il Control Plane su Proxmox continua a servire UI, memoria, ricerche web, schedulazioni e controlli deterministici.
3. Un servizio leggero su `vm-control` monitora la profondità delle queue `gpu-*`:
   - In modalità **manuale (default)**: i task restano in coda finché non accendi la workstation.
   - In modalità **WoL automatica (opzionale, es. finestra 01:00–06:00)**: se ci sono job Dreaming accodati, invia un pacchetto Wake-on-LAN; al completamento di tutti i job + 20 min di `Idle`, la workstation può rientrare in suspend/poweroff controllato.
