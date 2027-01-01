---
updated: 2026-12-29
sources:
  - docs/adr/0027-v6-observability-victoriametrics-phoenix-qdrant-grafana.md
  - crates/nero-control-plane/src/observability.rs
  - infrastructure/podman/podman-compose.observability.yml
status: verified-live-in-podman
---

# Observability, Time-Series & Vector Portal

Four dedicated containers run beside the core Rust stack on `nero-net` with zero Redis and zero ClickHouse:

| Component | Port | Role | Verified Live Proof |
|---|---|---|---|
| **VictoriaMetrics** | `:8428` | Single-node TSDB + `vmui` (90d retention, 5s scrape, no Prometheus needed) | 6/6 scrape targets `UP`; PromQL queries in `0–4 ms` |
| **Grafana 13.0.2 OSS** | `:3000` | Two dashboards, each in English and Italian: databases (`nero-databases`) and NERO itself (`nero-ai-v6-obs`), over VM only | Provisioned via Git with zero clicks |
| **Arize Phoenix v23.4.0** | `:6006` | OpenTelemetry LLM trace waterfall, RAG drift, GraphQL + MCP server | Zero-dep Rust Protobuf OTLP encoder created live project `nero-ai-os` |
| **Qdrant (100% Rust)** | `:6333` | Mirror of NERO's 1024-dim `bge-m3` vectors (`nero_memory_v6`) + 2D cluster UI | Synced 7/7 live `bge-m3` points; semantic search in `1.75 ms` |

## Why These Four Won

- **VictoriaMetrics over Prometheus/TimescaleDB:** Fraction of the RAM, native PromQL/MetricsQL, single binary. TimescaleDB deprecated Promscale and lacks native PromQL.
- **Arize Phoenix over Langfuse v3:** Langfuse v3 requires ClickHouse, Redis, S3/MinIO, and Postgres. Phoenix runs in one container, speaks native OTLP/OpenInference Protobuf, and renders UMAP embedding drift directly.
- **PG19 + Qdrant Dual-Tier:** PG19 enforces ACID + `FORCE RLS`; Qdrant adds sub-2ms Rust HNSW search and a built-in 2D vector cluster visualizer at `:6333/dashboard`.

Related: [Blackwell STQ Inference](blackwell-stq-inference.md) · [Four-Stack Engineering](four-stack-engineering.md)
