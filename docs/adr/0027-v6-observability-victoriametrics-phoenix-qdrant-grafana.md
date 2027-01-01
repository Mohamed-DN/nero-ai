# ADR-0027: NERO AI v6.1 — Top-Tier AI, Time-Series & Vector Intelligence Observability Portal (VictoriaMetrics + Grafana 13 OSS + Arize Phoenix + Qdrant Rust)

- **Status:** Accepted
- **Date:** 2026-12-29
- **Extends:** [ADR-0007](0007-unified-bitemporal-memory-engine.md), [ADR-0019](0019-valkey-9-and-glide-over-redis.md), [ADR-0026](0026-v6-basalt-blackwell-harness-hooks-and-voice.md)

## Context

Operating a proactive, autonomous multi-agent AI OS on a single NVIDIA RTX 5070 Ti (16 GB Blackwell) requires deep, visual, real-time insight across four distinct analytical dimensions:

1. **Time-Series System, GPU & AI Performance Telemetry:** Request rates, decode throughput (`tok/s`), latency trends, VRAM/power/temperature, circuit-breaker failovers, lifecycle hook denials, and Sentinel forecasting series.
2. **AI / LLM & Multi-Agent Trace Forensics:** Full OpenTelemetry / OpenInference span waterfalls showing exact prompts, retrieved memory citations, reasoning tokens, tool calls, and RAG embedding drift.
3. **Vector Space & Semantic Memory Exploration:** Visual inspection of 1024-dim `bge-m3` embeddings, semantic clusters (2D UMAP/PCA projections), payload filtering, and HNSW retrieval health.
4. **Unified Executive & Engineering Dashboards:** Zero-click auto-provisioned dashboards combining time-series metrics and PostgreSQL 18 relational analytics without requiring heavyweight enterprise clusters or violating NERO's **Zero Redis** invariant.

### Evaluation of 2026 Open-Source Candidates

| Domain | Selected Winner | Evaluated Alternatives & Why Deferred |
|---|---|---|
| **Time-Series DB** | **VictoriaMetrics (Single-Node)** (`:8428`) | **Prometheus** consumes 5–10× more RAM and lacks built-in long-term compression; **TimescaleDB** lacks native PromQL (Promscale deprecated) and adds relational planner overhead for high-frequency scraping; **GreptimeDB** (Rust) is an excellent future promotion target if multi-node S3-backed SQL+PromQL+Logs+Traces unification is needed. VictoriaMetrics delivers native PromQL/MetricsQL, built-in `vmui`, direct Prometheus scraping (`-promscrape.config`) with zero separate Prometheus server, and ~50–150 MB RAM footprint. |
| **LLM & Agent Traces** | **Arize Phoenix (`v23+`)** (`:6006`) | **Langfuse v3** (MIT) is strong for multi-team ClickHouse scale, but requires 4 extra stateful services (**ClickHouse + Redis + S3/MinIO + Postgres**), violating NERO's Zero-Redis & single-operator RAM budget. **Arize Phoenix** runs as a single OTel/OpenInference-native container accepting `POST /v1/traces` (OTLP/JSON & gRPC) with built-in **RAG embedding drift & UMAP cluster visualization** and zero Redis/ClickHouse overhead. |
| **Vector Analytics Portal** | **Dual-Tier: PostgreSQL 18 + `pgvector` (ACID Truth) + Qdrant Rust (`:6333`)** | PostgreSQL 18 + `pgvector` (`halfvec(1024)`) + `FORCE RLS` remains the authoritative ACID memory store, while **Qdrant (100% Rust)** mirrors embeddings into `nero_memory_v6` to provide an instant built-in **Web Dashboard (`:6333/dashboard`) with interactive 2D UMAP/PCA cluster graph visualization**, native Prometheus `/metrics`, and sub-millisecond Rust HNSW search. (`pgvectorscale` StreamingDiskANN remains a drop-in PG18 upgrade path for >10M vectors.) |
| **Unified Dashboard** | **Grafana 13 OSS (`:3000`) + Mission Control v6.1 (`:8000`)** | Grafana auto-provisions both **VictoriaMetrics** (default PromQL) and **PostgreSQL 18 (`nero`)** datasources plus a 10-panel NERO AI dashboard (`nero-ai-v6-obs`) via Git-versioned YAML/JSON. Mission Control embeds live SVG `tok/s` & latency sparklines plus one-click live-probed portal pills. |

> Changed by [ADR-0038](0038-charts-from-stored-readings.md): Grafana reads VictoriaMetrics only, and has two dashboards in two languages.

## Decision

1. **Add `crates/nero-control-plane/src/observability.rs` (Zero Extra Daemons in Core Rust):**
   - Maintain a bounded 500-sample `AiTelemetryPoint` time-series ring buffer exposed at `GET /api/v1/observability/timeseries`.
   - Enrich `nero-apid /metrics` with `nero_ai_chat_requests_total`, `nero_ai_chat_tokens_total`, `nero_ai_chat_latency_ms_last`, `nero_ai_chat_tps_last`, `nero_harness_hooks_fired_total`, `nero_harness_hooks_blocked_total`, `nero_vector_points_synced_total`, and `nero_otlp_spans_exported_total`.
   - Emit real **OpenTelemetry / OpenInference OTLP HTTP/JSON spans** (`NERO_OTLP_TRACES_URL`) on every `/api/v1/chat` and `/api/v1/harness/tools/dispatch` invocation directly to **Arize Phoenix**.
   - Provide `POST /api/v1/observability/vector/sync` and `POST /api/v1/observability/vector/search` (`NERO_QDRANT_URL`) to mirror NERO's 1024-dim `bge-m3` embeddings into Qdrant's `nero_memory_v6` collection.
   - Provide `GET /api/v1/observability/portals` probing live reachability of Grafana, VictoriaMetrics, Arize Phoenix, Qdrant, and Basalt.
2. **Ship Git-Versioned Rootless Podman Observability Stack (`infrastructure/podman/podman-compose.observability.yml`):**
   - Package VictoriaMetrics, Qdrant Rust, Arize Phoenix, and auto-provisioned Grafana OSS on `nero-net` with **zero Redis** and **zero manual UI setup**.

## Consequences

- **Positive:** Complete 360° visibility across AI reasoning traces, RAG vector spaces (2D graphs), PromQL/MetricsQL time-series history (90-day retention), GPU Blackwell throughput, and Zero-Trust security metrics — all self-hosted in ~600 MB extra RAM with zero Redis.
- **Trade-off:** Qdrant operates as an asynchronous analytical/visual mirror of PostgreSQL 18 memory rather than replacing PG18's `FORCE RLS` ACID guarantees; syncing is idempotent via deterministic UUID point IDs.
