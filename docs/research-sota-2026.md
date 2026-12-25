# Scientific & Technological State-of-the-Art Research (December 2026)

This research dossier compiles **verified papers, open-source repositories, standards, and empirical benchmarks** available as of December 25, 2026, explicitly distinguishing **Mature (Production-Ready)**, **Experimental (Adoptable with Validation)**, and **Theoretical** work. Zero fabricated papers or numbers.

---

## 1. Cognitive Architectures & Autonomous Agents

| Work / Framework | Verified Source | Maturity | Concrete Adoption in NERO AI v3 |
|---|---|---|---|
| **CoALA** (*Cognitive Architectures for Language Agents*, Sumers et al.) | arXiv:2309.02427 | **Mature (Blueprint)** | Formal separation of working vs long-term memory (episodic/semantic/procedural), internal vs external action spaces, and structured decision loops. |
| **Letta (formerly MemGPT) + Sleep-Time Compute** | Packer et al. / `letta-ai/letta` (2025–2026) | **Mature** | Explicit memory paging between active context and archival storage; **Sleep-Time Compute** offloads memory consolidation, conflict resolution, and pre-computation out-of-band into NERO Dreaming to eliminate context rot and keep interactive TTFT low ([ADR-0022](adr/0022-proxmox-sandbox-isolation-and-sleep-time-compute.md)). |
| **Generative Agents** (Park et al.) | UIST 2023 | **Mature (Pattern)** | Periodic reflection, importance scoring, recency/relevance/importance retrieval weighting. |
| **Voyager** (Wang et al.) | NeurIPS 2023 | **Mature (Pattern)** | Growing library of verified executable skills (direct foundation for **NERO Skill Factory**). |
| **Reflexion** (Shinn et al.) | NeurIPS 2023 | **Mature (Pattern)** | Verbal reinforcement through episodic/reflective memory without updating model weights. |
| **OpenHands Software Agent SDK** | `OpenHands/software-agent-sdk` | **Mature** | Decoupled `openhands.sdk`, `openhands.tools`, `openhands.workspace` (Docker/remote sandbox), and `openhands.agent_server` with first-class MCP support. |

---

## 2. Recursive Self-Improvement & Automated Optimization

| Work / Framework | Verified Source | Maturity | Concrete Adoption in NERO AI v3 |
|---|---|---|---|
| **Darwin Gödel Machine (DGM)** (Sakana AI & UBC) | arXiv:2505.22954 (2025) | **Experimental (Proven on SWE-bench)** | Replaces Schmidhuber's unprovable mathematical Gödel Machine with an **empirical Darwinian archive** of self-modifying coding agents evaluated in sandboxes (lifted SWE-bench 20.0% → 50.0%, Polyglot 14.2% → 30.7%). NERO implements a persistent **DGM Evolutionary Archive** with branching and rollback. |
| **GEPA** (*Reflective Prompt Evolution Can Outperform RL*) | ICLR 2026 Oral | **Experimental (Adoptable)** | Pareto-reflective evolutionary optimization over text artifacts (prompts, configs, code) outperforming RL with drastically fewer rollouts — feasible on local consumer GPU budgets. |
| **DSPy (MIPROv2 / BootstrapFewShot)** | Stanford (`stanfordnlp/dspy`) | **Mature** | Declarative program optimization against objective metrics. |
| **TextGrad** | Stanford (`zou-group/textgrad`) | **Experimental (Adoptable)** | Backpropagating natural-language critiques ("textual gradients") through multi-step agent graphs. |
| **ADAS** (*Automated Design of Agentic Systems*, Hu et al.) | ICLR 2025 | **Experimental** | Meta-agent searching over archived agentic code topologies. |
| **AlphaEvolve** (Google DeepMind) | DeepMind (2025) | **Experimental / Research** | Evolutionary coding agent guided by deterministic automated evaluators for algorithmic and systems optimization. |
| **Absolute Zero Reasoner (AZR)** | `LeapLabTHU/Absolute-Zero-Reasoner` (2025) | **Experimental (Adoptable)** | Self-play RLVR with zero external human data, using a deterministic code executor/compiler as verifiable reward oracle. Implemented in `packages/nero_evolution/rsi.py` (`SelfPlayChallengeGenerator`) targeting `rustc` / `cargo test` diagnostics for `nero-rust-engineer`. |
| **SEAL** (*Self-Adapting LLMs*, MIT CSAIL) | NeurIPS 2025 (`Continual-Intelligence/SEAL`) | **Experimental / Phase 6+** | Models generate their own synthetic "self-edits" (fine-tuning payloads + update hyperparameters) scored via RL. Mapped in NERO as an experimental nocturnal Phase 6+ path strictly for small local models (`NERO Reflex` 4B via Unsloth QLoRA on 16 GB). |
| **Formal Gödel Machine** (Schmidhuber) | Theoretical (2003) | **Purely Theoretical** | Mathematical proof of arbitrary software self-improvement is undecidable in practice; NERO uses empirical verification instead. |

