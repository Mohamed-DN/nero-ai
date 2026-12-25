# Local Rust LLMs, Quantization Matrix (RTX 5070 Ti 16 GB) & Hybrid Rust + Python Research (Dec 2026)

This report evaluates the **best locally runnable LLMs for Rust engineering** on an **NVIDIA RTX 5070 Ti (16 GB GDDR7, 896 GB/s, Blackwell `sm_120`)**, compares 2026 quantization formats and inference engines, and audits the Rust ecosystem for NERO AI v3.

> **Benchmark Provenance Policy:** Every figure below distinguishes **Vendor-Reported**, **Independent Benchmark**, and **Community/Local Report**. **Never** treat BF16 model-card numbers as guaranteed on quantized 16 GB setups — every deployment candidate must be empirically verified in **NERO Rust Arena** (`evaluations/rust/`).

---

## 1. Local LLM Candidates for Rust Engineering (RTX 5070 Ti 16 GB)

### 1.1 Comparative Table (Verified December 2026)

| Model | Architecture & License | Alignment Support | Verified Benchmarks (Source Type) | 16 GB VRAM Reality (RTX 5070 Ti) | Role in NERO Rust Arena |
|---|---|---|---|---|---|
| **Muse Glimmer 1.5 30B Unbound** | Dense ~29.6B, 52-layer selective sliding-window attn, multimodal, 1M ctx · *Meta Muse License* | Unbound / Abliterated (*nokeep labs*) & Stock | **DeepSWE v1.1 (incl. Rust/Py/Go):** **74.1%** *(Vendor/Independent AA)* · **Terminal-Bench 4.1:** **34.8–34.9%** *(Independent AA)* · **FrontierCode-AA 2.0:** **26.2%** *(Independent AA)* · **AA Index v5.1:** **31–34** *(Independent)* | BF16 ~58–60 GB; Q4_K_M ~17–18 GB (**OOM** on 16 GB). **FITS 16 GB via EXL3 (2.5–3.5 bpw) or STQ-Trellis** + quantized KV cache (Q8/Q4) at ~100–150+ tok/s *(Community Blackwell reports)*. Burns fewer reasoning tokens per task than MoE rivals. | **Primary Candidate for NERO Rust Engineer** (test EXL3 3.0 bpw vs STQ-Trellis on real `cargo` tasks) |
| **Qwen4-35B-A3B Uncensored STQ** | Sparse MoE (35B tot / **3B active**) + 20B sparse Engram table, hybrid Gated DeltaNet + sparse attn, 1M ctx · *Apache 2.0 base* | Uncensored / Abliterated (community) & Stock | **DeepSWE v1.1:** **63.0%** *(Vendor)* · **Terminal-Bench 4.1:** **21.2%** *(Independent AA)* · **FrontierCode-AA 2.0:** **16.1%** *(Independent AA)* · **AA Index v5.1:** **24** *(Independent)* | **Fits 16 GB cleanly** with **Basalt STQ-Trellis (3.00 bpw 16 GB tier)** + **DFlash** + RAM/NVMe Engram offload (`--ple`). Very high decode speed and large effective context (32K–64K+). | **Primary Resident for NERO Core** & **Secondary / Fast Fallback for Rust Engineer** |
| **Qwen3.8-27B** | Dense 27B, 262K ctx · *Apache 2.0* (Aug 2026) | Stock & community uncensored | **LiveCodeBench v6:** **90.3** *(Vendor)* · **SWE-bench Pro:** **61.7** *(Vendor)* · **Terminal-Bench 2.1:** **73.0** *(Vendor)* · Strong C-to-Rust **SACTOR** results on Qwen3-27B lineage *(Academic)* | Dense 27B is ~10% lighter than 30B: fits **16 GB at higher bpw (EXL3 3.25–3.75 bpw or STQ 3.5 bpw)** with extra KV headroom for large multi-file Rust crates! | **Dark-Horse Rust Champion** — MUST benchmark head-to-head against Muse Glimmer 1.5 30B on 16 GB! |
| **Qwen3-Coder-Next** | Sparse MoE (**80B tot / 3B active**), hybrid Gated DeltaNet, 256K ctx · *Apache 2.0* (Feb 2026) | Stock & community uncensored | **SWE-bench Verified:** **70.6%** *(Vendor/Independent)* · **MultiPL-E (polyglot incl. Rust):** **~88.23%** *(Vendor/Community)* | **Cannot fit wholly in 16 GB VRAM** (even 2.5-bit STQ is ~24–28 GB). Runs on RTX 5070 Ti **only with aggressive 64 GB DDR5 RAM MoE expert offloading** (throughput capped by RAM bandwidth, ~15–35 tok/s depending on expert cache hit rate). | **Batch / High-RAM Offload Rust Contender** — ideal for deep nocturnal refactoring if Arena beats in-VRAM models |
| **Devstral Small 2 (24B)** | Dense 24B agentic coder · *Apache 2.0* | Stock & uncensored | **SWE-bench Verified:** **~68%** *(Vendor/Independent)* | Q4_K_M ~15 GB (leaves tight 4K–8K ctx); at EXL3 3.5 bpw / STQ fits 16 GB with 32K ctx. | **Arena Challenger** (strong async/agentic logic in compact 24B footprint) |
| **`gpt-oss-20b`** | Sparse MoE (20B / 3.6B active) · *Apache 2.0* | Stock & uncensored | **SWE-bench Verified:** **~60.7%** *(Vendor/Independent)* | ~14 GB MXFP4/Q4 leaves generous 32K–64K ctx in 16 GB with strong multi-step tool calling. | **Arena Challenger** (high-context agentic tool-calling baseline) |

