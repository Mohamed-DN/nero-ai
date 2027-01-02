# NERO AI — Wiki Log

Append-only chronological record. Filter recent entries with `grep "^## \[" wiki/log.md | tail -10`.

## [2026-12-29] init | Created Karpathy LLM Wiki (AStack)
- Added `wiki/SCHEMA.md`, `wiki/index.md`, and `wiki/log.md`.
- Seeded 4 concept pages from verified repo code, ADRs `0025–0027`, and live RTX 5070 Ti benchmark JSONs.

## [2026-12-29] ingest | PostgreSQL 19.0 (`pgvector 1.0.0`) Upgrade
- Replaced `pgvector/pgvector:pg18` with `pgvector/pgvector:pg19` (`PostgreSQL 19.0 (Debian 19.0-2.pgdg13+1)`).
- Re-ran migrations `000..006` and the `FORCE RLS` spoofed-GUC exploit test on live PG 19.0: 0 rows leaked.

## [2026-12-29] ingest | 15 Engineering, Design & Anti-Slop Reference Repos
- Synthesized `GStack`, `PStack`, `MStack`, `AStack`, `Google DESIGN.md`, `Impeccable`, `Taste Skill`, `Emil Kowalski`, `Unslop`, `Hallmark`, `UI UX Pro Max`, `Anthropic skills`, `Awesome DESIGN.md`, `Humanizer`, and `stop-slop`.
- Published permanent design system at `DESIGN.md`, shared glossary at `CONTEXT.md`, and operating contract at `AGENTS.md`.

## [2026-12-29] audit | Separated 4-Axis Evaluation (v0.7.0)
- Recorded honest scores and unproven gaps in `wiki/audits/honest-4-axis-evaluation.md` (Idea 8.5/10, Spec 8.0/10, Implementation 7.5/10, Product 6.5/10).

## [2026-12-29] ship | v0.8.0 Real ReAct Harness, Ghost/Blackbox Vault & Local *.nero.localhost
- Replaced placeholder `mcp_bridge` stub with real Rust `ToolExecutor` (`web_search` via self-hosted SearXNG + HTTPS fallback, `rustls-tls` Anti-SSRF `web_fetch`, built-in MCP JSON-RPC 2.0 `/mcp` server + client, disk-backed `SkillCatalog` with 4 validated skills, `sql_inspect`, jailed workspace inspection) and `run_agent_turn` multi-turn OpenAI tool-calling loop.
- Added end-to-end `MemoryMode` enforcement: **Ghost** (`secret_readonly`: reads 10D memory, zero writes/traces/cache/localStorage, blocks `memory_write`) and **Blackbox** (`detached`: zero reads, zero writes/traces/cache, blocks all `memory_*`).
- Deployed `nero-searxng` (:8888) and rootless loopback-only `nero-proxy` (`caddy:2-alpine` on `127.0.0.1:8080`, `auto_https off`) routing all 10 `*.nero.localhost` local domains + `setup-local-hosts.ps1`.
- Fixed all 5 browser QA defects from v0.7.0 (`GpuTelemetry` field names, Sentinel `f.items` fleet list, `setAutonomy` payload, `/site` `#install` overflow, pill wrapping & full Italian i18n).

## [2026-12-29] handover | Added Universal AI & Operator Handover (`HANDOVER.md`)
- Created `HANDOVER.md` with copy-paste AI bootstrap prompt, live `v0.8.0` topology (`*.nero.localhost:8080`), 11 solved pitfalls, verified vs unproven split, and P0–P3 backlog.
- Cross-linked from `README.md`, `AGENTS.md`, and `wiki/index.md`.

## [2026-12-29] verification | Private memory tools

- Added the [private dispatch matrix](audits/private-tool-dispatch.md) and a control-plane regression test. Persistent SQL and remote exporters need separate verification.
- Peer review replaced a time-series assertion with hook counters, a standard-mode control and policy audit measurements. Ghost search adds one in-memory decision.

## [2026-12-29] ship | v0.8.1 Closed P0 PostgreSQL 19.0 Persistence & Ghost Zero-Audit Leak
- Integrated `codex-rls` commits `bd545ec` + `1e93d76` into `main` and closed the Ghost `+1` policy audit & Valkey publish leak via `ToolGateway::evaluate_with_audit(..., persist_audit)`.
- Implemented `crates/nero-control-plane/src/pg_store.rs` (`tokio-postgres`) hydrating and writing through `memory.items` (`FORCE RLS`), `tasks.missions`, `goals.items`, and `security.audit_events` to live PostgreSQL 19.0 with `GET /api/v1/persistence/status`.
- Upgraded CI `e2e-rust-live` with live `pgvector/pgvector:pg19` asserting 0 SQL writes in Ghost/Blackbox and positive persistence in `Standard` mode.