> **Honest Engineering Boundary:** Recursive self-improvement is **provably effective today** on code, skills, prompts, workflows, routing configs, and memory **when gated by tamper-proof deterministic evaluators**. Reflection or memory consolidation alone does **not** improve base LLM weights.

---

## 3. Agentic Memory & Temporal Knowledge Graphs

| Work / Framework | Verified Source | Maturity | Concrete Adoption in NERO AI v3 |
|---|---|---|---|
| **Zep / Graphiti** (*A Temporal Knowledge Graph Architecture for Agent Memory*) | arXiv:2501.13956 (2025) | **Mature** | **Bi-temporal modeling** (`valid_from`/`valid_to` vs `recorded_at`), episodic → semantic entity/relation hierarchy, hybrid retrieval (+18.5% accuracy on *LongMemEval*). |
| **A-MEM** (*Agentic Memory for LLM Agents*, Xu et al.) | NeurIPS 2025 | **Experimental (Adoptable)** | Zettelkasten-inspired dynamic note linking and **memory evolution** (automatically updating/linking historical notes when new evidence arrives or contradicts them). |
| **HippoRAG 2** (Personalized PageRank over KG) | OSU-NLP (2025–2026) | **Experimental (Adoptable)** | Combines dense/lexical seed retrieval with **Personalized PageRank (PPR)** diffusion over memory/entity graphs for multi-hop associative recall (benchmarked on **LoCoMo** and **LongMemEval-V2**). Implemented in `packages/nero_memory/engine.py` (`multi_hop_ppr_search()`) while strictly obeying RLS scopes and skipping `contradicts` edges. |
| **PostgreSQL 18 + `pgvector` (`halfvec` + iterative HNSW) + `pgvectorscale`** | `pgvector/pgvector`, Timescale | **Mature** | Single ACID cluster with `FORCE RLS`, `halfvec(1024)` (-50% HNSW RAM), iterative filtered scans, FTS + `pg_trgm` hybrid RRF; `pgvectorscale` (StreamingDiskANN) deferred until >5–10M vectors. |
| **Apache AGE 1.8.0** | `apache/age` | **Mature (Optional Tier 2)** | Confirmed PostgreSQL 18 + RLS support; deferred in NERO until recursive SQL CTEs over `world.edges`/`knowledge.relations` hit measured latency (>50 ms p95 at ≥4 hops). |

---

## 4. Multi-Agent Protocols & Durable Execution

| Technology | Verified Source | Maturity | Role in NERO AI v3 |
|---|---|---|---|
| **Temporal + `temporalio-langgraph`** | GA **October 30, 2026** (`temporalio/samples-python`) | **Mature** | Durable execution of LangGraph (`StateGraph` & Functional API), retries, zero-compute HITL signals, schedules, CPU/GPU task-queue routing. |
| **MCP (2026-07-28 Spec — Stateless Streamable HTTP + OAuth 2.1)** | Linux Foundation AAIF (`modelcontextprotocol.io`) | **Mature** | **North-South** agent-to-tool/data transport: strictly stateless `POST` Streamable HTTP (legacy `Mcp-Session-Id` & GET stream removed; long-lived updates via `subscriptions/listen`), RFC 9728/8707 OAuth 2.1, Elicitation Form Mode vs mandatory URL Mode for auth/secrets, Sampling deprecated (SEP-2577), Tasks as official extension. |
| **A2A (Agent2Agent Protocol)** | Linux Foundation AAIF (`a2a-protocol.org`, Google + IBM ACP) | **Mature / Fast-Adopting** | **East-West** agent-to-agent discovery (**Agent Cards**), opaque task delegation, lifecycle tracking, and streaming. |
| **Valkey 9 + Valkey GLIDE (Rust Core)** | Linux Foundation (`valkey-io/valkey`, **BSD-3-Clause**) | **Mature** | Replaces Redis 100% ([ADR-0019](adr/0019-valkey-9-and-glide-over-redis.md)): atomic slot migration, forkless snapshots/replication (no CoW spikes), Path Hash, `HEXPIRE` per-field hash TTLs, Streams, and native Rust core (`glide-core`) serving both Rust and Python clients. |
| **CaMeL (*Defeating Prompt Injections by Design*)** | Google DeepMind & ETH Zurich (2025) | **Experimental → Adopted Pattern** | Dual-LLM (`P-LLM` trusted control flow vs `Q-LLM` quarantined untrusted extraction) + **Capability / Provenance Lattice** (`packages/nero_policy/camel.py`) preventing indirect prompt injections from steering tools or leaking private data — even with 100% uncensored LLMs ([ADR-0020](adr/0020-camel-capabilities-and-mcp-schema-pinning.md)). |
| **OWASP Agentic Top 10 (`ASI02` / `ASI04`) & MCP Schema Pinning** | OWASP (2026) | **Mature (Security Standard)** | Cryptographic SHA-256 pinning of `(server_id, tool_name, description, inputSchema)` inside Rust `nero-tool-gateway`, OPA `tools.rego`, and PostgreSQL `security.mcp_tool_pins` to block MCP Tool Poisoning and Rug-Pull attacks ([ADR-0020](adr/0020-camel-capabilities-and-mcp-schema-pinning.md)). |
| **MAST (*Why Do Multi-Agent LLM Systems Fail?*)** | UC Berkeley (Cemri, Zaharia, Stoica, Gonzalez, 2025/2026) | **Mature (Empirical Taxonomy)** | Documented 41%–86.7% failure rates across open MAS (Step Repetition 15.7%, Reasoning-Action Mismatch 13.2%, Termination Unawareness 12.4%, Self-Grading 9.1%). Directly drives NERO's `MastRuntimeGuard`, Single-Agent-First spawning rule, and externalized verification ([ADR-0021](adr/0021-temporal-claim-check-and-mast-guards.md)). |
| **Temporal Claim-Check Pattern & Dual Heartbeats** | Temporal + LangGraph Docs (2026) | **Mature** | Offloads payloads >64 KiB into SHA-256 content-addressed storage (`packages/nero_core/artifacts.py`) to respect Temporal's 2 MB payload / 4 MB gRPC limits while synchronizing `activity.beat()` with Rust GPU lease TTL renewal ([ADR-0021](adr/0021-temporal-claim-check-and-mast-guards.md)). |

