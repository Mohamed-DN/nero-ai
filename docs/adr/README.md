# Architecture Decision Records (ADR — NERO AI v0.10.0)

Every major architectural decision in **NERO AI** is documented below with context, decision, rejected alternatives, and operational consequences.

> **Historical Status Note (v0.10.0):** NERO AI evolved from its initial v2/v3 Python + PG18 planning phase into a **100% pure-Rust 12-crate OS on PostgreSQL 19.0 + Valkey 9 + Basalt STQ** (`v0.7.0 → v0.10.0`). Early ADRs (`0001`, `0002`, `0009`, `0017`) remain preserved as design history and are marked **Superseded** where the live Rust-first PG 19.0 architecture replaced them (see ADRs `0023–0027` and [wiki/index.md](../../wiki/index.md)).

| ID | Title | Status |
|---|---|---|
| [ADR-0001](0001-temporal-single-source-of-truth.md) | Temporal as Single Source of Truth for Execution State (CQRS on PostgreSQL) | Superseded by PG19 `PgStore` + Rust Harness (Optional Adapter) |
| [ADR-0002](0002-langgraph-inside-temporal.md) | Executing LangGraph Inside Temporal Without a Separate Checkpointer | Superseded by Pure-Rust `nero-harness` ReAct Loop (`ADR-0026`) |
| [ADR-0003](0003-agents-as-declarative-manifests.md) | Agents as Versioned Declarative Manifests (Agents as Data) | Accepted |
| [ADR-0004](0004-action-risk-authorization-opa.md) | Action × Risk Class × Taint × Grant Authorization via OPA | Accepted |
| [ADR-0005](0005-separate-governance-repository.md) | Physical Separation of `nero-governance` Repository and Held-Out Evals | Accepted |
| [ADR-0006](0006-single-resident-gpu-model-and-batch-swap.md) | RTX 5070 Ti 16 GB Strategy: STQ/EXL3/DFlash, Rust Lease FSM & CPU Reflex | Accepted |
| [ADR-0007](0007-unified-bitemporal-memory-engine.md) | 10-Dimension Bi-Temporal Permanent Memory, `FORCE RLS` & Partitioned `halfvec` | Accepted (Upgraded to PG 19.0) |
| [ADR-0008](0008-model-independent-security-and-uncensored-support.md) | Model-Independent Security & Full Uncensored / Abliterated / Unbound / LoRA Support | **Accepted** |
| [ADR-0009](0009-progressive-stack-promotion-triggers.md) | Three-Tier Progressive Stack with Quantitative Promotion Triggers | Superseded by Rootless Podman 6+ Pure-Rust Stack (`ADR-0026–0027`) |
| [ADR-0010](0010-strict-personal-corporate-isolation.md) | Strict Technical Air-Gap Between Personal Platform and Corporate Environments | Accepted |
| [ADR-0011](0011-evals-before-autonomy-and-evolution.md) | Eval-First Discipline: Tamper-Proof Regression Gates Before Promotion | Accepted |
| [ADR-0012](0012-mcp-gateway-streamable-http-two-hop-auth.md) | Centralized MCP Gateway Over Streamable HTTP with Two-Hop OAuth 2.1 | Accepted (Upgraded to MCP 2026-07-28 `/mcp`) |
| [ADR-0013](0013-cognitive-os-15-components-classification.md) | 15-Component Cognitive OS Without Microservice Sprawl | Accepted |
| [ADR-0014](0014-persistent-granular-grants-and-sandbox-autonomy.md) | Persistent Granular Grants, Unrestricted Sandbox Autonomy & Low-Risk Auto-Deploy | Accepted |
| [ADR-0015](0015-recursive-self-improvement-dgm-archive-and-anti-gaming.md) | 11-Stage Recursive Self-Improvement with DGM Archive & Anti-Eval-Gaming | Accepted |
| [ADR-0016](0016-multi-agent-a2a-blackboard-and-bounded-spawning.md) | East-West A2A, Blackboard & Bounded Dynamic Specialist Spawning | Accepted |
| [ADR-0017](0017-hybrid-rust-python-architecture-and-interop.md) | Pragmatic Hybrid Rust + Python Architecture & HTTP/UDS-First Interoperability | Superseded by 100% Pure-Rust Core + Optional Voice Sidecar (`ADR-0024–0026`) |
| [ADR-0018](0018-rust-toolchain-anti-cheat-loop-and-rust-arena.md) | Autonomous Rust Development Loop, Anti-Cheat Enforcement & NERO Rust Arena | Accepted (5-Task Multi-File Arena in `v0.10.0`) |
| [ADR-0019](0019-valkey-9-and-glide-over-redis.md) | Standardize on Valkey 9 & Valkey GLIDE (Rust Core) Over Redis | Accepted |
| [ADR-0020](0020-camel-capabilities-and-mcp-schema-pinning.md) | CaMeL Capability Flow Separation & MCP Cryptographic Tool Schema Pinning | Accepted |
| [ADR-0021](0021-temporal-claim-check-and-mast-guards.md) | Temporal Claim-Check Pattern, Activity Heartbeats & MAST Multi-Agent Guards | Accepted |
| [ADR-0022](0022-proxmox-sandbox-isolation-and-sleep-time-compute.md) | Proxmox Multi-Tier Sandbox Isolation Spectrum & Letta Sleep-Time Compute | Accepted |
| [ADR-0023](0023-zero-credentials-egress-proxy-and-admin-auth.md) | Zero-Credentials-in-Sandbox, Anti-SSRF Egress Proxy & Admin Control-Plane Auth | Accepted |
| [ADR-0024](0024-rust-model-router-observation-masking-and-live-e2e.md) | Rust OpenAI Model Router, Observation Masking Context Compiler & Live E2E Wiring | Accepted |
| [ADR-0025](0025-v5-sentinel-engine-wasm-sandbox-and-ast-sql-guard.md) | NERO AI v5.0 — Pure-Rust Sentinel Engine, WASI-Hardened Code-as-Data & Lexical/AST SQL Guard | Accepted |
| [ADR-0026](0026-v6-basalt-blackwell-harness-hooks-and-voice.md) | NERO AI v6.0 — Blackwell Basalt STQ Primary + Ollama Failover, Pure-Rust Autonomous Harness, Lifecycle Hooks & Local Voice | Accepted |
| [ADR-0027](0027-v6-observability-victoriametrics-phoenix-qdrant-grafana.md) | NERO AI v6.1 — Top-Tier AI, Time-Series & Vector Intelligence Observability Portal (VictoriaMetrics + Grafana 13 + Arize Phoenix + Qdrant Rust) | Accepted |
| [ADR-0028](0028-v1-wasm-sandbox-sse-streaming-and-full-pg19-durability.md) | NERO AI v1.0.0 — Embedded Fuel-Metered WebAssembly Sandbox (`wasmi 2.0`), SSE Streaming, MCP 2026-07-28 Hardening & Full PG 19.0 Durability | **Accepted (v1.0.0)** |
| [ADR-0029](0029-sentinel-real-inventory-and-read-only-collector.md) | Sentinel Inventory of Registered Databases & Read-Only Collector | Accepted |
| [ADR-0030](0030-sentinel-alerts-telegram-and-daily-report.md) | Sentinel Alerts, Telegram Messages & Daily Report | Accepted |
| [ADR-0031](0031-sentinel-discovery-on-allowed-addresses.md) | Sentinel Discovery on Allowed Addresses | Accepted |
| [ADR-0032](0032-sentinel-oracle-collector-in-its-own-process.md) | Sentinel Oracle Collector in Its Own Process | Accepted |
| [ADR-0033](0033-sentinel-reads-checkmk-and-enterprise-manager.md) | Sentinel Reads Checkmk and Enterprise Manager | Accepted |
| [ADR-0034](0034-sentinel-diagnosis-notes-and-approvals.md) | Sentinel Diagnosis, Repair Notes and Approvals | Accepted |
| [ADR-0035](0035-library-of-scripts-and-procedures.md) | A Library of the Operator's Scripts and Procedures | Accepted |
| [ADR-0036](0036-work-and-personal-memory.md) | Work and Personal Memory | Accepted |
| [ADR-0037](0037-links-and-runnable-scripts.md) | Links Between Documents and Scripts That Can Run | Accepted |
| [ADR-0038](0038-charts-from-stored-readings.md) | Charts from Stored Readings | Accepted |
