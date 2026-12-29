# NERO AI — Wiki Index

Content catalog of compiled knowledge pages. Read this file first before querying individual pages.

## Audits & Honest Evaluations

- [Honest 4-Axis Evaluation (v0.7.0)](audits/honest-4-axis-evaluation.md) — Separate, uninflated assessment of Idea, Specification, Implementation, and Product with exact gaps and evidence. *(updated 2026-12-29, 6 sources)*

## Architecture & Engineering Concepts

- [Blackwell STQ Inference & Single-GPU Discipline](concepts/blackwell-stq-inference.md) — Measured RTX 5070 Ti 16 GB results for Basalt v0.12.0 (`Muse 30B Unbound` vs `Qwen4 35B-A3B` vs `Ollama 14B`), `kv=fp8` math, and failover rules. *(updated 2026-12-29, 4 sources)*
- [Zero-Trust Harness, Hooks & PG19 Security](concepts/zero-trust-harness.md) — How `nero-harness`, `OPA v1`, `Valkey 9`, `MCP SHA-256 pinning`, and `PostgreSQL 19.0 FORCE RLS` separate uncensored LLM reasoning from execution safety. *(updated 2026-12-29, 5 sources)*
- [Observability, Time-Series & Vector Portal](concepts/observability-and-vectors.md) — Why VictoriaMetrics, Grafana 13 OSS, Arize Phoenix (Protobuf OTLP), and Qdrant Rust won over Prometheus, TimescaleDB, and Langfuse v3. *(updated 2026-12-29, 3 sources)*
- [Four-Stack & Anti-Slop Engineering System](concepts/four-stack-engineering.md) — How GStack, PStack, MStack, AStack, `DESIGN.md`, `Impeccable`, `Taste Skill`, `Emil Kowalski`, `Unslop`, `Humanizer`, and `stop-slop` work together inside NERO AI. *(updated 2026-12-29, 15 sources)*

## Meta

- [Wiki Schema & Operations](SCHEMA.md) — Ingest, Query, and Lint conventions.
- [Chronological Wiki Log](log.md) — Append-only timeline of ingests and lint passes.