---

## 5. Local Weight Adaptation (LoRA / QLoRA / GRPO) on RTX 5070 Ti (16 GB)

Verified against **Unsloth (2026)** memory profiles for a single 16 GB consumer Blackwell GPU:

| Technique | Feasible on RTX 5070 Ti 16 GB? | Real Empirical Limit | NERO Role |
|---|---|---|---|
| **Prompt / Artifact Evolution (GEPA, DSPy, TextGrad)** | Yes (inference-only) | Full support across 30B–35B active models | **Primary optimization loop** for Core, Engineer, Rust Engineer |
| **Experience Replay & Synthetic Data Generation** | Yes | Batch nocturnal inference | Generates curated datasets for evals, skills, and small LoRAs |
| **4-bit QLoRA SFT / DPO (Unsloth)** | Yes up to **14B–15B** | 2K–4K ctx, batch size 1–2 + grad accumulation | Specializing **NERO Reflex (2B–4B)** or dedicated 7B–14B SQL/CLI/Rust helper LoRAs |
| **Unsloth Efficient GRPO (RL)** | Partial: up to **7B–8B** | ~2K ctx at 7B–8B (or 4K+ at 1.5B–3B) with `UNSLOTH_VLLM_STANDBY=1` | Experimental RL on Reflex or small specialist models |
| **QLoRA / GRPO on 30B–35B (`Qwen4-35B`, `Muse 30B`)** | **No** (exceeds 16 GB) | Requires **48–80 GB+ VRAM** (multi-GPU or explicitly authorized burst GPU) | Never attempted locally on 16 GB |
| **Full Fine-Tuning / Continual Pretraining** | **No** | Multi-GPU cluster | Out of local scope |

---

## 6. Computer Use, Virtual Desktops & Voice (2026)

- **Computer Use:** **Agent-S (Simular AI)** and **Cua (`trycua/cua`)** provide open-source cross-platform GUI control benchmarked on **OSWorld-Verified**; **CUA-Sandbox** introduces immutable base runtime + ephemeral state capsules for fast transactional resets; Docker microVM sandboxes provide strong network/filesystem boundaries.
- **Voice:** **LiveKit Agents (Python `v1.8+`)** + **Silero VAD (CPU)** + **Faster-Whisper (CTranslate2 `int8`)** + **Qwen3-TTS (0.6B/1.7B, Apache 2.0, ~97 ms streaming first-packet, 3s voice cloning, native IT/EN + 8 languages)** + **Piper** ultra-lightweight CPU fallback.
- **CPU Reflex Models (2B–4B, Apache 2.0):** **Qwen3.5-4B**, **Gemma 4 E4B**, **Qwen3.5-2B**, and **Arch-Router 1.5B** reliably solve semantic routing and strict JSON formatting at 15–30+ tok/s on modern multi-core CPUs (<4 GB RAM), whereas sub-1B models degrade significantly on multi-turn tool judgment.