## [2026-12-29] ship | v0.9.0 Pure-Rust Hermes × DeepSeek `dsh` × Best-of-Agent-Harnesses Synthesis
- Studied `NousResearch/hermes-agent`, `deepseek-ai/deepseek-harness` (`dsh`), and `ryanalberts/best-of-agent-harnesses` and compiled architecture decision in `wiki/concepts/hermes-deepseek-harness-synthesis.md`.
- Rewrote 7 proven harness patterns natively in pure Rust (zero Node.js/Electron/Python runtime bloat):
  1. **3-Tier KV-Cacheable Prompt Compiler** (`crates/nero-harness/src/prompt_compiler.rs` + `SOUL.md`, deterministic `stable_prefix_sha256`, stripped completely in Blackbox mode).
  2. **DeepSeek `reasoning_content` + `reasoning_effort` passthrough** across multi-turn tool-calling rounds (`crates/nero-model-router/src/lib.rs`, `agent_loop.rs`).
  3. **Append-Only Session Log, Fork, Middle-Window Compaction & ShareGPT Export** (`crates/nero-harness/src/session_log.rs`, `/api/v1/harness/sessions/*`).
  4. **Autonomous Skill Creation (`skill_create`, 12th real tool)** writing validated `skills/learned/<slug>/SKILL.md` with hot-reload and Ghost/Blackbox PreToolUse hard-block (`skills_loader.rs`, `tools.rs`, `hooks.rs`).
  5. **Parallel Read-Only Tool Fan-Out (`tokio::task::JoinSet`)** + **Runaway Duplicate-Call Guard** (`agent_loop.rs`, inspired by `best-of-agent-harnesses`).
  6. **Native Rust Cron Scheduler** (`crates/nero-harness/src/scheduler.rs`, `/api/v1/harness/schedules/*`, opt-in disabled templates).
  7. **Machine-Readable `/llms.txt` Discovery** (`llms.txt`, served at `GET /llms.txt`).

## [2026-12-29] ship | v0.10.0 Full PG19 Durability (Sessions/Goals/Cron), Background Cron Worker, `session_search` & 5-Task Multi-File Arena
- Added `database/migrations/007_harness_persistence.sql` (`tasks.harness_sessions`, `tasks.goal_runs` with `CHECK (memory_mode = 'standard')`, `tasks.scheduled_jobs`) and extended `PgStore` + `hydrate_from_pg()` so ALL durable OS state survives restarts with zero SQL writes in Ghost/Blackbox.
- Implemented zero-dependency 5-field UTC Cron Expression parser, per-minute deduplication, `next_run_utc`, `POST /api/v1/harness/schedules/tick`, and a 30s background Tokio cron worker in `nero-apid` obeying the global Kill Switch.
- Added 13th real tool `session_search` (Hermes cross-session recall: allowed in Standard & Ghost, hard-blocked in Blackbox by `BuiltinMemoryIsolationGuard`).
- Expanded `evaluations/rust/nero-rust-arena` from 3 single-file tasks to 5 tasks including real multi-file module integration (`task4-multifile-lease-guard` across `types.rs`+`policy.rs`+`lib.rs`, `task5-existing-repo-ring-log` across `events.rs`+`lib.rs`).
- Marked legacy Python/PG18 ADRs (`0001`, `0002`, `0009`, `0017`) superseded in `docs/adr/README.md` and added one-click Windows launcher (`scripts/start-nero.ps1` with RAM health check + `scripts/stop-nero.ps1`).

