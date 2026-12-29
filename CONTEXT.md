# NERO AI — Ubiquitous Language (`CONTEXT.md`)

Shared domain terms used identically across Rust crates, OPA policies, SQL migrations, API routes, docs, and the LLM Wiki (Matt Pocock MStack convention).

| Term | Exact Meaning in NERO AI | Source of Truth |
|---|---|---|
| **Control Plane (`nero-apid`)** | Single Axum 0.8 HTTP server hosting REST endpoints, Mission Control UI (`/`), public site (`/site`), and Prometheus `/metrics`. | `crates/nero-control-plane/` |
| **Dual-Engine Router** | `ModelRouter` sending `coder` and `general` to Basalt v0.12.0 first, failing over within the same request to Ollama if Basalt is unavailable. | `crates/nero-model-router/src/lib.rs` |
| **GPU Lease** | Exclusive TTL lock over the RTX 5070 Ti 16 GB VRAM budget (`14,800 MiB` safe ceiling), preemptable by higher priority (`P0` Voice > `P3` Dreaming). | `crates/nero-gpu-manager/src/lib.rs` |
| **Lifecycle Hook** | Deterministic Rust rule or HTTP webhook running at 7 points (`SessionStart`, `PreToolUse`, `PostToolUse`, `OnError`, `PreCompact`, `Stop`, `SubagentStop`). | `crates/nero-harness/src/hooks.rs` |
| **Stop Gate (`block_stop`)** | `Stop` hook verdict that refuses early exit of a `/goal` run while any acceptance criterion stays unsatisfied. | `crates/nero-harness/src/goal_loop.rs` |
| **MCP Pin** | Canonical SHA-256 hash of an MCP tool description and JSON Schema approved by the operator; any runtime drift blocks the call (rug-pull defense). | `crates/nero-tool-gateway/src/lib.rs` |
| **Persistent Grant** | Scoped authorization (`project × environment × agent × tool × max_risk_class`) synced to Valkey 9 with `HEXPIRE` TTL and instant `HDEL` revocation. | `policies/tools.rego`, `database/migrations/004_*.sql` |
| **CaMeL Gate** | Capability separation blocking untrusted external data from steering privileged tool calls or exfiltrating private data. | `crates/nero-tool-gateway/src/camel.rs` |
| **Sentinel** | Deterministic DBA engine: Holt/MAD/CUSUM forecasting, 100-line pre-crash Watcher, AST read-only SQL Guard, HypoPG advisor, RALPH decision gate, A–Z fleet. | `crates/nero-sentinel/` |
| **Vector Mirror** | Asynchronous sync of NERO's 1024-dim `bge-m3` embeddings from authoritative PG19 memory into Qdrant (`nero_memory_v6`) for 2D cluster inspection. | `crates/nero-control-plane/src/observability.rs` |
| **OTLP Wire Frame** | Zero-dependency Rust Protobuf `ExportTraceServiceRequest` sent to Arize Phoenix (`POST /v1/traces`) carrying OpenInference attributes. | `crates/nero-control-plane/src/observability.rs` |
| **LLM Wiki (`wiki/`)** | Persistent, interlinked Markdown knowledge base maintained across sessions (`SCHEMA.md`, `index.md`, `log.md`, topic pages) per Karpathy's AStack. | `wiki/SCHEMA.md` |
| **Rust Arena** | Isolated temporary Cargo harness verifying real LLM Rust patches via `cargo check`, `clippy -D warnings`, `cargo test`, and `inspect_rust_diff` anti-cheat. | `evaluations/rust/nero-rust-arena/` |
