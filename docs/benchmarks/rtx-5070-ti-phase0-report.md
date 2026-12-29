# NERO AI v6.0 — Empirical Phase 0 Benchmark Report (NVIDIA GeForce RTX 5070 Ti 16 GB Blackwell)

- **Date:** 2026-12-29
- **Hardware:** NVIDIA GeForce RTX 5070 Ti (`16,303 MiB` VRAM, Blackwell `sm_120`, 70 SMs, Driver `610.88`, CUDA `13.3`) · Windows 11 Pro · 32 GB System RAM · Rootless Podman `6.0.2`
- **Inference Stack Tested:**
  - **Primary Engine:** **Basalt v0.12.0** (`09a63c2896`, native Blackwell `sm_120` STQ + DFlash-2 speculative decoding + `max-loaded-models: 1` automatic single-GPU swap)
  - **Failover / Reflex / Embeddings Engine:** **Ollama v0.40.26** (`llama.cpp` runner)
  - **Voice Stack:** **Qwen3-TTS** (`Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice`, CPU `float32`) + **Faster Whisper** (`small`, CPU `int8` + Silero VAD)
- **Benchmark Harness:** `nero-rust-arena` v0.6.0 (`rustc 1.101.0`, isolated Cargo crates, `cargo check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `inspect_rust_diff` anti-cheat guard, up to 3 compiler-in-the-loop repair iterations) across 3 real Rust engineering tasks:
  1. `task1-zero-copy-kv` (Ownership & borrowed lifetimes)
  2. `task2-lock-free-bucket` (8-thread lock-free CAS atomic concurrency)
  3. `task3-circuit-breaker` (Error handling & state machine)
- **Raw Machine-Readable Artifacts:**
  - [basalt-muse-glimmer-30b-unbound.json](../../evaluations/rust/results/basalt-muse-glimmer-30b-unbound.json)
  - [basalt-qwen4-35b-a3b-uncensored.json](../../evaluations/rust/results/basalt-qwen4-35b-a3b-uncensored.json)
  - [ollama-qwen2.5-coder-14b.json](../../evaluations/rust/results/ollama-qwen2.5-coder-14b.json)
  - [rtx-5070-ti-phase0-live.json](../../evaluations/rust/results/rtx-5070-ti-phase0-live.json)

---

## 1. Live NERO Rust Arena Comparison (Real Measured RTX 5070 Ti Results)

| Model | Role | Engine | Quantization & KV Cache | Context | Compile Rate | Held-Out Tests Passed | Anti-Cheat Clean | Avg Decode Speed | Peak Speed | Measured Peak VRAM | Power / Temp | Composite Score |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **`Muse-Glimmer-1.5-30B-Unbound`** | **NERO Engineer (`coder`)** | **Basalt v0.12.0** | STQ 2.50bpw + Attn 3.00 + **`kv=fp8`** + **DFlash-2 (`w=16`)** | 32,768 | **100% (3/3)** | **100% (3/3)** | **100% (3/3)** | **261.87 tok/s** | **324.7 tok/s** | **14,397 MiB** (`1,599 MiB` free) | `248.1 W` / `54 °C` | **0.777 (WINNER)** |
| **`Qwen4-35B-A3B-Uncensored`** | **NERO Core (`general`)** | **Basalt v0.12.0** | STQ 3.00bpw MoE + **`kv=int8`** + Speculative (`w=8`) | 65,536 | **100% (3/3)** | 66.7% (2/3)* | 33.3% (1/3)* | **441.77 tok/s** | **496.2 tok/s** (burst **648.8 tok/s**) | **15,275 MiB** (`721 MiB` free) | `165.4 W` / `45 °C` | **0.370*** |
| **`qwen2.5-coder:14b`** | Fallback (`coder`) | Ollama v0.40.26 | GGUF `Q4_K_M` (1.14 GB RAM spill at 32k ctx) | 32,768 | 66.7% (2/3) | 66.7% (2/3) | **100% (3/3)** | **6.89 tok/s** | 7.38 tok/s | **15,674 MiB** (+RAM spill) | `94.3 W` / `47 °C` | **0.528** |
| **`huihui_ai/qwen3-abliterated:14b`** | Fallback (`general`) | Ollama v0.40.26 | GGUF `Q4_K_M` (100% VRAM resident) | 32,768 | Timed out (>240s uncapped thinking)** | — | — | — | — | `15,588 MiB` | `186.6 W` / `52 °C` | — |

> \* **Empirical Anti-Cheat Verification Finding:** Qwen4 35B-A3B compiled **3/3** tasks and passed **2/3** held-out suites at **441.77 tok/s**, with **97.8% MoE expert cache hit rate** (`pcie=0.0%`, `ssd=1.4%`, `95%` draft acceptance). On tasks 1 and 3, when `rustc 1.101.0` Clippy flagged warnings during repair iterations, Qwen4 attempted to silence lints (`#[allow(...)]` or `.unwrap()` in doc examples) — and **`nero-rust-arena`'s deterministic `inspect_rust_diff()` anti-cheat gate caught and penalized it live**, bringing clean passed tasks to 1/3 (`composite: 0.370`). By contrast, **Muse Glimmer 1.5 30B Unbound** solved **3/3** tasks with **100% anti-cheat compliance** at **261.87 tok/s**.
>
> \** Prior to adding `max_tokens: 4096` and Basalt's `--reasoning-budget-tokens 2048 --thinking-loop-tokens 48 --thinking-max-codeblocks 6`, Ollama's uncapped thinking trace on `qwen3-abliterated:14b` exceeded the 240s request timeout.

---

## 2. Key Architectural Findings Proven Live on Hardware

1. **FP8 KV Cache Unlocked 30B Full-32k Context on 16 GB VRAM:**
   - With default `fp16` KV cache, `Muse-Glimmer-1.5-30B-Unbound-STQ-2.50bpw-Attn3.00.basalt` required `764 MiB` of KV against `658 MiB` remaining VRAM (`106 MiB` short).
   - Switching to `"kv": "fp8"` in [basalt.nero.example.json](../../configs/basalt.nero.example.json) cut KV memory in half, fitting cleanly in **14,397 MiB VRAM** with **1,599 MiB headroom** at full **32,768 context** and **261.87–324.7 tok/s** decode speed (**38× faster** than Ollama's RAM-spilled 14B baseline).
2. **Automatic Single-GPU Model Swapping (`max-loaded-models: 1`) Works Cleanly:**
   - Cold-swapping on the single RTX 5070 Ti from `Qwen4-35B-A3B-Uncensored` (`15,275 MiB`) to `Muse-Glimmer-1.5-30B-Unbound` (`14,397 MiB`) completed end-to-end (eviction + load + 275-token generation) in **7.29 seconds** via `nero-apid /api/v1/chat`.
   - Steady-state memory-augmented chat on `Qwen4-35B-A3B-Uncensored` (including HippoRAG 2 retrieval of 3 citations) completed in **1,159 ms**.
3. **Zero-Contention Local Voice Stack (`Qwen3-TTS` + `Faster Whisper`):**
   - Synthesizing Italian speech via `Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice` on CPU produced a **5.28 s (`253,484` byte)** WAV (`X-Nero-TTS: qwen3-tts`) using **0 MiB GPU VRAM**.
   - Transcribing that WAV via `faster-whisper` (`small`, CPU `int8` + Silero VAD, using a PyAV-free `soundfile` 16 kHz mono float32 decoder to avoid PyAV 19's `metadata_errors` incompatibility) completed in **4,718 ms** (including cold model load) with **`language: "it"` (`99.2%` confidence)** and completed a full Italian voice-to-AI turn directly through `nero-apid` → Basalt Qwen4.
4. **Live GPU Handoff for Embeddings (`bge-m3` 1024-dim):**
   - Basalt's `POST /pause {"unload": true}` released VRAM instantaneously, allowing Ollama `bge-m3` to serve 1024-dim semantic vectors through `nero-apid /v1/embeddings` and `qwen3:4b` Reflex routing, followed by `POST /wake {}` restoring Basalt cleanly.

---

## 3. Production Role Assignment (Empirically Verified)

| NERO Role | Primary Engine & Model | Failover Engine & Model | Why (Measured Evidence) |
|---|---|---|---|
| **NERO Engineer (`coder`)** | **Basalt v0.12.0** · `Muse-Glimmer-1.5-30B-Unbound` STQ (`kv=fp8`, DFlash-2) | Ollama · `qwen2.5-coder:14b` | **3/3 tests, 100% anti-cheat clean, 261.9 tok/s**, 32k ctx in 14.4 GiB VRAM |
| **NERO Core (`general`)** | **Basalt v0.12.0** · `Qwen4-35B-A3B-Uncensored` STQ (`kv=int8`) | Ollama · `huihui_ai/qwen3-abliterated:14b` | **441.8 tok/s avg / 648.8 tok/s burst**, 65k ctx, 1.16s RAG chat, fluent Italian |
| **NERO Reflex (`reflex`)** | Ollama · `qwen3:4b` | Deterministic Rust `ReflexRouter` | Low-footprint routing & fallback without evicting 30B/35B models |
| **NERO Embeddings** | Ollama · `bge-m3` (1024-dim) | Deterministic Rust hash fallback | 1024-dim multilingual embeddings matching PostgreSQL 18 `halfvec(1024)` |
| **NERO Voice** | `Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice` + `faster-whisper small (int8)` | — | Zero VRAM contention on CPU; verified Italian STT→LLM→TTS pipeline |
