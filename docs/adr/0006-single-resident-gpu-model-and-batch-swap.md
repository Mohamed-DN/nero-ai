# ADR-0006: RTX 5070 Ti 16 GB Strategy — STQ/EXL3/DFlash, Rust GPU Lease FSM & CPU Reflex

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
A single **NVIDIA RTX 5070 Ti (16 GB GDDR7, Blackwell `sm_120`)** provides high bandwidth (896 GB/s) and native FP4/Blackwell kernels, but cannot hold multiple 27B–35B models simultaneously. December 2026 quantization advances (**STQ-Trellis**, **EXL3**, **DFlash** speculative decoding) make high-accuracy 16 GB execution viable for both MoE and 27B–30B dense models.

## Decision
- Maintain **one resident daytime model** (`Qwen4-35B-A3B Uncensored STQ` on Basalt `sm_120` + INT8 KV + DFlash, `llama.cpp` fallback) for interactive `NERO Core` traffic.
- Support `Muse Glimmer 1.5 30B Unbound` (EXL3 2.5–3.5 bpw / STQ-Trellis) and Rust Arena challengers (`Qwen3.8-27B`, `Qwen3-Coder-Next` via 64 GB RAM MoE offload) on-demand/batch under the **Rust `nero-gpu-manager` Lease FSM** (`P0..P4`, prefix-cache affinity, graceful checkpointed preemption, OOM recovery, optional WoL).
- Run **`NERO Reflex`** (2B–4B Q4: `Qwen3.5-4B` vs `Gemma 4 E4B` vs `Qwen3.5-2B`) **permanently 24/7 on Proxmox CPU**, keeping NERO responsive even when the GPU workstation is powered off.

## Consequences
- **Pros:** Eliminates swap thrashing, prevents OOM crashes, exploits Blackwell `sm_120`, and preserves 24/7 operation.
- **Cons:** Strongly recommends 64 GB DDR5 workstation RAM for MoE expert offloading and requires Phase 0 empirical validation in Model/Rust Arena.