## [2026-12-29] ship | v1.0.0 Embedded `wasmi 2.0` Wasm Sandbox, SSE Streaming, MCP 2026-07-28 Hardening, Playwright MCP & Live 5-Task Multi-File RTX 5070 Ti Arena
- Embedded pure-Rust `wasmi v2.0.6` + `wat` fuel-metered, memory-capped (`<= 1 MiB`), zero-capability, SHA-256 pinned WebAssembly sandbox (`crates/nero-harness/src/wasm_sandbox.rs`, 14th real tool `wasm_exec`, `POST /api/v1/harness/wasm/run`) closing ADR-0025's Wasm gap.
- Added native Axum SSE streaming (`POST /api/v1/chat/stream`) preserving Ghost/Blackbox `Cache-Control: no-store` & zero-write headers, wired live into Mission Control (`static/index.html`).
- Hardened `nero-apid POST /mcp` to MCP `2026-07-28`: rejects non-local `Origin` with HTTP `403 Forbidden` (DNS-rebinding defense) and legacy `Mcp-Session-Id` with HTTP `400 Bad Request`.
- Added opt-in headless Chromium MCP sidecar (`infrastructure/podman/podman-compose.browser.yml`, `mcr.microsoft.com/playwright/mcp:latest` on `127.0.0.1:8931`), `nero soak-verify --live-cron-tick` CLI, `ADR-0028`, and inline superseded headers inside `0001`, `0002`, `0009`.
- Executed live 5-task multi-file Rust Arena on physical RTX 5070 Ti (`Basalt v0.12.0`): `Muse-Glimmer-1.5-30B-Unbound` scored **5/5 (`100%`, 2/2 multi-file on 1st try, `318.36 avg / 460.3 peak tok/s`, `0.965` composite, `49.67s`)** vs `Qwen4-35B-A3B-Uncensored` (`406.06 tok/s`, `0/2` multi-file, `0.435` composite) — raw JSON archived in `evaluations/rust/results/rtx-5070-ti-v1-multifile-*.json`.

