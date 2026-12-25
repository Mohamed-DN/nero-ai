# 09 — Voice ("Jarvis") & Isolated Computer Use

## 1. NERO Voice — Natural Multi-Device Channel

Voice is a **first-class I/O transport** connected directly to `NERO Core`'s persistent persona, session, and 10-dimension memory: start a technical session on desktop and continue seamlessly via voice on your smartphone over WireGuard.

```mermaid
flowchart LR
    EDGE["PC / Smartphone<br/>(openWakeWord + Mic)"] -- "WireGuard WebRTC" --> LK["LiveKit Server (Self-Hosted)"]
    LK --> VAD["Silero VAD + Turn Detection (CPU)"]
    VAD --> STT["Faster-Whisper (CTranslate2 — IT / EN / AR)"]
    STT --> RFX["NERO Reflex (CPU — Fast Intent / Barge-in)"]
    RFX --> CORE["NERO Core + 10D Memory"]
    CORE --> TTS["Qwen3-TTS 0.6B (~97ms Streaming)<br/>or Piper CPU Fallback"]
    TTS --> LK
```

- **Zero-Contention Default (Phase 4a):** Silero VAD (CPU) + Faster-Whisper (`int8` CPU) + Piper TTS (CPU) + LiveKit barge-in.
- **Natural Voice Upgrade (Phase 4b):** **Qwen3-TTS 0.6B** (Apache 2.0, native Italian/English + 8 languages, 3s voice cloning, free-form voice design, ~97 ms first-packet streaming) activates when free VRAM ≥2 GB under `P0` priority lease and falls back transparently to Piper CPU under heavy GPU load.
- **Voice Security:** `R4` irreversible actions can **never** be approved via `voice_only` (prevents audio replay or transcription errors); they trigger a visual confirmation card in Mission Control.
- **Home Assistant:** Exposed through a dedicated MCP server behind `nero-tool-gateway` (`R1` sensors, `R3` lights/climate via grant, `R4` locks/alarms gated).

---

## 2. Vision, Browser Automation & Isolated Computer Use

When software lacks APIs, NERO operates GUI applications safely inside an ephemeral **Linux Virtual Desktop** on `VLAN sandbox`:

1. **Tool Reliability Hierarchy:** API / CLI / MCP first → Playwright DOM & Accessibility Tree second → Multimodal Vision + GUI coordinates (`Agent-S` / `Cua` pattern) only when required.
2. **State Capsule Reset (CUA-Sandbox Pattern):** Immutable base desktop image + ephemeral per-session overlay ensures fast transactional resets with zero cookie/file bleed across missions.
3. **Live Supervision:** Read-only **noVNC** stream embedded in Mission Control lets you watch, pause, or take over any desktop session instantaneously.
