# ADR-0017: Rust-First Autonomous OS Core & Thin Optional Python AI-SDK Adapter

- **Status:** Accepted (Updated for v4.0)
- **Date:** 2026-12-25

## Context
In v3.x, NERO split its core logic across both Rust (`crates/`) and Python (`packages/`, `apps/api/`). Deep forensic auditing revealed that duplicating domain models, policy evaluators, audit chains, and control-plane endpoints across two languages creates parity drift, unnecessary memory overhead, and slower cold starts.

## Decision
1. **Make Rust (`Cargo` workspace, 10 crates) the Single Source of Truth for 100% of NERO's OS Core:**
   - `crates/nero-contracts` — shared wire & domain contracts
   - `crates/nero-gpu-manager` (`nero-gpu-managerd`) — RTX 5070 Ti 16 GB TTL Lease FSM, priority waiter queue, OOM failover
   - `crates/nero-model-router` (`nero-model-routerd`) — OpenAI-compatible LLM gateway, circuit breakers, exact cache, automatic failover
   - `crates/nero-tool-gateway` (`nero-tool-gatewayd`) — Zero-Trust PEP, MCP 2026-07-28 stateless `/mcp`, SHA-256 tool pinning, Anti-SSRF Egress Proxy, CaMeL Capability Lattice, live OPA v1 HTTP client, pure-Rust async Valkey 9 client (zero `redis` crates), constant-time Admin Auth, SHA-256 audit chain
   - `crates/nero-memory` — 10D Bi-Temporal Memory, HippoRAG 2 PPR, Context Compiler, JetBrains Observation Masking, Temporal Claim-Check Store
   - `crates/nero-cognitive` — World Model, Persistent Goals, Reflex Router, Bounded Spawner, UC Berkeley MAST Guard
   - `crates/nero-evolution` — Tamper-Proof Evaluator, 11-Stage DGM RSI, AZR Self-Play, Letta Sleep-Time Dreaming, Skill Factory, Model/Rust Arena
   - `crates/nero-control-plane` (`nero-apid`) — unified Axum 0.8 Control Plane, embedded Mission Control v4.0 UI, SSE, W3C `traceparent`, Prometheus `/metrics`
   - `crates/nero-cli` (`nero`) — static operator CLI
   - `evaluations/rust/nero-rust-arena` (`nero-rust-arena`) — executable isolated-workspace Cargo benchmark runner
2. **Relegate Python Strictly to a Thin Optional AI-SDK Adapter (`adapters/python-ai-sdk/`):**
   - Python contains **zero duplicated OS/governance/memory logic**.
   - Used exclusively as a lightweight HTTP client wrapper when integrating upstream Python-only AI/ML frameworks (`temporalio-langgraph`, `openhands.sdk`, `unsloth` QLoRA, `livekit-agents`) in Phases 2–4.

## Consequences
- **Pros:** Single source of truth in memory-safe Rust, <20 ms boot time, ~20 MB always-on RSS, zero GC stalls, zero cross-language parity drift, zero `redis` dependencies, and zero `cargo-deny` advisories.
- **Cons:** Python-only upstream SDKs (`OpenHands`, `LangGraph`, `Unsloth`) communicate with NERO's Rust daemons over clean local HTTP/JSON contracts (`adapters/python-ai-sdk/nero_sdk.py`).