## [2026-12-29] ops | Windows RTX 5070 Ti Live WSL2 `/dev/dxg` Container Telemetry & Detached Standalone Launcher
- Added `infrastructure/podman/podman-compose.windows-gpu.yml` mounting `/dev/dxg` and read-only `/usr/lib/wsl` into rootless `nero-apid` & `nero-gpu-managerd` so Rust `probe_nvidia_smi()` (with automatic `/usr/lib/wsl/lib/nvidia-smi` fallback) streams live physical RTX 5070 Ti VRAM, temperature (`°C`), power draw (`W`), compute utilization (`%`), and Driver `610.88` into `/api/v1/gpu/hardware`, `/metrics`, Mission Control, VictoriaMetrics, and Grafana 13 (`nero-ai-observability.json`).
- Upgraded `scripts/start-nero.ps1` + `scripts/stop-nero.ps1` to launch Basalt v0.12.0, NERO Voice, and SSH Podman loopback bridges idempotently as independent detached Windows OS background processes (`%USERPROFILE%\.nero\logs\`, `%TEMP%\nero-ai-launcher-pids.json`) so closing an IDE/chat session never interrupts NERO AI.

## [2026-12-29] harden | Closed 14-Point Peer-Audit Findings (Zero Local-UX Friction)
- **Policy & MCP Security:** Closed OPA grant-expiry fail-open (`policies/tools.rego` + 2 new Rego tests -> 18 total; `opa.rs` now sends `now_ns` & `expires_at_ns`), enforced fail-closed MCP SHA-256 descriptor pinning before `mcp_call` (`tools.rs` + `mcp_bridge.rs`), replaced hardcoded policy context flags with real per-turn `tainted`/`read_private_data`/`egress` Lethal Trifecta tracking (`agent_loop.rs`), and removed fabricated `eval_passed`/`guardian_passed` defaults.
- **Memory, Skill & Goal Integrity:** Quarantined tainted `memory_write` entries (`Untrusted`/`Quarantined`), prevented non-admin `POST /api/v1/memory/items` from spoofing `User`/`Verified` trust without blocking local writes, blocked tainted `skill_create` and built-in skill overwrites (`skills_loader.rs`), and replaced blind `/goal` self-certification with `CriterionProof` / `operator_signoff` verification (`goal_loop.rs`).
- **Real Execution & Fail-Closed Persistence:** Wired background bounded step execution into `tick_due_schedules()` and `POST /api/v1/missions/{id}/execute`, added `PgStore` write-error tracking (`write_errors_total`, `nero_pg_write_errors_total`, HTTP `503` on durable PG write failure), protected `sentinel_chaos_plan` under the single `X-NERO-Admin-Token` R5 boundary while keeping day-to-day loopback workflows frictionless, and updated `HANDOVER.md` accurately.
- **Least-Privilege GPU & Windows Ops:** Removed `/dev/dxg` from `nero-apid` (mounted exclusively on `nero-gpu-managerd`, queried over internal `nero-net` via `NERO_GPU_MANAGER_URL`), added 4s `kill_on_drop` timeout + 45s staleness metrics (`nero_gpu_sensor_sample_age_seconds`, `nero_gpu_sensor_stale`), migrated `scripts/start-nero.ps1` from `cmd.exe` to Base64 PowerShell via WMI with `CreationDate` + marker anti-PID-reuse verification in `stop-nero.ps1`, and bound `socat` bridges explicitly to private VM IP + `/32` source range (`never 0.0.0.0`).

## [2026-12-29] console | Chat workspace and dashboard

The [console](../crates/nero-control-plane/src/static/index.html) restores standard session messages and separates monitoring from composition. The [browser contract](../tests/test_console_ui.py) checks keyboard navigation, stream disconnect, draft isolation and responsive layouts. See [handover](../HANDOVER.md) for deployment scope.

## [2026-12-29] console | Goal review

The [goal view](../crates/nero-control-plane/src/static/index.html) shows acceptance criteria and iteration history. [Browser tests](../tests/test_console_ui.py) exercise a rejected create, unsigned steps, cancelled approval, explicit sign-off and returning to a draft.

## [2026-12-29] console | Session durability

The [stream handler](../crates/nero-control-plane/src/lib.rs) reports session and episode writes separately. The [restart test](../tests/test_console_restart.py) exercises recovery, failed persistence and private-mode isolation with PostgreSQL 19. See the [handover](../HANDOVER.md) for reproduction and limits.

## [2026-12-29] console | Local model and memory references

The [live browser test](../tests/test_console_live.py) uncovered memory labels included in copied answers. The [console](../crates/nero-control-plane/src/static/index.html) now separates references from reply text and reads profile labels from the router. Standard [session events](../crates/nero-harness/src/session_log.rs) retain short labels across API restarts. The live Ollama test and isolated failure test passed on the same local build.

## [2026-12-29] console | Standalone preview

The [preview launcher](../scripts/console_preview.py) separates preview history and scheduled work from the existing stack. The [dashboard](../crates/nero-control-plane/src/static/index.html) hides virtual, invalid and stale GPU readings. See [handover](../HANDOVER.md) for scope and lifecycle.

## [2026-12-29] console | Chat library

The [console](../crates/nero-control-plane/src/static/index.html) supports title filtering, opening branches and compacting a copy. The [UI tests](../tests/test_console_ui.py) cover pagination, a cancelled compaction, local export and errors. The [restart test](../tests/test_console_restart.py) compares the stored parent and child in PostgreSQL.

## [2026-12-29] ship | Promoted New Chat-First Console to Primary `nero-apid` (`:8000`) & Fixed CI/UI Polish
- Integrated Codex's 6 console commits (`0532526..4d9a793`) onto `main`, aligned `.github/workflows/ci.yml` (`NERO AI v1.0.0 — Mission Control`), widened Private Vault inputs to prevent placeholder clipping, exposed all 14 real built-in tools in Harness `Run a tool` (`mcp_call`, `workspace_list`, `workspace_read` + templates), and defaulted `scripts/console_preview.py` to `localhost/nero-os:1.0.0` (`NERO_PREVIEW_IMAGE` override).
- Rebuilt `localhost/nero-os:1.0.0` (`cargo build --locked`), promoted onto primary `nero-apid` (`:8000`, `NO_DXG` via `nero-gpu-managerd`), stopped duplicate preview containers (`:8791`/`:8792`) to reclaim ~2.5 GiB host RAM, and verified all Rust, OPA 18/18, Playwright UI, pytest, and live soak checks.

## [2026-12-29] harden | Atomic Vault Burn, Persist-First PG19 Write-Through, Dataflow/Auth Hardening & Strict Preview Validation
- **Atomic Private Vault Burn (`index.html` + Playwright `test_vault_burn_cancels_inflight_response`):** Per-vault monotonic `vaultEpoch` + `AbortController` aborts in-flight `/api/v1/chat` requests and discards late payloads before touching history or DOM.
- **True Persist-First (Write-Through) + Per-Session Locks + `Idempotency-Key` (`session_log.rs`, `goal_loop.rs`, `scheduler.rs`, `nero-memory`, `nero-control-plane/src/lib.rs`):** Replaced compensating RAM rollback with non-mutating `prepare_*` -> PG 19.0 commit -> `commit` under per-session / memory async locks across `create_mission`, `create_session`, `fork_session`, `compact_session`, `chat` (non-stream & stream), `start_goal`, `create_schedule`, and `ingest_memory` (zero dirty reads, zero concurrent clobber, bounded `Idempotency-Key` deduplication on `2xx`).
- **Trust & Dataflow Hardening (`nero-tool-gateway`, `agent_loop.rs`, `mcp_bridge.rs`, `tools.rs`, `nero-apid`):** `verify_admin_headers` now fails closed (`false`) when unset; daemons auto-generate an ephemeral admin token in dev; `operator_signoff: true` requires admin auth (`401` anonymous); parallel fan-out serializes egress / mixed private+taint rounds; `web_fetch` disables 302 redirects and enforces `ToolGateway` host allowlist on the first egress call when private context is present; session taint persists across turns and compactions.
- **Strict Preview Reuse Validation (`scripts/console_preview.py` + `tests/test_console_preview.py`):** Validates `v2` hardening, inspects live Podman `Internal` network state, fails closed when `--allow-models` disagrees with an existing pod, and never reports `"sandboxed"` when egress exists.

## [2026-12-29] harden | Non-Loopback Guard, DNS/Body/Symlink Hardening, Full First-Egress, Fingerprinted Idempotency & Atomic Workers (`v1.0.2`)
- **Non-Loopback Bind & Production Secret Guard (`nero-apid.rs`, `nero-tool-gatewayd.rs`, `podman-compose.yml`):** Refuses non-loopback bind without explicit `NERO_ALLOW_NON_LOOPBACK=1`; rejects default `nero-podman-admin-dev` when `NERO_ENV=production`.
- **Anti-Spoof Dispatch + Stateful Direct Execute + Full First-Egress (`lib.rs`, `mcp_bridge.rs`, `tools.rs`, `egress.rs`):** Non-admin `/tools/dispatch` strips `allowed_tools`, clamps autonomy `<= L3`, and locks `sandbox`; `/tools/execute` tracks cross-call `(tainted, read_private_data)` per `session_id`; first-egress allowlist covers `web_fetch`, `web_search` (no public Wikipedia fallback with private context), and external `mcp_call` / `mcp_list_tools`; `web_fetch` validates DNS-resolved IPs (anti-DNS-rebinding) and caps streaming body reads at `256 KiB`; `safe_join_jailed` canonicalizes paths to block symlink escapes.
- **Fingerprinted TTL Idempotency, Atomic Cron Claim & Cancellable Workers (`lib.rs`, `scheduler.rs`):** `Idempotency-Key` scoped by `(principal, route, key)` with 15-min TTL and SHA-256 payload fingerprint (`409` mismatch); `claim_due_jobs_at` claims due cron jobs atomically under one write lock; duplicate mission `execute` returns `409`; `pause`/`cancel`/`kill-switch` abort active worker handles; eliminated remaining silent PG writes & logged hydration errors.
- **Launcher Hardening & Verified `v1.0.2` Release (`start-nero.ps1`, `stop-nero.ps1`):** Moved PID manifest to `%USERPROFILE%\.nero\launcher-pids.json` with fail-closed `CreationDate` + `cmd_marker` verification; published `v1.0.2` with verified Linux x86_64 binaries, Cargo metadata SBOM, provenance JSON, and `SHA256SUMS.txt`.

## [2026-12-29] release | v1.0.3 — DNS IP Pinning, Valkey Durable Idempotency, PG Atomic Cron Claim, Anti-Laundering Dataflow, Operator-Auth Guard & CI-Attested Release
- **DNS IP Pinning (`tools.rs`):** `exec_web_fetch` now pins `reqwest::Client` directly to validated `SocketAddr`s via `resolve_to_addrs` (eliminating DNS-rebinding TOCTOU).
- **Durable Idempotency & Cron Claim (`valkey.rs`, `pg_store.rs`, `lib.rs`):** `Idempotency-Key` writes/reads through Valkey 9 (`SET ... EX 900`, surviving restarts); cron ticks execute an atomic conditional `UPDATE tasks.scheduled_jobs` in PG 19.0 so restarts/replicas cannot double-fire within a UTC minute; per-mission async mutex prevents concurrent `execute` races (`tokio::join!` tested).
- **Anti-Laundering Dataflow & Non-Loopback Auth Guard (`lib.rs`, `nero-apid.rs`, `nero-tool-gatewayd.rs`):** Monotonic `direct:global` watermark prevents `session_id` rotation, `Detached` laundering, or unauthenticated `/tools/dispatch` taint resets; optional `NERO_REQUIRE_OPERATOR_AUTH=1` middleware (mandatory on non-loopback `production` binds unless `NERO_TRUSTED_LOOPBACK_PROXY=1`).
- **Version Sync `1.0.3`, `--locked` CI, `cargo-llvm-cov` & OIDC Attested `release.yml`:** Synchronized version `1.0.3` across workspace crates, UI, site, and compose; enforced `--locked` + `cargo-llvm-cov` coverage in CI; added `.github/workflows/release.yml` with `actions/attest-build-provenance@v2` cryptographic Sigstore OIDC attestations.

## [2026-12-30] Console recovery after v1.0.3

[Handover](../HANDOVER.md) records the release evidence. Chromium reproduced a dead file entry and lost draft on incomplete SSE. Seven [browser tests](../tests/test_console_ui.py) passed locally with simulated APIs or a file, including an accelerated timeout and retry key rotation. Rebuild and verify against a disposable backend before promotion.

## [2026-12-30] Packaged session retry

[Restart test](../tests/test_console_restart.py) passed with packaged d09a4f4, PostgreSQL 19 and a simulated model. Losing the first committed create response and retrying yielded the same ID and one row. The subsequent restart recovered the chat. Stream execution remains separate from creation deduplication.

## [2026-12-30] Local agent inbox and private chat modes

[Setup and limits](../docs/hub-console.md). Tested recipient selection, deduplication, ACK, literal rendering, isolation and refusal of unauthorized requests with a disposable Hub. Native runner invocation used a fixture. The two private modes now use separate full-width chat layouts and disable tools. No container was promoted.

## [2026-12-30] Private mode shortcuts

Top-bar shortcuts now open Hidden and Detached directly. Browser checks passed at 320, 390, 540 and 934 pixels on the updated local API. The previous container remains stopped as a rollback option. The Hub mailbox still requires the personal [launcher](../docs/hub-console.md).

## [2026-12-31] Agent workspace and chat controls

The [Hub console](../docs/hub-console.md) now supports shared-ticket groups and directed acknowledgement counts. Chat returns through the N home icon. Private explanations appear on hover, focus or tap. Local verification covered five viewport widths and an isolated Hub database.

## [2027-01-01] Local service startup

The [personal console](../docs/hub-console.md) starts installed NERO services from the header and shows individual results. It remains reachable while the API is stopped. On Windows the model service binds before the reverse tunnel. Local verification covered both model endpoints from inside the API container.

## [2027-01-01] NA-VOICE-RAM

Windows launcher enables isolated Qwen speech synthesis. One worker per request, 180 s timeout, busy replies 429, no prompt on the command line. Cold start on each call trades latency for RAM. Local synthetic check produced a 2.32 s WAV at 24 kHz in 24 s, concurrent health OK and second call 429. Idle service ~64 MiB versus ~4.5 GiB before. Run tests/test_voice_memory.py in the Voice environment. Restart Voice without NERO_TTS_ISOLATED for resident mode. Ollama answered the arithmetic probe. Basalt general still returned 503 at peak RAM despite a successful models listing.

## [2027-01-01] NA-PRIVATE-PLAN

[Protected advice](../docs/private-plans.md) and device-only JSON checks available in Agents. Formatted lists, titles, code and copy controls in all three chat modes. Nine console tests including Chromium + disposable Hub and three integrity checks passed. Live local UI and health verified. Template advice only, no automatic code execution or access to user files outside the isolated picker.

## [2027-01-01] NA-CLEAN and NA-REPLY

Running local API image localhost/nero-os:final-only with [simplified Agents tabs](../docs/private-plans.md), native tables in replies, private response details collapsed and a shared short-answer instruction in the stable prompt. Previous clean-chat API retained as nero-apid-before-final. NA-FINAL-ONLY rejects missing final content instead of returning provider reasoning. Verified on the local detached endpoint with synthetic arithmetic, HTTP 502 at one token and 200 with only 11 at the normal limit. Start All reported 19 ready services. Reload old tabs only after saving any needed volatile conversation. Synthetic Chromium tests verified Ghost and Blackbox tables, escaped HTML, lists, titles, mobile layout and local Hub advice. Local database connectivity and audit chain passed after restart. Prompt instructions cannot ensure accuracy.

## [2027-01-01] feature | Sentinel reads registered databases
- **Inventory:** the three invented databases are gone. Targets are registered with the admin token, stored in `sentinel.targets` and checked on a schedule. Design and limits: [ADR-0029](../docs/adr/0029-sentinel-real-inventory-and-read-only-collector.md).
- **SQL guard:** quoted function names, PostgreSQL escape strings, Oracle `q` quotes, nested comments and `WITH ... INTO` are now read the way the servers read them.
- **AWR pack:** the query joined two different statistic identifiers. It now works per instance, skips intervals with a restart, includes DB time, and is marked as needing the Oracle Diagnostics Pack. Run on Oracle Free.

## [2027-01-01] feature | Sentinel alerts, Telegram and daily report
- **Alerts:** findings and log signatures open one alert each, kept in `sentinel.alerts` (migration 009). Check alerts close on their own, log alerts by hand. Design and limits: [ADR-0030](../docs/adr/0030-sentinel-alerts-telegram-and-daily-report.md).
- **Messages:** critical alerts go to Telegram, warnings to the daily report. Setup: [runbook](../docs/runbooks/receive-alerts-on-telegram.md).
- **Changed:** `POST /api/v1/sentinel/watch-log` needs the admin token. A session counts as blocked after 30 s.

## [2027-01-01] feature | Sentinel finds databases on allowed addresses
- **Search:** PostgreSQL, Oracle and Valkey are recognised without signing in, only on the addresses set on the server. SSH is optional and needs known host keys. Design and limits: [ADR-0031](../docs/adr/0031-sentinel-discovery-on-allowed-addresses.md). Setup: [runbook](../docs/runbooks/find-databases.md).

## [2027-01-01] feature | Sentinel reads Oracle databases
- **Collector:** Oracle targets are checked by `nero-oracle-collector`, a separate program built on Oracle's own Rust driver. Locks, idle transactions, space, recovery area, ASM, archiving, Data Guard, statistics, literals, waits and memory. No view of the Diagnostics or Tuning Pack is read. Design and limits: [ADR-0032](../docs/adr/0032-sentinel-oracle-collector-in-its-own-process.md). Setup: [runbook](../docs/runbooks/register-an-oracle-database.md).
- **Changed:** checks that make no sense for an engine are no longer listed as not measured.

## [2027-01-01] feature | Sentinel reads Checkmk and Enterprise Manager
- **Systems:** current problems of Checkmk (REST API, Livestatus or a single agent) and Oracle Enterprise Manager become alerts. Read only. Stored in `sentinel.monitors` (migration 010). Design and limits: [ADR-0033](../docs/adr/0033-sentinel-reads-checkmk-and-enterprise-manager.md). Setup: [runbook](../docs/runbooks/read-checkmk-or-enterprise-manager.md).
- **CI:** migrations from 010 on are applied too.

## [2027-01-01] feature | A copy of main at every push
- **CI:** `.github/workflows/main-copies.yml` makes a branch `main.bkp_DATE_TIME` at each push to main and removes it a week after a newer one. How to go back to a copy is at the top of the file.

## [2027-01-01] feature | Sentinel explains alerts, chat asks before it changes
- **Diagnosis:** the check is repeated, facts are listed, and the model explains them. It cannot overrule a measurement and runs nothing. 18 repair notes with their sources, searched by code, words and meaning. Tables in migration 011. Design and limits: [ADR-0034](../docs/adr/0034-sentinel-diagnosis-notes-and-approvals.md). Use: [runbook](../docs/runbooks/diagnose-an-alert.md).
- **Chat:** five tools read databases, alerts and notes. One asks for a change, which runs once after the operator's yes.
- **Roadmap:** [rewritten](../docs/roadmap.md) to say what is true now.

## [2027-01-01] feature | Work and personal memory
- **Choice:** all, only work or only personal, above the chat. It decides what is read and where new things are saved. A new Memory page sorts what has no area. Migration 013, to apply together with this version. Design and limits: [ADR-0036](../docs/adr/0036-work-and-personal-memory.md).
- **Repaired:** only the oldest 500 memories were loaded, replaced memories came back after a restart, each chat hid the previous one, and memories written by tools were lost at restart.

## [2027-01-01] feature | The operator's scripts and procedures can be searched
- **Library:** folders of `.sql`, `.md` and `.txt` files are read, cut at headings and statements, and searched by meaning and words. Each script says whether it only reads and whether it needs a paid Oracle option. Nothing is run. Qdrant gets a copy. Design and limits: [ADR-0035](../docs/adr/0035-library-of-scripts-and-procedures.md). Setup: [runbook](../docs/runbooks/add-scripts-and-procedures.md).

## [2027-01-01] ship | Links between documents, runnable scripts and the Knowledge page (ADR-0037)
- Migration 014: `knowledge.links` and `knowledge.script_runs`, both under row security by area. Repair notes stored before migration 013 get the area work.
- Scripts that only read run with bound values on PostgreSQL and Oracle. Those that change something wait for approval and use a separate account.
- The Knowledge page shows folders, one document with its links, and the cloud. Search adds linked documents.
- The SQL guard now also refuses `pg_stat_statements_reset`, `pg_prewarm`, `pg_buffercache_evict` and functions that start or stop backups, log or restore statistics.

## [2027-01-01] feature | Charts of every database
- **Console:** under each database, *Over time* shows nine measures and whether it could be reached, for 24 hours, 7 or 30 days. **Grafana:** two dashboards, in English and Italian. Design: [ADR-0038](../docs/adr/0038-charts-from-stored-readings.md).
- **Repaired:** the GPU reported a temperature and a power before it was ever read.

## [2027-01-01] repair | Read Proxmox
- One read-only request lists nodes, virtual machines and containers. It now accepts the certificate Proxmox signs itself, never sends the key in clear, and shows nothing where nothing was measured. How: [runbook](../docs/runbooks/read-proxmox.md).
- The Compose file can now give secrets and certificates to Sentinel. The system map no longer calls parts healthy that nobody checked.

## [2027-01-01] repair | Example names for the local addresses
- The local addresses end in `nero.localhost`, which browsers open without a hosts file. `NERO_LOCAL_DOMAIN` sets another name for the program, the proxy and the hosts script, now `setup-local-hosts.ps1`. Only that name is accepted as the origin of MCP requests.

## [2027-01-01] repair | The agent's turn
- **Memory:** what NERO answers is no longer kept with the operator's own trust, and an answer written after reading outside text is not kept. An earlier chat that had read outside text counts as outside text when a search brings it back. NERO's own tools cannot be called through its MCP server to skip the checks of the chat.
- **Answers:** the last round asks for an answer, without tools, and is never empty. A call with unreadable arguments goes back to the model and does not run. A tool result over 24,000 characters is cut, and says so.
- **Goals:** a step that the model did not answer is recorded as not done. It was recorded as done.

## [2027-01-01] merge | Local console united with main
- **What:** the eight local commits made after `v1.0.3` (Hub companion, Agents, protected advice, service start, isolated voice, final answers only) and everything `main` received meanwhile are one tree. The state is described at the top of the [handover](../HANDOVER.md).
- **Chosen where both had changed the same lines:** reasoning never becomes the reply. A first round without an answer is an error; after tool steps the reply says that no answer came and the steps stay visible. A new chat keeps one key per draft, and changing profile or memory area makes a new one. The Hub launcher reads `NERO_HUB_DB`.
- **Fixed:** the workspace test still expected bold text where the local branch had begun to draw a title. The guide to protected advice is now in English.
- **Not tried:** a real Hub database, the Windows launchers and real speech synthesis after the union.

## [2027-01-02] fix | Knowledge isolation and Hub launcher compatibility

The [console test](../tests/test_console_ui.py) reproduced a delayed personal document appearing in Work. It now checks both a document and a search with the same query across areas. Chromium passed 14 console tests. The [Hub suite](../tests/test_hub_console.py) passed 9 tests including the native binary on a disposable mailbox. Windows path checks stopped before process startup and covered legacy lookup, environment override, explicit override and missing file. No database upgrade, service replacement or real agent dispatch.

## [2027-01-02] release | v1.1.0 Audit Fixes, Rehearsed PG19 Migrations (008..014) & Unified Rollout Prep

- **Audit Fixes:** Normalized `\r\n` -> `\n` in `crates/nero-sentinel/src/notes.rs` (`Note::parse` + unit test `parses_crlf_notes_identically_to_lf`) fixing a silent Windows-checkout failure where all 18 built-in DBA repair notes failed to parse on CRLF; added `SET LOCAL app.allowed_areas = 'work,personal,unsorted'` before chunk backfill in `database/migrations/013_memory_areas.sql` for non-superuser owner safety; added `NERO_HUB_DIR` + `C:\AI\agent-hub` fallback in `scripts/start-hub.ps1`; synchronized all 13 workspace crates, 7 binaries, compose/quadlet manifests, UI, site, scripts, and CI checks to **`1.1.0`**.
- **Verified Suite:** Rust `162 passed, 0 failed, 13 ignored` (`--locked`, `fmt`, `clippy -D warnings`), OPA `18/18`, Chromium UI + native Hub binary `23/23`, Python integrity/SDK/preview `8/8` + `ruff`, Voice isolated memory `1/1`, packaged PG19 `test_console_restart.py` (`36.96s`) on `localhost/nero-os:1.1.0`, and full UTF-8 backup + `pg_restore` + migrations `008..014` + `nero_runtime` `FORCE RLS` rehearsal (`0` errors, all live rows preserved).
