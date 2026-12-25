# 04 — 10-Dimension Permanent Memory Engine & Context Compiler

## 1. Ten Memory Dimensions That Outlive Any LLM

NERO's memory is not a chat log archive. It captures **what happened, why a decision was made, what outcome occurred, and what reusable lesson or procedure emerged** — surviving every model upgrade ([ADR-0007](../adr/0007-unified-bitemporal-memory-engine.md)).

| # | Dimension | Purpose | Physical Storage in v3 |
|---|---|---|---|
| 1 | **Working Memory** | Active task scratchpad & immediate step state | Temporal / LangGraph workflow state (compiled dynamically) |
| 2 | **Episodic Memory** | Specific interactions, runs, errors, compiler failures, outcomes | `memory.items (kind = 'episode')` |
| 3 | **Semantic Memory** | Technical facts, docs, architecture concepts, Rust knowledge base | `memory.items (kind = 'fact')` + `knowledge.documents/chunks` |
| 4 | **Procedural Memory** | Verified runbooks, workflows, debugging & coding recipes | `memory.items (kind = 'procedure')` → promoted to signed Git **Skills** |
| 5 | **Personal Memory** | User preferences, style, constraints, language profile (IT/EN/AR) | `memory.items (kind = 'preference')` + `identity.preferences` |
| 6 | **Prospective Memory** | Future commitments, deadlines, reminders, scheduled follow-ups | `memory.items (kind = 'prospective')` + **Temporal Schedules** |
| 7 | **Reflective Memory** | Post-mortems, **decision rationale**, `outcome_score`, recurring pitfalls | `memory.items (kind = 'lesson')` |
| 8 | **Autobiographical Memory** | NERO's evolving identity, major milestones, shared history with user | `memory.items (kind = 'autobiographical', decay_rate = 0)` |
| 9 | **Project Memory** | Per-project design decisions, invariants, conventions & history | `memory.items (kind = 'project', scope = 'project:<slug>')` |
| 10 | **Shared Agent Memory** | Cross-agent shared findings, Blackboard persistence & private agent scopes | `memory.items (kind = 'shared_agent', scope = 'shared:agents')` |

---

## 2. Core Mechanisms (`packages/nero_memory` & `002_memory_and_knowledge.sql`)

1. **Bi-Temporal History (Zep / Graphiti Pattern):** `valid_from` / `valid_to` (real-world validity) decoupled from `recorded_at` (system ingestion time). Updates supersede old records without erasing historical truth.
2. **Contradiction Detection & Memory Evolution (A-MEM Pattern):** Incoming items are checked against active records sharing `subject` + `kind`:
   - high semantic/lexical overlap → deduplicated (reinforces `confidence` & `access_count`);
   - conflicting claims → creates a `contradicts` edge in `memory.links`; trusted user/verified facts supersede old ones cleanly, while lower-trust conflicts enter review quarantine.
3. **Quarantine & Anti-Poisoning:** External web/tool content starts `trust = 'untrusted'`, `status = 'quarantined'`. A PostgreSQL `CHECK` constraint enforces at the DB layer that `untrusted` records can **never** become active `preference`, `procedure`, or `autobiographical` memories.
4. **Hard Scope Isolation (`FORCE ROW LEVEL SECURITY`):** Combined with the non-superuser `nero_runtime (NOBYPASSRLS)` role, agents can only query memories matching their granted scopes (`global`, `shared:agents`, `agent:<name>`, `project:<slug>`).
5. **Selective Forgetting & Compression:** Exponential decay modulated by `importance_score` and `access_count`; stale low-importance episodes are compressed during Dreaming into compact semantic summaries linked via `compressed_from`.
6. **Partitioned Multi-Model Embeddings & Hybrid RRF:** `memory.embeddings` is partitioned `BY LIST (model_id)` (`halfvec(1024)`), enabling zero-downtime embedding upgrades without corrupting HNSW graphs. `memory.hybrid_search()` enables `hnsw.iterative_scan = relaxed_order` and fuses vector similarity + FTS + `pg_trgm` trigram similarity via Reciprocal Rank Fusion ($k=60$), followed by CPU reranking (`BGE Reranker v2 M3`).
7. **HippoRAG 2 Multi-Hop Associative Recall (`multi_hop_ppr_search`):** Combines seed Hybrid RRF hits with **Personalized PageRank (PPR)** diffusion across `memory.links` (`supports`, `derived_from`, `related_to`, skipping `contradicts` edges and strictly enforcing RLS scopes) so 2-hop and 3-hop indirect facts surface without hallucination (benchmarked against **LoCoMo** / **LongMemEval-V2** criteria).
8. **Specialized Rust Knowledge Base:** Pre-structured semantic/procedural categories covering ownership, borrowing, lifetimes, async/Tokio, error handling, trait design, SQLx/Postgres, distributed systems, networking, performance, safe concurrency, and API design — automatically indexed by `rustc` error code (`E0382`, `E0502`, `E0597`, etc.).

---

## 3. Deterministic Context Compiler (`packages/nero_context`)

`ContextCompiler` assembles every prompt deterministically within a strict token budget matched to the active model's **empirically verified effective context window**:

```mermaid
flowchart LR
    S1["Stable Prefix (Cacheable)<br/>Identity + Persona + Hard Rules"] --> CC["NERO Context Compiler<br/>Budget Allocator + Deduplicator + Citation Tagger"]
    S2["Active Goals & Persistent Grants"] --> CC
    S3["Relevant World Model Subgraph"] --> CC
    S4["10D Memory Slice (Hybrid RRF + Trust)"] --> CC
    S5["Matched Active Skills Only"] --> CC
    S6["Compacted Working State"] --> CC
    CC --> OUT["CompiledContext<br/>(Prefix-Cache Friendly Prompt + Token Breakdown + Provenance Map)"]
```

Keeping the identity/policy prefix byte-stable maximizes **prefix cache hit rates** on Basalt, ExLlamaV3, SGLang, and `llama.cpp`, slashing Time-to-First-Token (TTFT) across multi-turn agent loops.
