# NERO AI — Universal AI & Operator Handover (`v1.0.0`)

**Last Updated:** 2026-12-29  
**Repository:** `https://github.com/Mohamed-DN/nero-ai` (`main`, tag `v1.0.0`)  
**Release Bundle:** `https://github.com/Mohamed-DN/nero-ai/releases/tag/v1.0.0`  
**CI Status:** 6/6 GREEN (Full Rust + PG 19.0 Durability + `wasmi 2.0` Sandbox + MCP 2026 + 5-Task Multi-File Arena + Release)

This document is the single entry point for **any AI agent** (Claude Code, Codex, Gemini, Cursor, OpenHands, Antigravity) or human engineer picking up NERO AI. Read this file first, then inspect [AGENTS.md](AGENTS.md), [CONTEXT.md](CONTEXT.md), [DESIGN.md](DESIGN.md), and [wiki/index.md](wiki/index.md).

---

## Console update after v1.0.0 (integrated on `main` & promoted to `nero-apid`)

Open **All chats** in the sidebar for a title filter and pages of twenty sessions. Branch opens a copy. Compact a copy first forks the selected session, then shortens the new branch to its last four events and a list of excerpts. Each excerpt retains up to 80 characters from an earlier event. If the second request fails, check the list before trying again. The underlying compact API still operates in place on the supplied ID. Mutating persistence routes (`create_mission`, `create_session`, `fork_session`, `compact_session`, `chat`, `chat/stream`, `start_goal`, `create_schedule`, `ingest_memory`) use **persist-first (write-through to PostgreSQL 19.0 before RAM publication)** under per-session / memory async locks with optional `Idempotency-Key` deduplication (failed `503` writes are never cached or published into RAM; note that already-executed external LLM/tool calls are not rolled back). Private Vault **Burn RAM** increments a per-vault epoch and aborts any in-flight `/api/v1/chat` request so delayed replies cannot repopulate burned buffers.

### Trust Model & Boundaries (Single-Operator Local Design)

- **Loopback ergonomics & non-loopback fail-closed:** Daily chat, sessions, Vault, memory reads, and safe tools remain frictionless on `127.0.0.1:8000` (single-operator workstation design, no multi-auth login wall). Both `nero-apid` and `nero-tool-gatewayd` **fail closed at startup** if configured to bind a non-loopback address (`0.0.0.0`, LAN IP) unless `NERO_ALLOW_NON_LOOPBACK=1` is set; in `NERO_ENV=production`, non-loopback binding ALSO requires either `NERO_REQUIRE_OPERATOR_AUTH=1` (enforces the operator token on every `/api/v1/*`, `/v1/*`, and `/mcp` route except `/api/v1/health`) or explicit `NERO_TRUSTED_LOOPBACK_PROXY=1` (for containers whose host port publishing is restricted to `127.0.0.1`).
- **Fail-closed admin boundary:** `ToolGateway::verify_admin_headers` fails closed (`false`) whenever no token is configured; daemons auto-generate an ephemeral 64-hex admin token if `NERO_ADMIN_TOKEN` is unset in dev and refuse empty or default dev tokens (`nero-podman-admin-dev`) when `NERO_ENV=production`. High-impact mutations (`grants`, `kill-switch`, `autonomy`, `mcp-pins`, `hooks`, `mcp-servers`, `chaos`, `authorize_goal`, `operator_signoff: true`, and `User`/`Verified` memory trust) enforce this constant-time token.
- **Dataflow, DNS pinning, egress, filesystem & durable worker guards:**
  - `POST /api/v1/harness/tools/dispatch` strips caller-supplied `allowed_tools`, clamps autonomy `<= L3`, enforces server-derived risk/egress, locks `target_environment = "sandbox"`, and ORs server-observed `(tainted, read_private_data)` watermark (non-admin callers can never clear server taint/private state).
  - `POST /api/v1/harness/tools/execute` maintains a monotonic process-wide `direct:global` watermark alongside per-`session_id` state so rotating `session_id` or switching to `Detached` cannot launder private data to external egress (while Ghost & Blackbox still leave zero memory/audit/PG traces).
  - Parallel tool fan-out serializes any round containing egress or private+taint mixes; first-egress allowlist guard covers `web_fetch`, `web_search` (blocks public Wikipedia fallback when private context is loaded and SearXNG is unset), and external `mcp_call` / `mcp_list_tools` endpoints.
  - `web_fetch` resolves DNS once, rejects private/loopback/metadata/CGNAT/ULA/IPv4-mapped IPs, **pins `reqwest` directly to those validated `SocketAddr`s (`resolve_to_addrs`)** to eliminate DNS-rebinding TOCTOU, disables HTTP redirects (`redirect::Policy::none()`), and caps streaming reads at `256 KiB`.
  - `safe_join_jailed` canonicalizes paths with `std::fs::canonicalize` to block symlink escapes and secret-file aliases.
  - `Idempotency-Key` is scoped by `(principal, route, key)` with 15-minute TTL, SHA-256 request payload fingerprinting (`HTTP 409 Conflict` on mismatch), and **Valkey 9 write-through/read-through (`SET ... EX 900`)** so keys survive `nero-apid` restarts.
  - Cron ticks claim due jobs atomically both in RAM and durably inside PostgreSQL 19.0 (`UPDATE tasks.scheduled_jobs ... WHERE date_trunc('minute', last_run_at) < ...`); concurrent mission `execute` calls serialize under a per-mission async mutex (`HTTP 409 Conflict` on duplicate); `pause`, `cancel`, and `kill-switch` abort active worker `AbortHandle`s immediately.

