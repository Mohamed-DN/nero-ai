# NERO AI — Wiki Index

Content catalog of compiled knowledge pages. Read this file first before querying individual pages.

## Handover & Audits

- [Private tool dispatch](audits/private-tool-dispatch.md) covers the Ghost and Blackbox memory checks and the remaining persistence tests.

- [Universal AI & Operator Handover (v1.0.0)](../HANDOVER.md) — Copy-paste bootstrap prompt for any AI, live topology (`*.nero.localhost`), solved pitfalls, and P0–P3 backlog. *(updated 2026-12-29)*
- [Honest 4-Axis Evaluation (v1.0.0)](audits/honest-4-axis-evaluation.md) — Separate, uninflated assessment of Idea, Specification, Implementation, and Product with exact gaps and evidence. *(updated 2026-12-29, 8 sources)*

## Architecture & Engineering Concepts

- [Blackwell STQ Inference & Single-GPU Discipline](concepts/blackwell-stq-inference.md) — Measured RTX 5070 Ti 16 GB results for Basalt v0.12.0 (`Muse 30B Unbound` vs `Qwen4 35B-A3B` vs `Ollama 14B`), `kv=fp8` math, and failover rules. *(updated 2026-12-29, 4 sources)*
- [Zero-Trust Harness, Hooks & PG19 Security](concepts/zero-trust-harness.md) — How `nero-harness`, `OPA v1`, `Valkey 9`, `MCP SHA-256 pinning`, and `PostgreSQL 19.0 FORCE RLS` separate uncensored LLM reasoning from execution safety. *(updated 2026-12-29, 5 sources)*
- [Observability, Time-Series & Vector Portal](concepts/observability-and-vectors.md) — Why VictoriaMetrics, Grafana 13 OSS, Arize Phoenix (Protobuf OTLP), and Qdrant Rust won over Prometheus, TimescaleDB, and Langfuse v3. *(updated 2026-12-29, 3 sources)*
- [Hermes × DeepSeek `dsh` × Best-of-Agent-Harnesses Synthesis (v0.9.0)](concepts/hermes-deepseek-harness-synthesis.md) — Why NERO rewrote 7 proven patterns from `NousResearch/hermes-agent`, `deepseek-ai/deepseek-harness`, and `ryanalberts/best-of-agent-harnesses` cleanly in pure Rust instead of adopting Node/Python runtime bloat. *(updated 2026-12-29, 4 sources)*
- [Four-Stack & Anti-Slop Engineering System](concepts/four-stack-engineering.md) — How GStack, PStack, MStack, AStack, `DESIGN.md`, `Impeccable`, `Taste Skill`, `Emil Kowalski`, `Unslop`, `Humanizer`, and `stop-slop` work together inside NERO AI. *(updated 2026-12-29, 15 sources)*

## Meta

- [NERO Operational Identity (`SOUL.md`)](../SOUL.md) — Tier 1 KV-cacheable persona loaded by `PromptCompiler` (omitted in Blackbox mode).
- [Agent Discovery Index (`llms.txt`)](../llms.txt) — Machine-readable index served at `GET /llms.txt`.
- [Wiki Schema & Operations](SCHEMA.md) — Ingest, Query, and Lint conventions.
- [Chronological Wiki Log](log.md) — Append-only timeline of ingests and lint passes.
