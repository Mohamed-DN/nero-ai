# ADR-0006: Modello primario residente su 16 GB VRAM + swap solo in finestre batch

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
La workstation dispone di una singola **RTX 5070 Ti (16 GB VRAM)**. Caricare e scaricare modelli da 12–15 GB ad ogni cambio di agente introduce latenze di 20–60 secondi (thrashing). Inoltre, modelli densi ~30B (come Muse Glimmer 30B) superano i 16 GB a Q4_K_M (~17–18 GB solo pesi) e perdono qualità sensibile a 3-bit con contesto ridotto.

## Decisione
- Mantenere **un solo modello MoE residente** (`Qwen4-35B-A3B` via Basalt con RAM expert offload su 64 GB DDR5, fallback `llama.cpp`) per il traffico interattivo diurno di tutti gli agenti.
- Riservare un eventuale modello secondario (`coder` o `reviewer` di famiglia diversa) a **finestre batch dedicate** (notte o missioni lunghe), solo dopo validazione positiva sulle eval di Fase 0.
- Eseguire embedding (`BGE-M3`), reranking (`BGE Reranker v2 M3`), VAD, STT e TTS leggero (`Piper`) su **CPU** per eliminare contesa VRAM.
- Coordinare il ciclo di vita tramite `nero-model-manager` (GPU Lease FSM con preemption checkpointata).

## Alternative scartate
- **Swap sincrono ad ogni chiamata agente:** esperienza d'uso inutilizzabile.
- **Forzare modelli densi 30B in 3-bit con 4K contesto:** compromette proprio il reasoning e il tool calling multi-step.

## Conseguenze
- **Pro:** latenza interattiva costante, zero OOM, massima efficienza su 16 GB VRAM.
- **Contro:** la workstation beneficia fortemente di 64 GB RAM di sistema per l'offload MoE; eventuali review cross-family avvengono in batch.
