# ADR-0017: Pragmatic Hybrid Rust + Python Architecture & HTTP/UDS-First Interoperability

- **Status:** Accepted (New in v3)
- **Date:** 2026-12-25

## Context
Pure Python suffers from GIL/GC latency jitter, higher always-on memory footprints, and weaker static concurrency guarantees in critical infrastructure daemons. Conversely, rewriting LangGraph, Temporal (`temporalio-langgraph`), OpenHands SDK, DSPy/GEPA, or Unsloth in Rust would sacrifice massive AI ecosystem velocity with minimal gain.

## Decision
- Adopt a **pragmatic hybrid monorepo** (`Cargo.toml` + `pyproject.toml`):
  - **Rust** owns latency-, concurrency-, and safety-critical infrastructure: `nero-contracts`, `nero-gpu-manager` (Tokio 16 GB Lease FSM), `nero-tool-gateway` (Axum/DashMap Zero-Trust PEP + SHA-256 audit chain), and `nero-cli` (Clap static binary), plus `evaluations/rust/nero-rust-arena`.
  - **Python 3.13** owns cognitive orchestration, Temporal + LangGraph workflows, OpenHands SDK, 10D memory logic, World Model, Goals, RSI/Dreaming/Arena orchestration, Voice agents, and FastAPI Mission Control.
  - **Zero empty stub crates:** create additional Rust crates (e.g., `nero-model-router`, `nero-python-bindings`) only when needed or when profiling proves a bottleneck.
- **Interoperability:** Default to **local HTTP / Unix Domain Socket JSON** between Rust daemons and Python services (zero ABI fragility, independent restarts). Introduce **PyO3 + Maturin** native extensions strictly when profiling proves an in-process CPU bottleneck (>10 ms p95).

## Consequences
- **Pros:** Best-of-both-worlds performance and AI ecosystem velocity; static Rust CLI remains operational during incidents even if Python breaks.
- **Cons:** Dual-toolchain CI (`cargo` + `uv/pytest`), fully automated in `.github/workflows/ci.yml`.
