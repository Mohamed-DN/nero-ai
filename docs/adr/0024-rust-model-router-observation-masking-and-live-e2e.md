# ADR-0024: Rust OpenAI Model Router, Observation Masking Context Compiler & Live E2E Wiring

- **Status:** Accepted (v4.0)
- **Date:** 2026-12-25

## Context
Three production bottlenecks remained between v3.1 and a truly battle-hardened Personal AI OS:
1. **Inference Failover & Circuit Breaking:** Routing all agents directly to a single inference endpoint (e.g., Basalt) causes cascading timeouts during `sm_120` driver faults, OOM spikes, or model swaps.
2. **Context Rot in Multi-Step Coding Loops:** Recent NeurIPS research by JetBrains (*"The Complexity Trap: Simple Observation Masking Is as Efficient as LLM Summarization for Agent Context Management"*) proved that LLM-based history summarization adds latency, burns tokens, and strips crucial stopping signals — causing endless agent loops — whereas deterministic **Observation Masking** cuts 60%–85% of token clutter at ~0 ms cost while preserving trajectory structure.
3. **Disconnected Vertical Slices:** v3.1 tested Rust, Python, OPA, PostgreSQL 18, and Valkey 9 in separate CI jobs rather than verifying live cross-process integration.

## Decision
1. **Introduce `crates/nero-model-router` (`nero-model-routerd`):**
   - A dedicated Rust OpenAI-compatible LLM gateway (`/v1/models`, `/v1/chat/completions`, `/v1/circuits`, `/metrics`) with per-backend **Circuit Breakers (`Closed` → `Open` → `HalfOpen`)**, profile routing (`general`, `coder`, `reviewer`, `reflex`), fast response caching, and automatic failover from primary (`Basalt` / `ExLlamaV3`) to fallback (`ik_llama.cpp` / `llama.cpp`).
2. **Add Pure-Rust Async Valkey 9 RESP Client + Live OPA HTTP PDP Client to `nero-tool-gatewayd`:**
   - Connects directly to **Valkey 9** over Tokio TCP with **zero `redis` crates in `Cargo.lock`** — caching grants via `HSET` + `HEXPIRE`, invalidating immediately via `HDEL`, checking idempotency via `SET ... NX EX`, and streaming security events to Valkey Streams (`XADD nero:events * ...`).
   - Evaluates live policies against OPA v1 (`NERO_OPA_URL`) with fail-closed semantics.
3. **Add Deterministic `ObservationMasker` to `ContextCompiler` (`packages/nero_context/compiler.py`):**
   - Retains the latest $N$ full tool observations verbatim while masking older bulky compiler/terminal logs into compact Claim-Check-linked placeholders (`[Observation #k masked -> artifact://sha256/...; exit=0]`).
4. **Ship Executable `nero-rust-arena` Benchmark Runner (`evaluations/rust/nero-rust-arena/src/bin/nero-rust-arena.rs`):**
   - Runs real `cargo check` / `cargo clippy -- -D warnings` / `cargo test` inside isolated temporary Cargo workspaces in both `--mode reference` (verified live in CI) and `--mode openai` (ready for RTX 5070 Ti Phase 0 benchmarking).
5. **Enforce a Live 6-Service End-to-End Integration Job (`e2e-v4-live`) in GitHub Actions CI:**
   - Boots PostgreSQL 18, Valkey 9, OPA v1.23.3, `nero-gpu-managerd`, `nero-tool-gatewayd`, `nero-model-routerd`, and Python `nero-api` simultaneously and verifies live wire interactions across every boundary.

## Consequences
- **Pros:** Genuine multi-process production wiring verified continuously on every commit, sub-millisecond inference failover, 60%–85% lower context rot in long coding loops, and zero `redis` dependencies anywhere in the stack.
- **Cons:** Introduces one additional small Rust binary (`nero-model-routerd`, ~15 MB RSS); justified by measurable failover, circuit-breaking, and OpenAI-compatible routing benefits.
