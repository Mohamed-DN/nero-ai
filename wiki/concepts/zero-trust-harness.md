---
updated: 2026-12-29
sources:
  - crates/nero-harness/src/lib.rs
  - crates/nero-harness/src/tools.rs
  - crates/nero-harness/src/agent_loop.rs
  - crates/nero-harness/src/hooks.rs
  - crates/nero-harness/src/skills_loader.rs
  - crates/nero-harness/src/goal_loop.rs
  - crates/nero-tool-gateway/src/lib.rs
  - policies/tools.rego
  - infrastructure/local-domains/Caddyfile
status: verified-in-ci-and-podman
---

# Zero-Trust Native Rust Harness, Real Tools, Memory Isolation & PG19 Security (v0.8.0)

NERO does **not** depend on an external Python agent framework. It runs its own **NERO Native Rust Autonomous Harness** (`crates/nero-harness`) unifying a ReAct OpenAI tool-calling loop, 9 deterministic Lifecycle Hooks, real web/MCP/skills/SQL executors, and strict `MemoryMode` isolation.

## 1. Real Built-In Tools (`crates/nero-harness/src/tools.rs`)

Every tool call passes through `PreToolUse Hooks → Zero-Trust ToolGateway (OPA v1 + Grants + MCP SHA-256 Pinning) → Real Rust Executor → PostToolUse Secret Redactor`:

- **Web Access:** `web_search` queries self-hosted **SearXNG** (`http://nero-searxng:8080/search?format=json`, fallback Wikipedia HTTPS API) and `web_fetch` uses `reqwest` with pure-Rust `rustls-tls` + hard **Anti-SSRF guard** (blocks `169.254.169.254`, `127.0.0.1`, RFC1918, `file://`) + HTML-to-text extraction.
- **MCP JSON-RPC 2.0:** `mcp_list_tools` and `mcp_call` speak real Streamable HTTP JSON-RPC 2.0 (`tools/list`, `tools/call`) with SHA-256 descriptor hashing; `nero-apid` also hosts a built-in MCP server at `POST /mcp`.
- **Disk-Backed Skills (`skills_loader.rs`):** `skills_list` and `skills_load` scan `skills/**/skill.yaml` & `SKILL.md` directly from disk (`postgres-health-check`, `rust-debugger`, `web-research-verified`, `zero-trust-security-audit`).
- **Memory & DBA:** `memory_search` (HippoRAG 2 PPR), `memory_write`, `sql_inspect` (Sentinel Lexical/AST guard), `workspace_list`, `workspace_read` (jailed, blocks `.env`/keys).

## 2. Three Strictly Enforced `MemoryMode` Tiers

| Mode | Reads 10D Memory? | Persists Memory / Traces / Cache? | Hook Enforcement (`priority: 1`) |
|---|---|---|---|
| `standard` | Yes | Yes (Episodes, VM, Phoenix OTLP) | Normal OPA + SQL Guard |
| `secret_readonly` (**Ghost**) | **Yes** | **ZERO** (`no-store`, 0 PG19/Qdrant/Phoenix/cache/localStorage) | Hard-blocks `memory_write`, `dreaming.*`, `qdrant.upsert` |
| `detached` (**Blackbox**) | **NO** | **ZERO** (`no-store`, 0 profile/history/traces/cache) | Hard-blocks ALL `memory.*`, `qdrant.*`, `world.*`, `dreaming.*` |

## 3. Local-Only `*.nero.localhost` Routing

`nero-proxy` (`caddy:2-alpine`, `auto_https off`) binds exclusively to `127.0.0.1:8080` (zero public exposure) and routes `nero.localhost`, `app.nero.localhost`, `api.nero.localhost`, `grafana.nero.localhost`, `metrics.nero.localhost`, `traces.nero.localhost`, `vector.nero.localhost`, `search.nero.localhost`, `llm.nero.localhost`, and `voice.nero.localhost` to the local Podman stack.

## Known Remaining Gaps

- **In-memory control plane state:** Missions, `/goal` checkpoints, and runtime memory in `nero-apid` still live in RAM; full SQLx write-through to PG19 tables is next.
- **Browser automation (Playwright):** Not embedded inside the 135 MB Rust OCI image; `web_search` + `web_fetch` handle search & static/SSR pages directly, while full JS-rendered browser automation remains an optional external MCP sidecar.
- **WASI sandbox runner:** `wasmtime` WASI Preview 2 execution remains spec-only (ADR-0025).

Related: [Honest 4-Axis Audit](../audits/honest-4-axis-evaluation.md) · [Blackwell STQ Inference](blackwell-stq-inference.md)
