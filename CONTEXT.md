# NERO AI — Ubiquitous Language (`CONTEXT.md`)

Shared domain terms used identically across Rust crates, OPA policies, SQL migrations, API routes, docs, and the LLM Wiki (Matt Pocock MStack convention).

| Term | Exact Meaning in NERO AI | Source of Truth |
|---|---|---|
| **Control Plane (`nero-apid`)** | Single Axum 0.8 HTTP server hosting REST endpoints, Mission Control UI (`/`), public site (`/site`), and Prometheus `/metrics`. | `crates/nero-control-plane/` |
| **Dual-Engine Router** | `ModelRouter` sending `coder` and `general` to Basalt v0.12.0 first, failing over within the same request to Ollama if Basalt is unavailable. | `crates/nero-model-router/src/lib.rs` |
| **GPU Lease** | Exclusive TTL lock over the RTX 5070 Ti 16 GB VRAM budget (`14,800 MiB` safe ceiling), preemptable by higher priority (`P0` Voice > `P3` Dreaming). | `crates/nero-gpu-manager/src/lib.rs` |
| **Lifecycle Hook** | Deterministic Rust rule or HTTP webhook running at 9 points (`SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `OnError`, `PreCompact`, `Stop`, `SubagentStop`, `SessionEnd`), including `BuiltinMemoryIsolationGuard`. | `crates/nero-harness/src/hooks.rs` |
| **Ghost Mode (`secret_readonly`)** | Private memory mode that READS 10D memory for context but writes ZERO episodes/traces/cache/localStorage and blocks `memory_write`. | `crates/nero-contracts/src/lib.rs`, `crates/nero-harness/src/agent_loop.rs` |
| **Blackbox Mode (`detached`)** | Completely air-gapped stateless mode: ZERO memory read, ZERO memory/trace/cache writes, blocks ALL `memory_*` tools. | `crates/nero-contracts/src/lib.rs`, `crates/nero-harness/src/agent_loop.rs` |
| **Memory Area and Choice** | Each memory, document and chat is `work`, `personal` or `unsorted`. The operator's choice (`all`, `work`, `personal`) decides what is read and where new things are saved (ADR-0036). | `crates/nero-control-plane/src/memory_choice.rs`, `database/migrations/013_memory_areas.sql` |
| **Native Rust ReAct Harness** | Pure-Rust multi-turn tool-calling runtime (`crates/nero-harness`) with 3-tier KV-cacheable `PromptCompiler` (`SOUL.md`), DeepSeek `reasoning_content` + `reasoning_effort`, **20 built-in tools** (including autonomous `skill_create` and 6 for databases), parallel read-only `JoinSet` fan-out, runaway duplicate-call guard, append-only Session Fork/Compact/ShareGPT, and native Cron Scheduler. | `crates/nero-harness/src/` |
| **3-Tier Prompt Compiler** | Deterministic prompt assembler separating Tier 1 Stable (`SOUL.md` + mode contract, `stable_prefix_sha256` for Basalt KV prefix cache), Tier 2 Context (active skills), and Tier 3 Volatile (10D memory + compacted summary). Stripped completely in Blackbox mode. | `crates/nero-harness/src/prompt_compiler.rs`, `SOUL.md` |
| **PG19 Persistence (`PgStore`)** | Pure-Rust `tokio-postgres` store hydrating and writing through `memory.items` (`FORCE RLS`), `tasks.missions`, `goals.items`, and `security.audit_events` to live PostgreSQL 19.0 while guaranteeing 0 SQL writes in Ghost/Blackbox. | `crates/nero-control-plane/src/pg_store.rs` |
| **Local `*.darknero.com` Proxy** | Rootless Caddy reverse proxy bound strictly to `127.0.0.1:8080` (`auto_https off`) routing local `*.darknero.com` hostnames with zero public exposure. | `infrastructure/local-domains/Caddyfile` |
| **Stop Gate (`block_stop`)** | `Stop` hook verdict that refuses early exit of a `/goal` run while any acceptance criterion stays unsatisfied. | `crates/nero-harness/src/goal_loop.rs` |
| **MCP Pin** | Canonical SHA-256 hash of an MCP tool description and JSON Schema approved by the operator; any runtime drift blocks the call (rug-pull defense). | `crates/nero-tool-gateway/src/lib.rs` |
| **Persistent Grant** | Scoped authorization (`project × environment × agent × tool × max_risk_class`) synced to Valkey 9 with `HEXPIRE` TTL and instant `HDEL` revocation. | `policies/tools.rego`, `database/migrations/004_*.sql` |
| **CaMeL Gate** | Capability separation blocking untrusted external data from steering privileged tool calls or exfiltrating private data. | `crates/nero-tool-gateway/src/camel.rs` |
| **Sentinel** | Deterministic DBA engine: Holt/MAD/CUSUM forecasting, 100-line pre-crash Watcher, AST read-only SQL Guard, HypoPG advisor, RALPH decision gate, A–Z fleet. | `crates/nero-sentinel/` |
| **Vector Mirror** | Asynchronous sync of NERO's 1024-dim `bge-m3` embeddings from authoritative PG19 memory into Qdrant (`nero_memory_v6`) for 2D cluster inspection. | `crates/nero-control-plane/src/observability.rs` |
| **OTLP Wire Frame** | Zero-dependency Rust Protobuf `ExportTraceServiceRequest` sent to Arize Phoenix (`POST /v1/traces`) carrying OpenInference attributes. | `crates/nero-control-plane/src/observability.rs` |
| **LLM Wiki (`wiki/`)** | Persistent, interlinked Markdown knowledge base maintained across sessions (`SCHEMA.md`, `index.md`, `log.md`, topic pages) per Karpathy's AStack. | `wiki/SCHEMA.md` |
| **Rust Arena** | Isolated temporary Cargo harness verifying real LLM Rust patches via `cargo check`, `clippy -D warnings`, `cargo test`, and `inspect_rust_diff` anti-cheat. | `evaluations/rust/nero-rust-arena/` |