### Known Limits & Deliberate Scope Boundaries (Honest Inventory)

- **Single-operator loopback trust model:** Non-admin routes (`/api/v1/chat`, `/tools/execute`, `/missions`, `/schedules`, `/wasm/run`, `/v1/*`) are intentionally unauthenticated on `127.0.0.1` per operator ergonomics (enable `NERO_REQUIRE_OPERATOR_AUTH=1` if exposing beyond loopback).
- **PostgreSQL `NoTls`:** `PgStore` currently uses `tokio_postgres::NoTls` over local loopback / private Podman pod network; remote Proxmox deployments MUST route over WireGuard or add `tokio-postgres-rustls`.
- **Solo-maintained repository:** Direct-to-`main` solo workflow (no external PR/issue backlog). CI enforces `--locked`, `cargo-llvm-cov` coverage reporting, and `.github/workflows/release.yml` publishes CI-built `--locked` releases with SBOM + cryptographic Sigstore OIDC Build Provenance Attestations (`actions/attest-build-provenance@v2`).

The browser download builds a local ShareGPT JSON file from the user and assistant messages plus a compacted summary when present. It omits separate reasoning fields, tool events and memory reference metadata. Review the conversation itself before sharing it. The technical ShareGPT API remains a separate export with additional fields.

Goals now have a separate draft, model, memory mode, tool enablement, step budget and acceptance criteria. The chat shortcut seeds an empty goal from the standard composer without submitting it. Review selected criteria before signing off a step. An empty selection never sends operator approval. A failed create may already exist in server memory, so refresh before retrying. The browser test exercises a simulated persistence failure and confirmation. A throwaway offline instance of the existing Rust image also accepted a synthetic goal, listed it and stopped it. Model execution and PostgreSQL writes were outside that smoke test.

The [console](crates/nero-control-plane/src/static/index.html) opens in chat. Standard sends create a harness session on the first message and include its ID on subsequent requests. Titles use the first 60 characters of the normalized message. The sidebar lists the ten most recent sessions. Ctrl/Cmd+K searches all session titles. Drafts are held only in the open page. Private modes retain their separate paths. Disconnecting an SSE reader cannot cancel work already running on the server.

Dashboard holds telemetry, Governance holds administrative controls and Sentinel requires an explicit refresh to query Proxmox status. Harness tabs separate goals, tool execution, sessions, schedules, inventory and hooks. Rebuild the embedded HTML with the API binary for release. No migration is needed. The release and CI badges above refer to the prior build.

Run `python tests/test_console_ui.py` with Playwright and its Chromium binary installed. The browser contract uses simulated streams and offline fixtures. Local read-only checks covered the running API via a separate preview server. The packaged live test passed two turns with local Ollama Qwen 2.5 0.5B on a disposable database, including API replacement, browser reopening and memory reference restoration. It checks transport and persistence, not answer quality or GPU throughput. Production writes, mobile hardware and release publishing remain unverified. Roll back by reverting the console changes and rebuilding the previous API image.

### Standard chat durability

#### Local preview with separate history

Build `localhost/nero-os:1.0.3` (or override `NERO_PREVIEW_IMAGE`) using `podman build -t localhost/nero-os:1.0.3 -f Containerfile .`. With Podman running, use `python scripts/console_preview.py start` from the repository root to launch an **authenticated, `--internal` network-sandboxed** preview pod on `http://127.0.0.1:8792/` (zero outbound Internet/LAN egress, `--cap-drop=ALL`, `no-new-privileges`, and an ephemeral per-pod access token with 1-click `HttpOnly; SameSite=Strict` cookie bootstrap URL printed on `start`; pass `--allow-models` only if you deliberately want host model bridge access). Reusing an existing pod validates its real Podman networks, v2 hardening flags, and `--allow-models` agreement (failing closed on mismatch and never printing `"sandboxed"` when egress exists). Use `status` to verify unauthenticated `401` + packaged UI/DB/OPA health, `stop` to pause without deleting data, or `destroy` to remove the pod and internal network.

