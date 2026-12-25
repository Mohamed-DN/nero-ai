# ADR-0019: Standardize on Valkey 9 & Valkey GLIDE (Rust Core) Over Redis

- **Status:** Accepted
- **Date:** 2026-12-25

## Context
NERO AI v3 requires an ultra-low-latency in-memory store for hot-path state:
- Persistent Granular Grant & idempotency caches with **per-field TTL eviction** (instant revocation without coarse key scans);
- Event-driven inter-component pub/sub & **Valkey Streams** (`XADD`/`XREADGROUP`) for Dreaming triggers, Mission Control SSE fan-out, and GPU lease notifications;
- Inference prefix/routing metadata caches;
- Drop-in queue/cache backend when promoting **Langfuse v3/v4** in Tier 2.

Redis changed its licensing away from BSD-3-Clause to source-available / AGPLv3-dual models, creating friction for a strictly open-source, self-hosted Apache/BSD-friendly platform. Meanwhile, **Valkey 9** (Linux Foundation, **BSD-3-Clause**) has matured into the industry-standard open-source successor, and **Valkey GLIDE** ships a **native Rust core (`glide-core`)** with first-class Tokio Rust and Python `asyncio`/`anyio` bindings.

## Decision
1. **Standardize 100% on Valkey 9 (`valkey/valkey:9-alpine`)** across Docker Compose overlays, Proxmox deployments, CI, and Tier-2 integrations (including Langfuse). **Redis is explicitly excluded** as a runtime dependency in NERO AI v3.
2. **Adopt Valkey GLIDE (`valkey-glide`) as the canonical client library** across both halves of our hybrid Rust + Python stack:
   - Rust daemons (`nero-tool-gateway`, `nero-gpu-manager`) talk to Valkey through the native Rust core with zero FFI overhead;
   - Python services (`nero-api`, Temporal workers, Dreaming) use `valkey-glide` Python bindings backed by the same Rust core, gaining automatic connection multiplexing, pipelining, failover, and OpenTelemetry tracing.
3. **Leverage Valkey 9 native capabilities:**
   - **`HEXPIRE`** per-field hash TTLs for fine-grained grant/idempotency caching and sub-millisecond invalidation;
   - **Path Hash** data structures for compact LLM routing & inference cache metadata;
   - **Forkless snapshots / replication** and **LZ4/Zstd replication compression** to avoid copy-on-write RAM spikes on memory-constrained Proxmox hosts;
   - **Valkey Streams** for durable lightweight event streaming before NATS JetStream is promoted;
   - **PostgreSQL 18 remains the Single Source of Truth** for persistent memory, world model, and audit logs — Valkey is strictly an ephemeral/reconstructible hot layer (`appendonly yes` optional for stream durability).

## Rejected Alternatives
- **Redis (AGPLv3 / RSALv2 / SSPLv1):** Rejected due to license encumbrance and user preference for genuinely open-source BSD-3-Clause infrastructure.
- **Standalone in-process `DashMap` only:** Sufficient for single-node Phase 1, but cannot share real-time grant revocations, kill-switch signals, or SSE fan-out across multiple worker processes or Proxmox VMs without a shared Valkey 9 instance.

## Consequences
- **Pros:** 100% BSD-3-Clause open-source compliance, single Rust-powered client stack (`valkey-glide`) across Rust + Python, zero CoW memory spikes on Proxmox, native per-field TTL (`HEXPIRE`), and live verification via a dedicated `valkey9` GitHub Actions CI job.
- **Cons:** Adds one lightweight container (~20–64 MB idle RAM) in Phase 2+; mitigated by strict memory limits (`--maxmemory`) and keeping PostgreSQL 18 as authoritative state so Valkey restarts are always safe.
