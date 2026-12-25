# 13 — Hybrid Rust + Python Architecture, Interoperability & Rust Toolchain

> **Engineering Rule ([ADR-0017](../adr/0017-hybrid-rust-python-architecture-and-interop.md)):** Never rewrite mature Python AI orchestration in Rust for fashion. Use Rust strictly where **tail latency, concurrency determinism, low always-on RAM, memory safety, and zero-GC stability** deliver measurable infrastructure wins.

---

## 1. Per-Component Language Decision Matrix

| Component | Chosen Language | Rationale |
|---|---|---|
| **GPU Lease Manager & Model Lifecycle** (`crates/nero-gpu-manager`) | **Rust** | Deterministic async Tokio state machine, sub-millisecond priority arbitration, zero GC stalls during preemption, direct NVML telemetry, <20 MB RSS |
| **Zero-Trust Tool Gateway & Audit Chain** (`crates/nero-tool-gateway`) | **Rust** | Hot-path PEP sitting in front of every tool call: Axum + Tower + `DashMap` idempotency + SHA-256 chaining + `rustls` TLS with microsecond overhead |
| **Shared Wire Contracts** (`crates/nero-contracts`) | **Rust** (mirrored in Pydantic v2) | Strict serde schema enforcement across Rust daemons & CLI |
| **Operator CLI** (`crates/nero-cli`) | **Rust** (`clap`) | Single static binary, instant startup (<15 ms), works even if Python venv is broken during incident response / kill switch |
| **NERO Rust Arena Harness** (`evaluations/rust/`) | **Rust** | Native `cargo` workspace evaluating real ownership, Tokio async, trait, and concurrency tasks |
| **Model Router / Sandbox Controller / Resource Monitor** | **Rust** *(Phases 1–3 expansion)* | High-concurrency streaming proxy (`hyper`/`axum`) and low-overhead process/cgroup supervision |
| **Agent Orchestration (LangGraph + Temporal)** | **Python 3.13** | Official `temporalio-langgraph` GA SDK and LangGraph ecosystem are native Python |
| **Coding Harness (OpenHands Software Agent SDK)** | **Python 3.13** | Native OpenHands SDK (`openhands.sdk`, `tools`, `workspace`, `agent_server`) |
| **Cognitive Modules (Memory, World Model, Goals, Dreaming, RSI, Arena)** | **Python 3.13** | Rapid iteration, DSPy/GEPA/Unsloth integration, rich AI tooling |
| **Context Compiler & Hybrid RRF Post-Processor** | **Python 3.13** *(PyO3 trigger)* | Starts in pure Python; migrate hot tokenization/packing to Rust via **PyO3 + Maturin** ONLY if profiling exceeds 10 ms p95 |
| **Voice Pipeline (LiveKit Agents + Whisper + Qwen3-TTS)** | **Python 3.13** *(C++/Rust kernels under the hood)* | Official `livekit-agents` Python SDK + CTranslate2/PyTorch backends |
| **Mission Control Frontend** | **HTML/CSS/JS → TypeScript** | Clean zero-build embedded dashboard in v3.0; graduates to TypeScript SPA in Phase 6 |

---

## 2. Interoperability Strategy (Simplest Thing That Works — No Premature FFI)

| Pattern | Verdict for NERO v3 | When to Use |
|---|---|---|
| **Local HTTP / Unix Domain Socket (JSON over Axum ↔ FastAPI)** | **Primary (Default)** | Between Python Control Plane (`apps/api`, Temporal workers) and Rust daemons (`nero-gpu-manager`, `nero-tool-gateway`). Zero ABI coupling, independent restarts/upgrades, trivial observability via OTel trace headers. |
| **Valkey 9 + Valkey GLIDE (Shared Rust Core)** | **Primary Hot-State & Streams Bus (Phase 2+)** | Both Rust daemons and Python async workers connect to **Valkey 9** (BSD-3-Clause; zero Redis — [ADR-0019](../adr/0019-valkey-9-and-glide-over-redis.md)) via `valkey-glide`'s shared Rust core (`glide-core`) for sub-millisecond `HEXPIRE` grant/idempotency caching, kill-switch fan-out, and Valkey Streams. |
| **PyO3 + Maturin native extension** | **Measured Hot-Path Trigger Only** | Introduce a `crates/nero-python-bindings` crate ONLY when profiling proves a tight in-process CPU loop (e.g., Context Compiler token packing or high-frequency AST/diff checks) exceeds 10 ms p95. Avoid frequent small FFI boundary crossings. |
| **gRPC (`tonic` + `prost`)** | **Tier-2 Cross-Host Trigger** | Promote when streaming high-rate binary audio or dense cross-VLAN GPU telemetry between Proxmox and the workstation. |
| **Subprocess JSON-RPC** | **Sandbox Tooling Only** | Invoking `cargo`, `rust-analyzer`, `opa`, and `nero-cli` inside isolated sandboxes. |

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