The [launcher](scripts/console_preview.py) expects locally cached images and isolates the pod inside a dedicated Podman `--internal` network by default (pass `--allow-models` only when you want it to reach the Windows model bridges on 8081 and 11435 and share local inference capacity with the primary stack). PostgreSQL, Valkey and OPA are private to the preview pod. Standard history is retained on stop/start in the preview's own database volume. Do not remove the pod or prune volumes containing wanted history. The preview has its own scheduler. Administrative routes and the preview entrypoint itself are gated by ephemeral tokens. No production credentials, GPU sensor, search service, vector store, tracing service or infrastructure connectors are configured. The [proxy](infrastructure/podman/preview.Caddyfile) exposes only the authenticated console, site and application API on host loopback. Use only on a trusted single-user workstation.

The model selectors use the primary model name from the router overview. The actual engine can differ on fallback. A separate disclosure under the answer shows retrieved memory references. Only short hexadecimal labels survive in the optional `memory_refs` field of standard session events. Older events load with an empty list. Labels are informational, unsuitable for unique lookups and excluded from the copied reply and ShareGPT export.

The optional [live browser test](tests/test_console_live.py) requires a preinstalled Ollama model reachable through Podman's host gateway. It creates a separate network and disposable PostgreSQL 19 cluster, publishes a temporary API on host loopback, and sends two synthetic prompts with tools disabled. The model may remain loaded according to the Ollama keep-alive configuration. Use the local bridge port if it differs from the Ollama default.

```powershell
podman build -t localhost/nero-os:console-live-qa -f Containerfile .
$env:NERO_LIVE_UI_IMAGE = "localhost/nero-os:console-live-qa"
$env:NERO_LIVE_UI_MODEL = "qwen2.5:0.5b"
$env:NERO_LIVE_UI_PORT = "11435"
python tests/test_console_live.py
```

The streaming API reports `session_storage` in the SSE meta and done events. Values are `postgres`, `volatile`, `failed` and `not_requested`. The independent `memory_persisted` flag confirms the episode write. Standard streaming clients must read the events since the initial headers precede the database writes. Private streams retain the false persistence header. This change only covers the streaming endpoint. A failed session write can leave messages visible in RAM. The two database writes are independent.

Run the [restart test](tests/test_console_restart.py) from the repository root with Podman, Python Playwright, Chromium, and cached `pgvector/pgvector:pg19` and `python:3.13-slim` images.

```powershell
podman build -t localhost/nero-os:console-qa -f Containerfile .
$env:NERO_CONSOLE_TEST_IMAGE = "localhost/nero-os:console-qa"
python tests/test_console_restart.py
```

The disposable test checks the packaged HTML, fresh migrations, a second browser and API instance, restored context at the model boundary, a forced failed session update, and private requests with a supplied standard session ID. It uses a simulated model and buffered SSE. No production service is restarted. For Rust workspace tests inside the builder stage, mount the repository skills directory read-only at `/src/skills` so the disk catalog test can read its fixtures.

## 1. Copy-Paste Bootstrap Prompt for Any AI Agent

Share this block verbatim when starting a new session on any AI platform:

```text
You are working on NERO AI (https://github.com/Mohamed-DN/nero-ai), currently at v1.0.0.
Read these 6 files before making any plan or edit:
1. HANDOVER.md (live topology, verified state, solved pitfalls, P0-P3 backlog)
2. AGENTS.md (4-Stack operating rules: GStack + PStack + MStack + AStack + anti-slop)
3. CONTEXT.md (shared ubiquitous domain glossary)
4. DESIGN.md ("NERO Instrument" permanent visual system for all UI/web work)
5. SOUL.md (Tier 1 operational identity loaded into KV-cacheable prompt prefix)
6. wiki/audits/honest-4-axis-evaluation.md (separate uninflated scores & open gaps)

Hard non-negotiable rules:
- 100% pure-Rust core (13 crates, clippy -D warnings, unwrap_used = "deny").
- PostgreSQL 19.0 (pgvector/pgvector:pg19) + Valkey 9 ONLY. Zero Redis servers or crates.
- Full support for uncensored, abliterated, and unbound models (Muse Unbound, Qwen4 Uncensored). Never add model-censorship bans; safety lives deterministically outside the LLM (OPA v1, Lifecycle Hooks, MCP SHA-256 pinning, PG19 FORCE RLS, Anti-SSRF).
- Preserve Ghost (secret_readonly: reads memory, zero writes/traces/cache) and Blackbox (detached: zero reads, zero writes/traces/cache) memory isolation invariants.
- Keep work and personal memory apart (ADR-0036): every read or write of memories, documents and chunks goes through `PgStore::rows_in` with the choice in force. `tests/memory_areas_live.py` shows it on a real database.
- A script that changes a database runs only after the operator's approval, with the account for changes, and exactly as shown (ADR-0037). No tool may put statements of its own into such a request.
- Keep all repository code/docs in English; keep Mission Control (/) and public site (/site) bilingual EN | IT following DESIGN.md.
- Keep *.nero.localhost strictly local loopback (127.0.0.1, auto_https off).
- Zero OPSEC leaks (no private corporate identifiers, passwords, or SSH keys).
- Zero AI slop: every claim backed by file/number/command; state unproven items plainly; close existing gaps before adding features; update wiki/log.md after shipping.
```