### 1.2 Critical Technical Findings for Rust Specifically

1. **Why Python ≠ Rust Performance:** Rust's borrow checker, lifetimes, trait coherence, async `Send + 'static` bounds, and macro expansion make single-shot syntax accuracy far less predictive than **compiler-in-the-loop repair efficiency** and **effective context retention across multi-file crates**.
2. **Quantization Sensitivity in Rust:** Naive uniform 3-bit GGUF (`Q3_K_S` / `IQ3_XXS`) disproportionately damages exact type signatures, lifetime annotations (`'a`), and nested generic bounds (`impl Trait + Send + Sync`). **Hadamard-rotated mixed-bitrate quantizations — STQ-Trellis and EXL3** — dramatically lower KL-divergence error on token logits, making 27B–30B dense models genuinely viable in 16 GB VRAM.
3. **Dense 27B–30B vs Offloaded 80B MoE Trade-off:**
   - **Muse Glimmer 1.5 30B Unbound (EXL3/STQ)** and **Qwen3.8-27B (EXL3/STQ)** run **100% resident in GDDR7 (896 GB/s)** → ultra-fast `cargo check → fix` iteration loops!
   - **Qwen3-Coder-Next (80B-A3B)** has formidable MultiPL-E (88.23%) and SWE-bench (70.6%) scores, but expert RAM offloading slows each iteration; **NERO Rust Arena** measures **wall-clock time-to-green-tests** (not just raw pass@1!) so we see which architecture finishes real Rust engineering tasks faster and cleaner.

---

## 2. Quantization & Inference Engine Comparison (Blackwell `sm_120`)

| Format / Engine | Best Matched Models on RTX 5070 Ti | Key Features | Operational Risk |
|---|---|---|---|
| **Basalt + STQ-Trellis / NVFP4 + DFlash / DFlash 2** | `Qwen4-35B-A3B Uncensored STQ`, `Muse Glimmer 1.5 STQ` | Native `sm_120` kernels, mixed-bitrate STQ-Trellis (3.00 bpw 16 GB tier), **FP8 / NVFP4 / INT8 KV cache**, **DFlash / DFlash 2** block-diffusion speculative decoding (up to 6× lossless speedup, arXiv:2602.06036), resident MoE experts | Young project, single primary maintainer → requires automatic fallback |
| **ExLlamaV3 (EXL3)** | `Muse Glimmer 1.5 30B Unbound`, `Qwen3.8-27B`, `Devstral Small 2` | Best-in-class 2.5–3.5 bpw perplexity preservation for dense 24B–30B models on 16 GB, **Blackwell `sm_120` FP8/NVFP4/Q8 KV cache**, MTP/DFlash, MoE CPU offload | Requires CUDA 12.8+/13.x `sm_120` native build |
| **llama.cpp / `ik_llama.cpp` (GGUF / IQK)** | Universal fallback + **Qwen3-Coder-Next** (`--cpu-moe` / IQK CPU offload) + **NERO Reflex CPU** | Rock-solid stability, `--cpu-moe`, `--ple` NVMe Engram streaming, `ik_llama.cpp` specialized **IQK non-linear MoE quantization** boosting hybrid CPU+GPU offload throughput on 64 GB DDR5, pure CPU runner for 2B–4B Reflex | Slower than custom Blackwell STQ/EXL3 kernels on pure-GPU dense models |
| **SGLang / vLLM** | Multi-request batching / Unsloth GRPO standby | RadixAttention prefix caching, DFlash (SGLang), continuous batching | Higher VRAM/container overhead on single 16 GB workstation |
| **TensorRT-LLM** | Static single-model enterprise deployment | Peak static FP4 throughput | Slow per-model engine compilation incompatible with agile Model Arena swapping |

