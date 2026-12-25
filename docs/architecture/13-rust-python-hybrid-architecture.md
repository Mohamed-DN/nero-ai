# 13 — Rust-First Architecture (v4.0), Thin Python SDK Adapter & Autonomous Rust Toolchain

> **Engineering Rule ([ADR-0017](../adr/0017-hybrid-rust-python-architecture-and-interop.md)):** In **NERO AI v4.0**, **100% of the NERO Operating System core runs natively in Rust** as a single compiled Cargo workspace with zero duplicated business logic. Python is retained strictly as an optional thin HTTP SDK adapter (`adapters/python-ai-sdk/`) solely for upstream Python-only AI/ML libraries (`temporalio-langgraph`, `openhands.sdk`, `unsloth`, `livekit-agents`).

---

## 1. Per-Component Language Allocation (v4.0 Rust-First)

| Component | Language & Crate | Role |
|---|---|---|
| **Control Plane & Mission Control v4.0 Server** | **Rust** (`crates/nero-control-plane` / `nero-apid`) | Axum 0.8 REST/SSE API, embedded HTML dashboard, Admin Auth, W3C `traceparent`, Prometheus `/metrics` |
| **Zero-Trust Tool, MCP 2026-07-28 & Egress Gateway** | **Rust** (`crates/nero-tool-gateway` / `nero-tool-gatewayd`) | Stateless `/mcp`, SHA-256 Tool Pinning, Anti-SSRF Egress Proxy, CaMeL Lattice, live OPA v1, pure-Rust Valkey 9 client, SHA-256 audit chain |
| **GPU Lease Manager (RTX 5070 Ti 16 GB)** | **Rust** (`crates/nero-gpu-manager` / `nero-gpu-managerd`) | TTL Lease FSM, heartbeat renewal, priority waiter queue with prefix affinity, OOM failover |
| **OpenAI-Compatible Model Router** | **Rust** (`crates/nero-model-router` / `nero-model-routerd`) | Per-backend Circuit Breakers, exact cache, automatic Basalt/ExLlamaV3 → `ik_llama.cpp`/`llama.cpp` failover |
| **10D Memory, HippoRAG 2 PPR, Context & Claim-Check** | **Rust** (`crates/nero-memory`) | Bi-temporal memory, quarantine anti-poisoning, Hybrid RRF, PPR, JetBrains Observation Masking, Claim-Check Store |
| **Cognitive OS & MAST Guards** | **Rust** (`crates/nero-cognitive`) | World Model blast radius, Persistent Goals, Reflex Router, Bounded Spawner, MAST Guard |
| **Evolution, RSI, Dreaming, Skills & Arenas** | **Rust** (`crates/nero-evolution`) | Tamper-Proof Evaluator, 11-Stage DGM RSI, AZR Self-Play, Letta Sleep-Time Dreaming, Skill Factory, Model/Rust Arena |
| **Operator CLI & Executable Rust Arena Harness** | **Rust** (`crates/nero-cli`, `evaluations/rust/nero-rust-arena`) | Static incident CLI + isolated Cargo workspace compiler/clippy/test runner (`--mode reference` & `--mode openai`) |
| **Optional Upstream ML/Agent SDK Workers** | **Python 3.13** (`adapters/python-ai-sdk/nero_sdk.py`) | Thin HTTP client strictly for Python-only upstream SDKs (`temporalio-langgraph`, `openhands.sdk`, `unsloth`, `livekit-agents`) |

---

## 2. Interoperability & Zero-Bloat Dependency Discipline

- **Single Compiled Workspace:** All 10 Rust crates share workspace dependencies in `Cargo.toml`, compile with `clippy -- -D warnings` + `unwrap_used = "deny"`, and pass `cargo-deny` with **zero advisories** (`jiff 0.2` replaces unmaintained `chrono`) and **zero `redis` crates** (pure-Rust Tokio RESP client talking natively to Valkey 9).
- **HTTP/UDS JSON Contracts:** Optional Python ML workers talk to Rust `nero-apid`, `nero-tool-gatewayd`, `nero-gpu-managerd`, and `nero-model-routerd` over local HTTP with `X-Nero-Admin-Token` and W3C `traceparent` headers — zero fragile FFI coupling.

---

## 3. Complete Autonomous Rust Toolchain (Available to `nero-rust-engineer` in Sandbox)

| Category | Tools | Purpose |
|---|---|---|
| **Core & LSP** | `rustup`, `rustc`, `cargo`, `rust-analyzer` | Compilation, workspace builds, real-time LSP types/traits/borrows |
| **Formatting & Linting** | `rustfmt`, `clippy` (`-D warnings`) | Zero-warning idiomatic Rust enforcement |
| **Testing & Verification** | `cargo-nextest`, `proptest`, `miri`, `loom`, `cargo-mutants`, `cargo-fuzz`, `cargo-llvm-cov` | Fast parallel tests, property invariants, UB detection, concurrency permutation checks, mutation & coverage verification |
| **Supply Chain & API Safety** | `cargo-audit`, `cargo-deny`, `cargo-semver-checks`, `cargo-expand` | RustSec advisory scanning, license/duplicate enforcement (`deny.toml`), breaking-change detection, macro debugging |
| **Performance** | `Criterion.rs`, `cargo-flamegraph` | Statistical regression benchmarking & CPU flamegraph profiling |
| **Grounded Docs Access** | `cargo doc --no-deps`, local `docs.rs` mirror, Rust Book, Rustonomicon | Agents inspect exact installed crate versions to prevent hallucinated APIs |
