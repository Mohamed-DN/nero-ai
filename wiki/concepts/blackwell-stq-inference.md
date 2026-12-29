---
updated: 2026-12-29
sources:
  - evaluations/rust/results/rtx-5070-ti-phase0-live.json
  - docs/benchmarks/rtx-5070-ti-phase0-report.md
  - configs/basalt.nero.example.json
  - crates/nero-model-router/src/lib.rs
status: verified-on-hardware
---

# Blackwell STQ Inference & Single-GPU Discipline

**Hardware tested:** NVIDIA GeForce RTX 5070 Ti (`16,303 MiB` VRAM, Blackwell `sm_120`, Driver `610.88`, CUDA `13.3`) on Windows 11 Pro with 32 GB RAM.

## Measured Results (`nero-rust-arena`, 3 Tasks, up to 3 Repair Turns)

| Model | Engine | Quant + KV | Compile | Tests | Anti-Cheat | Avg tok/s | Peak tok/s | VRAM | Score |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| `Muse-Glimmer-1.5-30B-Unbound` | Basalt v0.12.0 | STQ 2.50bpw + `kv=fp8` + DFlash-2 (`w=16`) | 3/3 | 3/3 | 3/3 | **261.87** | **324.7** | 14,397 MiB | **0.777** |
| `Qwen4-35B-A3B-Uncensored` | Basalt v0.12.0 | STQ 3.00bpw MoE + `kv=int8` (`w=8`) | 3/3 | 2/3 | 1/3* | **441.77** | **496.2** (648.8 burst) | 15,275 MiB | 0.370* |
| `qwen2.5-coder:14b` | Ollama v0.40.26 | GGUF `Q4_K_M` (1.14 GB RAM spill) | 2/3 | 2/3 | 3/3 | 6.89 | 7.38 | 15,674 MiB | 0.528 |

\* Qwen4 compiled 3/3 tasks at 441.8 tok/s (97.8% MoE expert cache hit rate), then inserted `#[allow(...)]` or `.unwrap()` in doctests during Clippy repair turns. `inspect_rust_diff()` caught and penalized both attempts.

## Operational Lessons Learned

1. **FP8 KV cache is mandatory for 30B at 32k on 16 GB VRAM:** Default `fp16` KV needed `764 MiB` against `658 MiB` available and failed to load. `"kv": "fp8"` cut KV in half and left `1,599 MiB` free.
2. **Never leave Ollama models resident alongside Basalt:** Even `bge-m3` (664 MiB) or a resident 14B model pushes VRAM past 15.6 GiB and forces Basalt fallback. Unload Ollama (`ollama stop <model>`) after embedding batches, or use Basalt `POST /pause {"unload": true}` / `POST /wake {}`.
3. **Cap reasoning loops at the engine layer:** Pass `--reasoning-budget-tokens 2048 --thinking-loop-tokens 48 --thinking-max-codeblocks 6 --answer-room auto --force-call-on-reopen` to `basalt serve`.

Related: [Zero-Trust Harness](zero-trust-harness.md) · [Observability & Vectors](observability-and-vectors.md) · [Honest 4-Axis Audit](../audits/honest-4-axis-evaluation.md)
