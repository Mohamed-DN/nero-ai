# ADR-0009: Three-Tier Progressive Stack with Quantitative Promotion Triggers

- **Status:** Superseded in v0.7.0–v1.0.0 by the live Rootless Podman 6+ Pure-Rust + PG 19.0 + Valkey 9 + VictoriaMetrics/Grafana 13/Phoenix/Qdrant stack (`ADR-0026`, `ADR-0027`, `ADR-0028`).
- **Date:** 2026-12-25 (Superseded notice added 2026-12-29)

## Context
Running ~35 distributed services from day one — including Langfuse v3/v4 (which introduces ClickHouse +8 GB RAM + TTL ops, Valkey, S3, and PostgreSQL), Apache AGE, NATS JetStream, SeaweedFS, and n8n — causes solo-operator burnout before the core OS delivers value.

## Decision
Organize infrastructure into three tiers and admit Tier-2 components **only upon crossing measured promotion triggers**:
- **Apache AGE 1.8.0:** >100k edges or ≥4-hop recursive CTE queries >50 ms p95;
- **Langfuse v3/v4 (+ ClickHouse):** >100 agent runs/day where OTel + Grafana Tempo are insufficient;
- **`pgvectorscale`:** >5M embeddings;
- **SeaweedFS / Garage:** >200 GB artifacts or Langfuse S3 prerequisite;
- **NATS JetStream:** ≥3 independent high-rate consumers or IoT/Home Assistant event bus;
- **Valkey 9 + Valkey GLIDE (BSD-3-Clause; Redis rejected per [ADR-0019](0019-valkey-9-and-glide-over-redis.md)):** Included cleanly in Phase 2+ Compose for sub-millisecond `HEXPIRE` grant/idempotency caching, Streams/SSE fan-out, and Langfuse v3/v4 compatibility (~32 MB idle RAM).

## Consequences
- **Pros:** Fast time-to-value, sustainable solo maintenance, controlled Proxmox RAM budget.
- **Cons:** Core interfaces (Artefact Store, Event Bus) must remain abstracted behind clean protocols for painless upgrades.