---

## 2. What NERO AI v1.0.0 Actually Is Today (Verified vs Unproven)

### Proven & Verified Live (2026-12-29)
- **Workspace:** 13 Rust crates, 7 release binaries (`nero-apid`, `nero-oracle-collector`, `nero-tool-gatewayd`, `nero-gpu-managerd`, `nero-model-routerd`, `nero`, `nero-rust-arena`), **57 Rust tests**, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo-deny` (0 advisories, 0 `redis` crates), **4 Python/schema/OPSEC tests**, **16 OPA v1.23.3 tests**.
- **Embedded `wasmi 2.0.6` Fuel-Metered WebAssembly Sandbox (`crates/nero-harness/src/wasm_sandbox.rs`, ADR-0028):** 14th real tool `wasm_exec` + `POST /api/v1/harness/wasm/run`; zero host capabilities, `<= 1 MiB` linear memory cap, `OutOfFuel` kills infinite loops in `< 1 ms`, pre-instantiation SHA-256 digest pinning.
- **Real SSE Streaming Chat (`POST /api/v1/chat/stream`) & MCP `2026-07-28` Hardening (`POST /mcp`):** streams `meta`, `tool_trace`, `delta`, `done` with Ghost/Blackbox `Cache-Control: no-store`; `/mcp` enforces DNS-rebinding `Origin` HTTP 403 and rejects legacy `Mcp-Session-Id` with HTTP 400.
- **Live 5-Task Multi-File RTX 5070 Ti Arena (`evaluations/rust/results/rtx-5070-ti-v1-multifile-*.json`):** `Muse-Glimmer-1.5-30B-Unbound` scored **5/5 (`100%`, 2/2 multi-file 1st try, `318.36 avg / 460.3 peak tok/s`, `0.965`)** vs `Qwen4-35B-A3B-Uncensored` (`406.06 tok/s`, `0/2` multi-file, `0.435`).
- **Playwright MCP Profile & Automated Live Soak Verifier:** `infrastructure/podman/podman-compose.browser.yml` (`mcr.microsoft.com/playwright/mcp:latest` on `127.0.0.1:8931`) + `nero soak-verify --live-cron-tick`.
- **Full PostgreSQL 19.0 Durability (`crates/nero-control-plane/src/pg_store.rs`, migrations `000..011` and `013`):**
  - `nero-apid` hydrates and writes through `memory.items` (`FORCE RLS`), `tasks.missions`, `goals.items`, `tasks.harness_sessions`, `tasks.goal_runs` (with DB-level `CHECK (memory_mode = 'standard')`), `tasks.scheduled_jobs`, and `security.audit_events` (`GET /api/v1/persistence/status`).
  - **Ghost (`secret_readonly`) & Blackbox (`detached`) zero-SQL & zero-audit proof:** `ToolGateway::evaluate_with_audit(..., persist_audit)` suppresses both in-memory audit-chain append / Valkey `XADD` AND PG 19.0 `INSERT` (`+0` rows across `memory.items`, `tasks.harness_sessions`, `tasks.goal_runs`, `security.audit_events`).
- **Pure-Rust Hermes × DeepSeek `dsh` × Best-of-Agent-Harnesses Synthesis (`crates/nero-harness`):**
  - **3-Tier KV-Cacheable Prompt Compiler** ([prompt_compiler.rs](crates/nero-harness/src/prompt_compiler.rs) + [SOUL.md](SOUL.md)): separates Tier 1 Stable (`stable_prefix_sha256` for Basalt prefix caching), Tier 2 Context (skills), and Tier 3 Volatile (memory + summary); completely stripped in Blackbox mode.
  - **DeepSeek `reasoning_content` + `reasoning_effort`:** preserves thinking tokens across multi-turn tool calls (`agent_loop.rs`, `nero-model-router`).
  - **13 Real Built-In Tools** ([tools.rs](crates/nero-harness/src/tools.rs)): adds Hermes **`session_search`** (cross-session recall; allowed in Standard & Ghost, blocked in Blackbox) and autonomous **`skill_create`** (writes validated `skills/learned/<slug>/SKILL.md`, hot-reloads `SkillCatalog`, hard-blocked in Ghost & Blackbox).
  - **Parallel Read-Only Tool Fan-Out (`tokio::task::JoinSet`) + Runaway Duplicate-Call Guard** ([agent_loop.rs](crates/nero-harness/src/agent_loop.rs)).
  - **Durable Append-Only Session Fork, Middle-Window Compaction & ShareGPT Export** ([session_log.rs](crates/nero-harness/src/session_log.rs)).
  - **Background 30s 5-Field UTC Cron Worker** ([scheduler.rs](crates/nero-harness/src/scheduler.rs)): validates 5-field cron expressions, computes `next_run_utc`, deduplicates per UTC minute, obeys Kill Switch, and persists ticks & launched `/goal` runs to PG 19.0.
  - **5-Task Multi-File NERO Rust Arena** (`evaluations/rust/nero-rust-arena/src/bin/nero-rust-arena.rs`): verifies cross-module Rust tasks (`types.rs`+`policy.rs`+`lib.rs`, `events.rs`+`lib.rs`) alongside ownership, lock-free atomics, and state machines.
  - **One-Click Windows Launcher:** `scripts/start-nero.ps1` (with host RAM health warning) & `scripts/stop-nero.ps1`.
  - **Machine-Readable Discovery:** `GET /llms.txt` ([llms.txt](llms.txt)).
- **Database & Hot State:**
  - **PostgreSQL 19.0** (`docker.io/pgvector/pgvector:pg19`, `pgvector 1.0.0`, `pgcrypto 1.4`): migrations `000..006` applied; live `FORCE RLS` exploit test (`SET LOCAL app.bypass_rls = 'true'` as `nero_runtime`) returns **0 leaked rows**.
  - **Valkey 9.1** (`docker.io/valkey/valkey:9.1-alpine`): `HEXPIRE` per-field TTL grants, instant `HDEL` revocations, Streams (`nero:events`).
- **Local RTX 5070 Ti 16 GB Blackwell (`sm_120`) Inference (`Basalt v0.12.0` + `Ollama v0.40.26` failover):**
  - `Muse-Glimmer-1.5-30B-Unbound` (`coder`, `STQ 2.50bpw + kv=fp8 + DFlash-2`): **261.87 avg / 324.7 peak tok/s**, **3/3 compile, 3/3 tests, 3/3 anti-cheat clean**, **14,397 MiB VRAM**, score **0.777**.
  - `Qwen4-35B-A3B-Uncensored` (`general`, `STQ 3.00bpw MoE + kv=int8`): **441.77 avg / 496.2 peak (648.8 burst) tok/s**, **97.8% expert hit**, **15,275 MiB VRAM**, score **0.370** (penalized by `inspect_rust_diff()` for inserting `#[allow]`/`.unwrap()` during Clippy repair turns).
  - `qwen2.5-coder:14b` (Ollama fallback, `Q4_K_M`, 1.14 GB RAM spill): **6.89 tok/s**, **2/3 tests**, **15,674 MiB VRAM**, score **0.528**.
  - Raw JSON: [evaluations/rust/results/rtx-5070-ti-phase0-live.json](evaluations/rust/results/rtx-5070-ti-phase0-live.json).