---

## 3. Rust Ecosystem Selection Audit (Only What NERO Actually Needs)

| Crate | Maturity & License | Decision in NERO v3 | Rationale |
|---|---|---|---|
| **Tokio** (`1.x`) | Production standard · MIT | **Adopt (Core)** | Async runtime for `nero-gpu-manager` and `nero-tool-gateway` |
| **Axum (`0.8`) + Tower + Hyper** | Production standard · MIT | **Adopt (Core)** | Ergonomic, type-safe HTTP/UDS gateway and health/metrics endpoints |
| **Serde + serde_json** | Production standard · MIT/Apache-2.0 | **Adopt (Core)** | Zero-boilerplate typed contract serialization |
| **Jiff (`0.2`)** | Modern Rust datetime standard · Unlicense/MIT | **Adopt (Core)** | Replaces unmaintained `chrono` (`RUSTSEC-2026-0543`) for zero-advisory RFC 3339 timestamps & audit ordering |
| **DashMap** | Mature · MIT | **Adopt (Core)** | Lock-sharded concurrent idempotency cache & active lease maps |
| **Valkey GLIDE (`valkey-glide` Rust core)** | Linux Foundation · Apache-2.0 | **Adopt (Phase 2+)** | Native Rust core (`glide-core`) serving both Rust daemons & Python async workers over Valkey 9 (`HEXPIRE`, Path Hash, Streams — [ADR-0019](adr/0019-valkey-9-and-glide-over-redis.md)) |
| **Clap (`4.x`)** | Production standard · MIT/Apache-2.0 | **Adopt (Core)** | Operator CLI (`nero-cli`) |
| **Tracing + OpenTelemetry** | Production standard · MIT/Apache-2.0 | **Adopt (Core)** | Structured telemetry correlated across Rust & Python via W3C TraceContext |
| **Rustls (`0.23`)** | Production standard · Apache-2.0/MIT | **Adopt (Core)** | Memory-safe TLS without OpenSSL C supply-chain risk |
| **SQLx (`0.8`) / `tokio-postgres`** | Production standard · MIT/Apache-2.0 | **Adopt in Phase 2** | Pure-Rust async Postgres access for Tool Gateway audit/idempotency persistence |
| **Criterion.rs + Proptest** | Production standard · MIT/Apache-2.0 | **Adopt (Core)** | Statistical regression benchmarking & property-based invariant testing |
| **PyO3 + Maturin** | Mature (Python 3.13 ready) · Apache-2.0/MIT | **Trigger-Based Only** | Introduce ONLY when profiling proves a Python CPU hot-path bottleneck (e.g., Context Compiler tokenization/pruning or RRF fusion >10 ms p95) |
| **Tonic + Prost (gRPC)** | Production standard · MIT/Apache-2.0 | **Trigger-Based Only** | Start with local HTTP/UDS JSON; promote to gRPC when streaming high-rate telemetry across Proxmox VLANs |
| **Reqwest** | Production standard · MIT/Apache-2.0 | **Adopt (Phase 1+)** | Async HTTP client with `rustls-tls` for OPA PDP & engine health probes |
| **Ratatui** | Mature · MIT | **Optional (Phase 4+)** | Terminal TUI alternative to Web Mission Control if desired |
| **Rayon** | Mature · MIT/Apache-2.0 | **Trigger-Based Only** | CPU-bound parallel indexing/chunking if needed |
| **Candle / Burn / mistral.rs** | Active · Apache-2.0/MIT | **Watchlist / Arena Only** | Do not displace Blackwell-specialized Basalt/ExLlamaV3/llama.cpp unless Rust Arena proves superiority |
| **Polars / Arrow / DataFusion** | Mature · MIT/Apache-2.0 | **Deferred (Tier 2)** | Unneeded until analytical eval logs exceed millions of rows (PostgreSQL handles personal scale easily) |
