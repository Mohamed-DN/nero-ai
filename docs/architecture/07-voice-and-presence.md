# 07 — Voice & Multi-Device Presence

## 1. Voice è un Canale I/O, non un Agente

Nella v1 `NERO Voice` era elencato come uno degli 11 agenti. In realtà non ha un ruolo decisionale autonomo: **è il trasporto vocale verso `nero-core`**.

Questa semplificazione porta due vantaggi immediati:
1. **Continuità reale tra dispositivi:** puoi iniziare una sessione via chat dal PC, uscire di casa e continuarla a voce dallo smartphone via WireGuard — entrambi parlano allo stesso `conversation_id` e alla stessa memoria utente.
2. **Stesse garanzie di sicurezza:** ogni richiesta vocale che implica tool call passa esattamente dalla stessa pipeline `nero-api → Temporal → Tool Gateway → OPA` della chat testuale. Un comando vocale `R4` (es. "approva il merge" o "riavvia il database") richiede comunque conferma esplicita (es. codice/push notification su app, mai solo audio in ambiente rumoroso).

---

## 2. Pipeline Vocale (LiveKit Agents + Open-Source Local Stack)

```mermaid
flowchart LR
    MIC["Microfono<br/>(PC / Smartphone via WireGuard)"] --> WK["Wake Word locale<br/>(openWakeWord — opzionale)"]
    WK --> LK["LiveKit Server<br/>(WebRTC self-hosted)"]
    LK --> VAD["Silero VAD + Turn Detection<br/>(CPU)"]
    VAD --> STT["Faster-Whisper<br/>(CTranslate2 — CPU int8)"]
    STT --> CORE["nero-api -> nero-core<br/>(Sessione & Memoria condivise)"]
    CORE --> TTS["Streaming TTS<br/>(Piper CPU / Qwen3-TTS 0.6B)"]
    TTS --> LK
    LK --> SPK["Altoparlante<br/>(con Barge-in)"]
```

### Componenti verificati (2026)

| Funzione | Scelta MVP (Fase 4a — Zero contesa GPU) | Scelta Avanzata (Fase 4b) | Note hardware |
|---|---|---|---|
| **Transport & Barge-in** | Push-to-talk WebRTC / HTTP streaming | **LiveKit Server + `livekit-agents`** | Gestione nativa barge-in (interruzione mentre NERO parla) |
| **Wake Word** | Push-to-talk | **openWakeWord** (sul client/edge) | Evita streaming audio continuo 24/7 verso il server |
| **Voice Activity Detection** | **Silero VAD** (CPU) | Silero VAD + LiveKit turn detection | Precaricato all'avvio del worker per azzerare cold start |
| **Speech-to-Text (STT)** | **Faster-Whisper** (`small`/`medium`, CPU `int8`) | Faster-Whisper (`large-v3-turbo` su GPU solo in lease voce) | Supporto italiano/inglese eccellente |
| **Text-to-Speech (TTS)** | **Piper** (CPU, ultra-leggero, <50ms) | **Qwen3-TTS 0.6B** (Apache 2.0, italiano nativo, streaming ~97ms first-packet, voice design/cloning 3s) | Qwen3-TTS 0.6B è compatto ma compete per VRAM se caricato con LLM al limite → attivare solo se VRAM headroom ≥ 2 GB |

---

## 3. Strategia Anti-Contesa VRAM per la Voce

La voce è sensibile alla latenza ma gira su una workstation con 16 GB VRAM già occupata dal modello LLM:
1. **Default CPU-first per audio:** Silero VAD, Faster-Whisper (`int8` su 12–16 core CPU) e Piper girano interamente su CPU → zero impatto sulla VRAM dell'LLM residente.
2. **Priority P0 nel `nero-model-manager`:** il traffico LLM generato da una sessione vocale entra in coda `P0 — Interactive Voice`, interrompendo al checkpoint qualsiasi job Dreaming/batch.
3. **Fallback silenzioso:** se `Qwen3-TTS` non ha VRAM sufficiente o supera 400 ms di first-packet latency, il canale Voice degrada automaticamente su **Piper CPU** senza interrompere la conversazione.

---

## 4. Sicurezza del Canale Vocale

- **Nessuna approvazione `R4` solo a voce:** per evitare attacchi *audio replay* o falsi positivi da trascrizione errata, il canale vocale può leggere il Morning Briefing, fare domande, lanciare ricerche (`R1`) o mettere in coda missioni, ma le approvazioni critiche (`R4`) generano sempre una richiesta visiva autenticata (UI/notifica).
- **Connettività remota solo via WireGuard:** né LiveKit né `nero-api` sono esposti su Internet pubblico.
- **Home Assistant (opzionale):** integrato tramite un MCP server dedicato (`mcp-homeassistant`) con policy OPA che distingue azioni `R1` (sensori), `R3` (luci/termostato) e `R4` (serrature/allarme — sempre bloccate o HITL).
