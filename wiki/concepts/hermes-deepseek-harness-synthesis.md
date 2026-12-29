---
updated: 2026-12-29
sources:
  - crates/nero-harness/src/prompt_compiler.rs
  - crates/nero-harness/src/agent_loop.rs
  - crates/nero-harness/src/session_log.rs
  - crates/nero-harness/src/scheduler.rs
  - crates/nero-harness/src/skills_loader.rs
  - crates/nero-harness/src/tools.rs
  - SOUL.md
  - llms.txt
status: verified-in-rust-and-ci
---

# Hermes × DeepSeek `dsh` × Best-of-Agent-Harnesses Synthesis (v0.9.0)

Rather than embedding a Node.js/TypeScript runtime (`deepseek-ai/deepseek-harness`, `dsh`) or a multi-runtime Python/Node daemon (`NousResearch/hermes-agent`) on top of NERO's pure-Rust OS, we studied both primary repositories plus `ryanalberts/best-of-agent-harnesses` (198 curated harnesses, `Harness-Bench`, `build-your-own-agent-harness`, `runaway-guard`, `progressive-disclosure`) and rewrote the seven highest-leverage techniques cleanly inside `crates/nero-harness`.

## What We Adopted & Rewrote in Pure Rust

| Pattern | Primary Reference | Pure-Rust NERO Implementation | Why It Improves NERO |
|---|---|---|---|
| **1. `SOUL.md` + 3-Tier Prompt Compiler** | `NousResearch/hermes-agent` (`SOUL.md`, `prompt_builder.py`) | [SOUL.md](../../SOUL.md) + [prompt_compiler.rs](../../crates/nero-harness/src/prompt_compiler.rs) (`Stable -> Context -> Volatile`) | Keeps Tier 1 byte-identical (`stable_prefix_sha256`) so Basalt KV prefix cache stays hot on 16 GB RTX 5070 Ti; completely strips memory/identity in `Blackbox` mode. |
| **2. Interleaved `reasoning_content` + `reasoning_effort`** | `deepseek-ai/deepseek-harness` (`dsh` thinking-in-tool-use) + Hermes (`reasoning_effort.py`) | [agent_loop.rs](../../crates/nero-harness/src/agent_loop.rs) + [nero-model-router/src/lib.rs](../../crates/nero-model-router/src/lib.rs) | Echoes raw `reasoning_content` + `tool_calls` across multi-turn tool rounds even when `content == ""`, preventing HTTP 400 and preserving multi-step reasoning on DeepSeek / Qwen / Muse models. |
| **3. Append-Only Session Log + Fork + Compaction + ShareGPT Export** | DeepSeek `dsh` (`SessionStore` + `fork`) + Hermes (`context_compressor.py` + `trajectory.py`) | [session_log.rs](../../crates/nero-harness/src/session_log.rs) (`/api/v1/harness/sessions/{id}/{fork,compact,sharegpt}`) | Non-destructive session branching, Hermes head/middle/tail compaction stripping stale reasoning tokens, and ShareGPT JSON export for future LoRA/SFT runs. Strictly bypassed in Ghost & Blackbox. |
| **4. Autonomous Procedural Skill Creation (`skill_create`)** | Hermes `SKILL.md` (`agentskills.io`) + `learning_mutations.py` | [skills_loader.rs](../../crates/nero-harness/src/skills_loader.rs) + [tools.rs](../../crates/nero-harness/src/tools.rs) | Agent writes validated `SKILL.md` files into `skills/learned/<slug>/` and hot-reloads `SkillCatalog`. Hard-blocked in Ghost & Blackbox by `BuiltinMemoryIsolationGuard`. |
| **5. Parallel Read-Only Tool Fan-Out + Runaway Guard** | DeepSeek `dsh` tools pipeline + `best-of-agent-harnesses` (`skills/runaway-guard`, `build-your-own-agent-harness`) | [agent_loop.rs](../../crates/nero-harness/src/agent_loop.rs) (`tokio::task::JoinSet` + duplicate-call breaker) | Runs independent read-only tools concurrently while serializing write tools; breaks duplicate `(tool, args)` loops with structured `is_error: true` recovery messages. |
| **6. Native Cron Scheduler** | Hermes `cron/` + DeepSeek `packages/schedule` | [scheduler.rs](../../crates/nero-harness/src/scheduler.rs) (`/api/v1/harness/schedules`) | Opt-in recurring briefings & PG 19.0 health checks governed by Kill Switch and Autonomy Ceiling. |
| **7. Top-Right Durable Autonomy + Machine-Readable `llms.txt`** | `best-of-agent-harnesses` (`landscape.md`, `llms.txt`) | [pg_store.rs](../../crates/nero-control-plane/src/pg_store.rs) + [llms.txt](../../llms.txt) (`GET /llms.txt`) | Places NERO in the rare **Headless + Durable** quadrant (PG 19.0 `FORCE RLS` hydration across restarts) and lets external agents discover NERO's MCP/REST surface directly. |

## What We Intentionally Rejected

- **Node.js / Electron / Cordis runtime (`dsh`):** Adds heavy memory overhead and explicitly carries preview breaking-change notices (`SAFETY.md`); pure Rust gives zero-GC memory safety and ~15 MB idle RSS.
- **Unrestricted local execution (`hermes-agent` default host shell):** NERO keeps hard external governance (`OPA v1`, `Valkey 9`, `PG 19.0 FORCE RLS`, `MCP SHA-256 pinning`, `Anti-SSRF`, `Ghost` & `Blackbox` zero-write/zero-audit isolation).

Related: [Zero-Trust Harness](zero-trust-harness.md) · [Private Tool Dispatch Audit](../audits/private-tool-dispatch.md) · [Honest 4-Axis Evaluation](../audits/honest-4-axis-evaluation.md)
