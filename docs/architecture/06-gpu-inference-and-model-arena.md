# 06 — RTX 5070 Ti (16 GB Blackwell) Inference, GPU Manager, Model Arena & Rust Arena

## 1. Hardware Constraints & Optimization Strategy

Target GPU: **NVIDIA RTX 5070 Ti (16 GB GDDR7, 896 GB/s, Blackwell `sm_120`)** paired with **Proxmox VE** (recommended workstation RAM: **64 GB DDR5** for MoE expert offloading + NVMe for engram streaming).
- **Usable VRAM Budget:** **14,800 MiB** (keeping ≥1,500 MiB safety margin for OS/CUDA/activations to prevent OOM crashes).
- **Fundamental Rule:** Never assume two 27B–35B models fit simultaneously in 16 GB VRAM. Only **one large model occupies VRAM at a time**, coordinated by the **Rust `nero-gpu-manager`**.

---

## 2. Initial Model Lineup (Full Uncensored / Unbound Support — ADR-0008 v3)

| NERO Role | Primary Candidate | Quantization / Engine (16 GB) | Hardware Tier | Benchmarks & Notes ([Full Research](../rust-llm-and-hybrid-research.md)) |
|---|---|---|---|---|
| **NERO Core** | **Qwen4-35B-A3B Uncensored STQ** | **Basalt** (`sm_120`, STQ-Trellis 3.00 bpw 16 GB tier + **FP8/INT8 KV** + **DFlash 2**) · Fallback: `llama.cpp` (`--cpu-moe`, `--ple`) | GPU Resident | Sparse MoE (3B active) + 1M native ctx; fast interactive dialogue & planning with large effective context. |
| **NERO Engineer / Rust Engineer** | **Muse Glimmer 1.5 30B Unbound** | **ExLlamaV3 (EXL3 2.5–3.5 bpw + FP8/NVFP4/Q8 KV)** or **Basalt STQ-Trellis** · Fallback: `Qwen4-35B-A3B` | GPU On-Demand / Batch | Leads Qwen4 on **DeepSWE v1.1 (74.1% vs 63.0%)** & **Terminal-Bench 4.1 (34.9% vs 21.2%)**. Must verify EXL3/STQ quality on 16 GB in **NERO Rust Arena**. |
| **Rust Arena Challengers** | **Qwen3.8-27B** (dense) · **Qwen3-Coder-Next** (80B-A3B MoE) · **Devstral Small 2** (24B) · **`gpt-oss-20b`** | EXL3 3.25–3.75 bpw (`Qwen3.8-27B`), **`ik_llama.cpp` IQK** / `llama.cpp` RAM MoE offload (`Qwen3-Coder-Next`), EXL3/MXFP4 | Arena / Batch | `Qwen3.8-27B` offers higher bpw + KV headroom on 16 GB; `Qwen3-Coder-Next` (88.23% MultiPL-E, 70.6% SWE-bench Verified) tested with 64 GB RAM offload. |
| **NERO Reflex** | **Qwen3.5-4B** vs **Gemma 4 E4B** vs **Qwen3.5-2B** | **`llama.cpp` on Proxmox CPU** (`Q4_K_M`, ~2–3.5 GB RAM) | **CPU Always-On 24/7** | Zero VRAM contention; 15–30+ tok/s CPU routing, JSON classification, and event triage even when GPU is powered off. |
| **NERO Voice** | **Faster-Whisper** (`int8`) + **Qwen3-TTS 0.6B** (+ `Piper` CPU fallback) | CPU default; Qwen3-TTS GPU only if free VRAM ≥2 GB | CPU / Shared | Multilingual IT/EN/AR transcription + ~97 ms streaming TTS. |

---

## 3. Rust GPU Resource Manager (`crates/nero-gpu-manager`)

Implemented natively in **Rust (Tokio)** for deterministic low-overhead scheduling, zero GC pauses, and strict state-machine safety:

```mermaid
stateDiagram-v2
    [*] --> Offline
    Offline --> Idle: workstation boot + health OK
    Idle --> Loading: exclusive lease granted
    Loading --> Serving: warmup OK (VRAM verified <= 14,800 MiB)
    Loading --> Fallback: primary engine crash / OOM -> llama.cpp
    Fallback --> Serving: fallback healthy
    Serving --> Serving: same-model requests batched (prefix-cache affinity)
    Serving --> Draining: higher-priority P0/P1 request needs different model
    Draining --> Unloading: active Temporal step checkpointed (grace <= 45s)
    Unloading --> Loading: VRAM reclaimed -> load requested model
    Serving --> Idle: idle_timeout reached -> power save
    Serving --> RecoveringOOM: VRAM fault -> drop KV / reduce ctx / fallback
    RecoveringOOM --> Serving: recovered cleanly
```

**Logical Parallelism over Serialized GPU:** Multiple agents run concurrently on CPU/network/sandbox (`cargo`, `git`, browser, DB, Reflex), submitting inference leases to `nero-gpu-manager`. The manager orders leases by **Priority (`P0 Voice > P1 Interactive Chat > P2 Active Mission > P3 Dreaming > P4 Arena Benchmarks`)**, maximizes **prefix-cache affinity** before swapping models, monitors **VRAM / temperature / power** (NVML-ready), triggers **Wake-on-LAN** when `gpu-*` queues build up (optional), and recovers automatically from OOM.

---

## 4. NERO Model Arena & NERO Rust Arena

- **Model Arena (`packages/nero_evolution/arena.py`):** Monitors Hugging Face, GitHub, and arXiv; verifies license + SHA-256; evaluates stock vs uncensored models across quantizations (`STQ`, `EXL3`, `NVFP4`, `GGUF`), engines (`Basalt`, `ExLlamaV3`, `llama.cpp`, `SGLang`, `vLLM`), **Italian / English / Arabic** fluency, **effective context window (NIAH)**, tok/s, TTFT, and VRAM/RAM.
- **NERO Rust Arena (`evaluations/rust/`):** Executable Rust benchmark crate measuring **exact deployed quantizations** across 17 real engineering metrics: first-try compile rate, test pass rate, repair iterations, ownership/lifetime resolution, async Tokio backpressure, error handling, multi-file refactoring, generated code performance, documentation, tool calling, tok/s, TTFT, VRAM/RAM, effective context, and total wall-clock time-to-green.

---

## 5. Honest 16 GB Weight-Adaptation Boundaries (Unsloth 2026)

- **Feasible locally on RTX 5070 Ti 16 GB:** GEPA / DSPy / TextGrad prompt & code evolution, **Absolute Zero (AZR)** compiler-verifiable self-play, experience replay, synthetic data generation, **4-bit QLoRA SFT/DPO up to 14B–15B** (ideal for specializing `NERO Reflex` 4B, including experimental **SEAL** self-edits in Phase 6+), and **Unsloth Efficient GRPO up to 7B–8B** (~2K ctx).
- **Requires additional hardware (48–80 GB+ VRAM):** QLoRA/GRPO on 30B–35B models (`Qwen4-35B`, `Muse Glimmer 30B`), large-scale distillation, or full fine-tuning.
