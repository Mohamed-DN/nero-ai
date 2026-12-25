# NERO Rust Arena (`evaluations/rust/`)

**NERO Rust Arena** is a reproducible, real-world Rust benchmark suite designed to empirically determine which **exact deployed quantization and inference engine** performs best on an **NVIDIA RTX 5070 Ti (16 GB VRAM, Blackwell `sm_120`)** for autonomous Rust engineering.

> Never trust BF16 model cards when deploying 3-bit/STQ/EXL3/GGUF quantizations in 16 GB VRAM. Measure the actual quantization end-to-end.

---

## 1. Candidate Models & Quantizations (Phase 0 Matrix)

| Candidate | Alignment | Quantization & Engine | Residency Mode |
|---|---|---|---|
| `Muse Glimmer 1.5 30B Unbound` | Unbound | `EXL3 3.0 bpw` (ExLlamaV3) & `STQ-Trellis 16GB` (Basalt) | Full VRAM (16 GB) |
| `Qwen4-35B-A3B Uncensored` | Uncensored | `STQ-Trellis 3.00 bpw` + DFlash (Basalt) & `UD-Q3_K_XL` (`llama.cpp`) | VRAM + RAM/NVMe Engram |
| `Qwen3.8-27B` | Stock / Uncensored | `EXL3 3.5 bpw` (ExLlamaV3) & `STQ-Trellis` (Basalt) | Full VRAM (higher bpw headroom) |
| `Qwen3-Coder-Next` (80B-A3B) | Stock / Uncensored | `Q3_K_XL --cpu-moe` (`llama.cpp` + 64 GB RAM offload) | Hybrid VRAM + RAM Offload |
| `Devstral Small 2` (24B) | Stock / Uncensored | `EXL3 3.5 bpw` (ExLlamaV3) | Full VRAM |
| `gpt-oss-20b` (20B-A3.6B) | Stock / Uncensored | `MXFP4` (`llama.cpp`) | Full VRAM (large KV ctx) |

---

## 2. All 17 Measured Metrics

1. First-try compilation rate (`cargo check --all-targets`)
2. Test pass rate (`cargo test` / `cargo nextest`)
3. Average repair iterations to green build + zero Clippy `-D warnings`
4. Ownership & borrowing resolution accuracy (`E0382`, `E0502`, `E0597`, lifetimes)
5. Architectural quality & module cohesion
6. Async Rust & Tokio concurrency correctness (`Send + 'static`, cancellation, backpressure)
7. Typed error-handling quality (`thiserror`, zero `.unwrap()` panics)
8. Existing-repository comprehension & minimal-diff discipline
9. Multi-file editing coherence
10. Rustdoc documentation quality
11. Generated code performance (`Criterion.rs` vs reference baseline)
12. Decode throughput (`tokens/sec`)
13. Time to First Token (`TTFT ms`)
14. Peak VRAM & system RAM (`MiB`)
15. Empirically usable context window (NIAH over multi-file Rust crates)
16. Tool-calling reliability (strict JSON Schema)
17. Total wall-clock time-to-green (`seconds`)

---

## 3. Executable Reference Tasks (`nero-rust-arena`)

This crate ships 4 non-trivial Rust systems engineering tasks with independent tests:
1. **`task_lifetimes`**: Zero-copy borrowed citation/log parser with explicit lifetime tying (`'a`).
2. **`task_async_backpressure`**: Bounded multi-producer Tokio dispatcher with cancellation safety and backpressure.
3. **`task_traits_errors`**: Generic trait abstraction with associated typed errors and retryability classification.
4. **`task_concurrency`**: Lock-sharded safe concurrent token bucket (zero `unsafe`) stress-tested across concurrent Tokio tasks.

Run the reference suite:
```bash
cargo test -p nero-rust-arena
```