- **Native Rust ReAct Harness (`crates/nero-harness`):**
  - Multi-turn OpenAI tool-calling loop ([agent_loop.rs](crates/nero-harness/src/agent_loop.rs)) + **11 real built-in tools** ([tools.rs](crates/nero-harness/src/tools.rs)): `web_search` (live self-hosted **SearXNG**, 27 results verified + Wikipedia HTTPS fallback), `web_fetch` (`reqwest` `rustls-tls` + hard Anti-SSRF guard), `memory_search`, `memory_write`, `skills_list`, `skills_load`, `mcp_list_tools`, `mcp_call`, `sql_inspect`, `workspace_list`, `workspace_read`.
  - **Live proof on RTX 5070 Ti:** Basalt `Qwen4 35B-A3B` autonomously invoked `web_search` (`1415 ms` on SearXNG) and answered with live PostgreSQL 19 release facts.
  - **Built-in MCP JSON-RPC 2.0 Server (`POST /mcp`):** serves `initialize`, `tools/list`, `tools/call` with **7 SHA-256 pinned descriptors** verified against `ToolGateway`.
  - **Disk-Backed Skill Catalog ([skills_loader.rs](crates/nero-harness/src/skills_loader.rs)):** loads 4 schema-validated skills from `skills/examples/` (`postgres-health-check`, `rust-debugger`, `web-research-verified`, `zero-trust-security-audit`).
  - **9 Lifecycle Hooks ([hooks.rs](crates/nero-harness/src/hooks.rs)):** `BuiltinMemoryIsolationGuard` (priority 1), `BuiltinSqlReadOnlyGuard`, `BuiltinDenyToolPrefix (governance.*)`, `BuiltinSecretRedactor`, `BuiltinGoalCompletionGate` (`block_stop`).
- **Private Memory Isolation (`MemoryMode` — proven live on RTX 5070 Ti):**
  - **Ghost (`secret_readonly`):** reads 10D memory (`cites=4`, `X-NERO-Memory-Read: true`), writes **0** episodes / **0** Phoenix OTLP spans / **0** router cache / **0** `localStorage` (`X-NERO-Memory-Persisted: false`, `Cache-Control: no-store`), blocks `memory_write`.
  - **Blackbox (`detached`):** reads **0** memory (`cites=0`, `X-NERO-Memory-Read: false`), writes **0** episodes / **0** OTLP spans / **0** cache, blocks ALL `memory_*` tools.
- **Observability, Vector & Voice:**
  - **VictoriaMetrics** (`:8428`), **Grafana 13.0.2 OSS** (`:3000`, auto-provisioned PG19 + VM dashboard), **Arize Phoenix v23.4.0** (`:6006`, pure-Rust Protobuf OTLP spans), **Qdrant Rust** (`:6333`, `7/7` live `bge-m3` 1024-dim vectors synced).
  - **NERO Voice** (`services/nero-voice/`, `:8093`, CPU, 0 MiB VRAM): `Qwen3-TTS-12Hz-0.6B-CustomVoice` + `Faster Whisper small` (`int8` + `soundfile` decoder). Live Italian roundtrip verified (99.2% confidence).
- **Local-Only `*.nero.localhost` Reverse Proxy (`nero-proxy`):**
  - `caddy:2-alpine` (`auto_https off`) bound strictly to `127.0.0.1:8080` ([Caddyfile](infrastructure/local-domains/Caddyfile)); all 9 routed backends returned `HTTP 200`. Windows `hosts` installer at [setup-local-hosts.ps1](infrastructure/local-domains/setup-local-hosts.ps1).

### Honest Gaps & Single-Operator Trust Boundary
1. **Single-Operator Loopback Auth Boundary (Intentional Design):** `nero-apid` binds strictly to `127.0.0.1` loopback. Day-to-day local operator workflows (chat, Ghost/Blackbox, sessions, goals, missions, memory, tools, schedules) remain intentionally frictionless without OAuth/JWT gates; a single optional `X-NERO-Admin-Token` protects R5 governance & fault-injection roots (`governance/*`, `goals/{id}/authorize`, `harness/hooks` POST, `harness/mcp/servers` POST, `sentinel/chaos/plan`, `sentinel/targets`, `sentinel/alerts` changes, `sentinel/discovery` POST, `sentinel/watch-log`) and clamps non-admin `POST /api/v1/memory/items` away from `User`/`Verified` trust spoofing.
2. **Proxmox VE API v2 untested on live host:** `crates/nero-sentinel/src/proxmox.rs` passes unit tests on fixtures, not yet connected to a live `NERO_PVE_URL` / `NERO_PVE_TOKEN`.
3. **24-hour unattended overnight soak log pending:** Single-cycle live background Tokio cron worker firing + bounded iteration-1 step execution (`cron_step_executed:<run_id>:iter=1`) & PG 19.0 checkpoint persistence is verified by `nero soak-verify --live-cron-tick`, while a full 24h unattended multi-cycle overnight run log is still pending.
4. **Windows Podman loopback bridges:** On Windows workstations where the RTX 5070 Ti stays local, host Basalt (`:8088`) and Ollama (`:11434`) reach rootless Podman WSL2 via detached SSH loopback tunnels + explicit private-IP `socat` bridges (`bind=$vmIp,range=$vmIp/32`, never `0.0.0.0`), automated as independent WMI Windows OS processes via Base64 PowerShell (zero `cmd.exe` quoting, CreationDate + marker anti-PID-reuse verification in `scripts/stop-nero.ps1`). Least-privilege physical GPU `nvidia-smi` telemetry mounts `/dev/dxg` + `/usr/lib/wsl:ro` **only** into `nero-gpu-managerd` (with 4s timeout & 45s staleness tracking), while `nero-apid` reads hardware stats over internal `nero-net`.
5. **Windows `hosts` mapping:** Browsers open `*.nero.localhost:8080` without it. A name of your own in `NERO_LOCAL_DOMAIN` requires running `infrastructure/local-domains/setup-local-hosts.ps1` once in an elevated PowerShell (`127.0.0.1:8000` works immediately with zero Admin setup).

---

## 3. Live Workstation Topology & Local `*.nero.localhost` Map

All containers run on Podman network `nero-net` bound exclusively to `127.0.0.1`.

| Service / Container | Local `*.nero.localhost` URL | Loopback URL | Notes |
|---|---|---|---|
| Public Site & Wiki (`EN \| IT`) | `http://nero.localhost:8080/` | `http://127.0.0.1:8000/site` | Warm Mineral Paper default (`DESIGN.md`) |
| Mission Control (`EN \| IT`) | `http://app.nero.localhost:8080/` | `http://127.0.0.1:8000/` | Standard + Ghost + Blackbox + Live Tool Runner |
| Control Plane API & MCP `/mcp` | `http://api.nero.localhost:8080/` | `http://127.0.0.1:8000/mcp` | `nero-apid` (`localhost/nero-os:1.0.0`) |
| Grafana 13 OSS | `http://grafana.nero.localhost:8080/` | `http://127.0.0.1:3000/` | Auto-provisioned PG19 + VictoriaMetrics |
| VictoriaMetrics TSDB | `http://metrics.nero.localhost:8080/vmui` | `http://127.0.0.1:8428/vmui` | 5s scrape, 90d retention |
| Arize Phoenix OTLP | `http://traces.nero.localhost:8080/` | `http://127.0.0.1:6006/` | `PHOENIX_ENABLE_AUTH=false` (loopback) |
| Qdrant Vector DB (Rust) | `http://vector.nero.localhost:8080/dashboard` | `http://127.0.0.1:6333/dashboard` | Collection `nero_memory_v6` (`1024-dim` Cosine) |
| SearXNG Private Search | `http://search.nero.localhost:8080/` | `http://127.0.0.1:8888/` | JSON + HTML enabled (`settings.yml`) |
| Basalt v0.12.0 (RTX 5070 Ti) | `http://llm.nero.localhost:8080/` | `http://127.0.0.1:8088/` | Native Windows process + `nero-basalt-bridge` |
| NERO Voice (CPU) | `http://voice.nero.localhost:8080/` | `http://127.0.0.1:8093/` | `services/nero-voice` (`Qwen3-TTS` + `Faster Whisper`) |
| PostgreSQL 19.0 + pgvector | *(internal)* | `127.0.0.1:5432` | `nero-postgres` (`pgvector/pgvector:pg19`) |
| Valkey 9.1 | *(internal)* | `127.0.0.1:6379` | `nero-valkey` (Zero Redis) |
| OPA v1.23.3 | *(internal)* | `127.0.0.1:8181` | `nero-opa` (`policies/tools.rego`) |
| Model Router / GPU / Gateway | *(internal)* | `:8090` / `:8091` / `:8092` | `localhost/nero-os:1.0.0` |

Browsers open `*.nero.localhost` by themselves. For a name of your own, set `NERO_LOCAL_DOMAIN` and run once in an Administrator PowerShell:
```powershell
powershell -ExecutionPolicy Bypass -File infrastructure/local-domains/setup-local-hosts.ps1
```

---

## 4. Key Files & Crate Map

| Path | Responsibility |
|---|---|
| `crates/nero-contracts/src/lib.rs` | Wire types: `MemoryMode`, `RiskClass`, `AutonomyLevel`, `GpuTelemetry`, `PersistentGrant`, `McpToolPin`, `RustArenaScorecard` |
| `crates/nero-harness/src/{lib,tools,agent_loop,hooks,mcp_bridge,skills_loader,goal_loop}.rs` | Native Rust ReAct loop, 11 real tools, 9 hooks, MCP JSON-RPC 2.0, disk skills, non-stop `/goal` Stop Gate |
| `crates/nero-control-plane/src/{lib,observability}.rs` | Axum 0.8 server, REST + `/mcp` + `/metrics`, Ghost/Blackbox headers, OTLP Protobuf encoder, Qdrant mirror |
| `crates/nero-control-plane/src/static/index.html` | Bilingual `EN \| IT` Mission Control UI (`DESIGN.md`) |
| `site/index.html` | Bilingual `EN \| IT` public product, benchmark & wiki site (`DESIGN.md`) |
| `crates/nero-model-router/src/lib.rs` | Circuit-breaker OpenAI router (`Basalt STQ` → `Ollama`), `tools` forwarding, `no_cache` bypass |
| `crates/nero-tool-gateway/src/{lib,egress,opa,valkey,camel}.rs` | Zero-Trust PDP, OPA v1 HTTP client, Valkey 9 `HEXPIRE`, Anti-SSRF, CaMeL, hash-chained audit |
| `crates/nero-sentinel/src/` | DBA engine: Holt/MAD/CUSUM forecast, Watcher, AST SQL Guard, HypoPG, RALPH, A–Z Fleet, Proxmox client |
| `crates/nero-oracle-collector/src/main.rs` | Separate program that checks one Oracle database read only, started by `nero-apid` for each check |
| `crates/nero-memory/src/` | 10D bi-temporal memory, HippoRAG 2 PPR, Observation Masking, Temporal Claim-Check |
| `database/migrations/000..006_*.sql` | PostgreSQL 19.0 schemas, `pgvector` `halfvec(1024)`, `FORCE RLS`, audit chain trigger |
| `infrastructure/local-domains/{Caddyfile,setup-local-hosts.ps1}` | Loopback-only `*.nero.localhost` reverse proxy + Windows hosts setup |
| `infrastructure/searxng/settings.yml` | Self-hosted SearXNG JSON + HTML config |
| `skills/examples/*/skill.yaml` | 4 schema-validated disk skills loaded by `SkillCatalog` |
| `wiki/` | Karpathy LLM Wiki (`SCHEMA.md`, `index.md`, `log.md`, `concepts/*`, `audits/honest-4-axis-evaluation.md`) |

---

## 5. Hard-Won Pitfalls Already Solved (Do Not Re-Hit These!)

1. **Workspace Clippy lint:** `unwrap_used = "deny"` in root `Cargo.toml`. Never write `.unwrap()` in any crate; use `.unwrap_or_else(...)`, `?`, or `.expect(...)` in tests only.
2. **Rust toolchain on Windows workstation:** `cargo` is not installed natively on Windows; compile and test inside `docker.io/library/rust:1-slim-trixie` using **`bash -c`** (NOT `bash -lc`, which resets `PATH` and hides `/usr/local/cargo/bin`):
   ```powershell
   podman run --rm --network=host -v "${PWD}:/src" -v nero_cargo_cache:/usr/local/cargo/registry -w /src -e CARGO_HTTP_MULTIPLEXING=false docker.io/library/rust:1-slim-trixie bash -c "rustup component add rustfmt clippy >/dev/null 2>&1 && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace"
   ```
3. **Basalt v0.12.0 on 16 GB RTX 5070 Ti:** `Muse 30B Unbound` requires `kv=fp8` (`--kv-cache-type fp8`) to stay at `14.4 GiB` without OOM; `Basalt` enforces strict `Host` DNS-rebinding checks, so Caddy MUST send `header_up Host host.containers.internal:8081` when proxying `llm.nero.localhost`.
4. **Windows Podman → Host Bridges:** `nero-basalt-bridge` (`:8081`) and `nero-ollama-bridge` (`:11435`) run with `--network host`, so containers on `nero-net` reach them via `http://host.containers.internal:8081/v1` and `http://host.containers.internal:11435/v1` (NOT by container name).
5. **Rootless Podman port binding:** Binding host port `80` fails in rootless Podman (`ip_unprivileged_port_start=1024`). `nero-proxy` binds `127.0.0.1:8080:80` by default and matches both `host` and `host:8080`.
6. **Arize Phoenix v23.4.0 OTLP:** Rejects JSON with HTTP `415` — requires `Content-Type: application/x-protobuf` (handled by zero-dependency wire encoder in `observability.rs`) and `PHOENIX_ENABLE_AUTH=false` for loopback dev.
7. **Faster Whisper + Python 3.14 / PyAV 19:** Decode WAV via `soundfile` to 16 kHz mono float32 numpy array (already patched in `services/nero-voice/server.py`) to avoid PyAV 19 `metadata_errors` crash.
8. **Qdrant `bge-m3` VRAM contention:** After `POST /api/v1/observability/vector/sync` uses Ollama `bge-m3`, run `ollama stop bge-m3:latest` so all 16 GB VRAM remain free for Basalt.
9. **`MemoryMode::SecretReadOnly` serde name:** Explicitly pinned with `#[serde(rename = "secret_readonly", alias = "secret_read_only")]` so UI, hooks, CI, and Rust stay aligned.
10. **`cargo-deny` + `rustls-tls`:** `CDLA-Permissive-2.0` is allowlisted in `deny.toml` for `webpki-roots`. `redis` crate remains hard-banned.
11. **Skill YAML schema:** `spec.permissions.network.egress` only accepts `none | allowlist | sandbox-internet` (`skills/schema/skill.schema.json`), checked by `uv run pytest -v`.

---

## 6. Prioritized Next-Work Backlog (P0 → P2)

Close existing gaps before adding speculative features (`PStack` discipline):

1. **`P0` — Live Proxmox VE Integration:**
   - Configure read-only `NERO_PVE_URL` + `NERO_PVE_TOKEN` (never committed to Git!) and verify real node/VM telemetry in `nero-sentinel`.
2. **`P1` — 24-Hour Unattended Overnight Soak Log:**
   - Run and archive a full 24h unattended cron + `/goal` + Dreaming soak report confirming zero OOM, zero lease deadlock, and intact hash-chained PG 19.0 audit log.
3. **`P2` — Optional Dedicated Linux/Proxmox GPU Host Migration:**
   - When a Linux/Proxmox server with GPU passthrough is available, drop the Windows WSL2 SSH bridges and run Basalt + rootless Podman natively on the same host loopback.

---

## 7. Mandatory Pre-Commit & Release Verification Checklist

Before committing or cutting a tag (`vX.Y.Z`):
```bash
# 1. Rust formatting, strict Clippy, all 52+ workspace tests (inside rust:1-slim-trixie or local Rust 1.85+)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 2. Python SDK, JSON/YAML schemas, Markdown relative links, OPSEC check
uv run ruff check adapters tests services/nero-voice
uv run pytest -v

# 3. Rebuild rootless OCI image & verify live health
podman build --network=host -t localhost/nero-os:1.0.0 -f Containerfile .

# 4. After pushing main & tag: verify 6/6 CI jobs + Release artifacts
gh run list --limit 4
```

Remember: update `wiki/log.md` and `wiki/audits/honest-4-axis-evaluation.md` whenever real capabilities or scores change.
