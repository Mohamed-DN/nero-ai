# 15 — NERO AI v5.0: Autonomous Sentinel, WASI-Hardened Runbooks & Fleet Intelligence OS

**Status:** Implemented (v0.5.0 Rust-First Core + `crates/nero-sentinel` + Mission Control v5.0)
**Date:** 2026-12-25
**Synthesized From:**
- Cross-branch architectural audit of `Mohamed-DN/DB-AI` (`origin/DN` + async/bulk optimization branches)
- Leading 2025–2026 open-source Rust Agent OS, Time-Series, WASM Sandbox, and AI-DBA projects:
  - **`RightNow-AI/openfang`** (Rust Agent OS: Dual-Metered WASM Sandboxes, Ed25519 Signed Manifests, Secret Zeroization, Merkle Audit, Autonomous "Hands")
  - **`fingersnail/AgentOS` & `smartcomputer-ai/agent-os`** (Explicit Effects / Zero Ambient I/O, Deterministic Replay-Identical State, Identity-vs-Sandbox Decoupling)
  - **`crystaldba/postgres-mcp` & `isdaniel/pgtuner_mcp`** (HypoPG Hypothetical Index Simulation, `EXPLAIN (FORMAT JSON)` Cost Deltas, Structured `pgtuner://` MCP Diagnostic Resources)
  - **`grafana/augurs`** (Pure-Rust Low-Latency ETS / MSTL / MAD Outlier / Online Changepoint Forecasting)
  - **`sqlparser-rs` + WASI Preview 2 (`wasmtime`)** (AST-Level Read-Only SQL Guards + Zero-Ambient-Authority Component Model Sandboxes)
  - **`lymvista/DeskDive`** (Sub-6ms Shared-Memory Native Rust Computer-Use + Instant Physical Human Takeover Guard)
  - **`MemTensor/MemOS` & `lsdefine/GenericAgent`** (Active Skill Crystallization from Verified Remediation Trajectories)
- Native Synergy with Mohamed's Public NERO Ecosystem: `NeroFs`, `neronet-proxy`, `PG-DN_scripts`, `dba_oracle_lab`, `Sovereign-Homelab`.

---

## 1. Architectural Synthesis: What We Stole, What We Upgraded, What We Rejected

| Origin | Adopted Innovation | NERO AI v5.0 Rust-First Upgrade | Rejected Anti-Pattern (Why Fixed) |
|---|---|---|---|
| **`DB-AI` (`origin/DN`)** | **Sentinel Predictive Engine** (`Predictor` → `Verifier` → `AutoFixer`) | Pure-Rust sub-millisecond **Holt Linear Trend + MAD Outlier + CUSUM Changepoint Forecaster** (`crates/nero-sentinel/src/forecaster.rs`) | Dropped heavy Python `Prophet`/`Statsmodels`/`Pandas` polling loop |
| **`DB-AI` (`origin/DN`)** | **The Watcher** — 100-line sliding-window log forensics ring buffer | Pure-Rust zero-copy **`VecDeque<String>` Log Forensics Engine** (`src/watcher.rs`) with burst deduplication & structured RAG bundles | Replaced per-container Python threads + `MongoProxy` subprocesses |
| **`DB-AI` (`origin/DN`)** | **RALPH Loop** (`past_attempts`, `next_state_hint`, confidence gate) & **Code-as-Data** | **Hardened RALPH Engine** (`src/ralph.rs`) wired to SHA-256 hash-pinned runbooks, WASI fuel budgets, MAST anti-loop guard & OPA v1 | **Strictly banned `exec(script["code"], globals())`** RCE vulnerability |
| **`DB-AI` (`origin/DN`)** | **JSON-Native Oracle RAC/CDB/PDB Lock Tree & AWR `LAG()` Delta SQL** | Sanitized, OPSEC-clean **Zero-Roundtrip JSON Diagnostic Packs** (`src/sql_packs.rs`) for PostgreSQL 18 + Oracle 19c/23ai | Purged hardcoded credentials, `.env` tracking, and regex-only SQL filters |
| **`DB-AI` (`origin/DN`)** | **Scout + DailyAudit 5-Pillar Compliance + High-Density 4,000+ Fleet A–Z UI + `Cmd+K` Palette + Chaos Simulator** | **Pure-Rust Gateway-Enforced Fleet Registry** (`src/fleet.rs`) with O(1) A–Z Name/Host buckets, 5-pillar scorer, **Sandbox-Only Fail-Closed Chaos Injector**, and **`Cmd+K` Mission Control v5.0** | Eliminated 5-database sprawl (MongoDB + PG + Qdrant + Redis + VM); unified onto **PostgreSQL 18 + Valkey 9** |
| **`DB-AI` (unmerged perf branches)** | Async parallel collector I/O & batched bulk writes | Native Tokio bounded concurrency + PG18 `COPY`/batch upserts | Avoided sequential host-by-host polling |
| **`crystaldba/postgres-mcp` & `pgtuner_mcp`** | **HypoPG Hypothetical Index Simulation** & structured diagnostic resources | **`HypoPgAdvisor`** (`src/hypopg.rs`) validating `EXPLAIN` cost reduction (≥30%), index redundancy & bloat before emitting any DDL | Never guesses `CREATE INDEX` from LLM intuition alone |
| **`OpenFang` & `WASI P2`** | **Dual-Metered WASM Sandboxes** (fuel + epoch) + **Ed25519/SHA-256 Signed Manifests** | Cryptographic hash-pinning on all Code-as-Data runbooks + explicit fuel/timeout limits + zero ambient authority | Never grants raw host shell or ambient env secrets to dynamic scripts |
| **`sqlparser-rs` Pattern** | **Lexical/AST Read-Only SQL Guard** | **`SqlSafetyGuard`** (`src/sql_guard.rs`) parsing comments, dollar-quotes (`$$`), stacked statements, data-modifying CTEs (`WITH ... DELETE`), and dangerous server functions (`COPY TO PROGRAM`, `pg_read_file`, `DBMS_SCHEDULER`) | Never relies on naive substring/regex SQL whitelists |
| **`DeskDive` & `MemOS`** | Native sub-6ms Computer-Use Takeover Guard & **Active Skill Crystallization** | Verified successful RALPH recoveries automatically crystallize into signed, parameterized **Skill Factory** candidates | Never runs unverified trajectories into production skills |

---

## 2. Master Architecture v5.0 (11-Crate Pure-Rust Core OS)

```mermaid
flowchart TB
    subgraph Operator["Operator Surfaces"]
        UI["Mission Control v5.0<br/>Cmd+K Palette · A-Z Fleet · Sentinel · GPU"]
        CLI["nero Static Rust CLI"]
        VOICE["NERO Voice (LiveKit + Qwen3-TTS)"]
        DESK["Native Computer-Use<br/>Physical Takeover Guard"]
    end

    subgraph ControlPlane["NERO Control Plane — 100% Rust (nero-apid :8000)"]
        API["Axum 0.8 REST + SSE + W3C traceparent + /metrics"]
        COG["nero-cognitive<br/>World Model · Goals · Reflex · Spawner · MAST"]
        MEM["nero-memory<br/>10D Bi-Temporal · HippoRAG 2 PPR · Obs Masking · Claim-Check"]
        EVO["nero-evolution<br/>11-Stage RSI · AZR Self-Play · Dreaming · Skill Crystallization"]
    end

    subgraph Sentinel["nero-sentinel — Autonomous DBA & Infra Intelligence (NEW 11th Crate)"]
        FORE["Statistical Forecaster<br/>Holt Trend · MAD Outliers · CUSUM Changepoints"]
        WATCH["The Watcher<br/>100-Line Sliding-Window Log Forensics"]
        SQLG["SQL Lexical/AST Guard<br/>Zero Stacked SQL · Zero Writable CTE · Zero Server RCE"]
        HYPO["HypoPG Cost Advisor<br/>EXPLAIN Delta · Redundancy & Bloat Filter"]
        RALPH["Hardened RALPH Engine<br/>Hash-Pinned Code-as-Data · Fuel Budget · Confidence ≥ 0.90"]
        FLEET["High-Density Fleet & Chaos<br/>4,000+ A-Z Index · 5-Pillar Audit · Sandbox-Only Chaos"]
    end

    subgraph SecurityPlane["Zero-Trust Governance & Inference Daemons (Rust)"]
        TGW["nero-tool-gatewayd :8092<br/>OPA v1 · Valkey 9 RESP · MCP 2026-07-28 · CaMeL · Anti-SSRF"]
        WASI["WASI P2 / Proxmox Sandbox<br/>Dual-Metered Fuel + Epoch · Zero Credentials"]
        GPU["nero-gpu-managerd :8091<br/>RTX 5070 Ti 16 GB TTL Lease FSM · Prefix Affinity"]
        RTR["nero-model-routerd :8090<br/>Circuit Breakers · Uncensored/Unbound · Exact Cache"]
    end

    subgraph DataCore["Consolidated Sovereign Data & Mesh Layer"]
        PG["PostgreSQL 18 + pgvector + Apache AGE<br/>FORCE RLS · CMDB · Memory · Signed Runbooks · Audit Chain"]
        VK["Valkey 9 (Zero Redis)<br/>HEXPIRE Grants · HDEL Revocation · Edge Event Streams"]
        MESH["NeroNet Overlay Mesh + NeroFs WAL Blobs<br/>Optional VictoriaMetrics TSDB"]
    end

    Operator --> API
    API --> COG & MEM & EVO & Sentinel
    Sentinel --> TGW
    COG --> TGW
    TGW --> WASI
    API --> RTR --> GPU
    TGW --> VK
    API --> PG
    FLEET -.-> MESH
```

---

## 3. Seven Signature Innovations of NERO AI v5.0

### 3.1 Sub-Millisecond Pure-Rust Sentinel Forecasting (Replacing Heavy Python ML Containers)
Rather than dedicating hundreds of megabytes of RAM to Python Prophet/Pandas workers just to detect a climbing tablespace or memory leak, **`nero-sentinel::forecaster`** runs three complementary statistical detectors natively in Rust in microseconds:
1. **Holt's Double Exponential Smoothing** (level + trend) forecasting horizon breaches (`horizon_minutes`, `predicted_value`, `trend_direction`).
2. **Median Absolute Deviation (MAD) Modified Z-Score** (`|0.6745 * (x - median) / MAD|`) resilient to extreme single-point spikes that distort standard mean/stddev detectors.
3. **One-Sided Upper CUSUM Online Changepoint Detection** catching subtle structural regime shifts (e.g., gradual connection-pool leak or autovacuum regression) hours before static thresholds trip.

### 3.2 Sliding-Window Log Forensics ("The Watcher")
Each monitored database or infrastructure service gets an isolated bounded ring buffer (`VecDeque<String>`, default 100 lines). The moment a critical signature (`ORA-\d+`, `TNS-\d+`, `FATAL`, `PANIC`, `deadlock detected`, `out of memory`, `corrupt`, `checksum failure`, `replication slot`) streams by, NERO emits a structured **`ForensicIncident`** capturing the exact preceding 100 lines of causal context, deduplicated within a configurable suppression window and routed directly into `nero-memory` HippoRAG 2 + `RALPH` diagnosis.

### 3.3 Hardened RALPH Loop + Cryptographically Pinned Code-as-Data
We keep the elegance of DB-AI's **RALPH** (*Stateless Iterative Remediation*: explicit `past_attempts`, `next_state_hint`, confidence-gated auto-remediation, and DB-stored versioned runbooks) while completely eliminating its security risks:
- **Zero `exec()` / `eval()`:** Every runbook in the `SignedRunbookRegistry` is pinned by its canonical **SHA-256 digest** (upgradable to Ed25519 signatures) and executes ONLY inside a fuel-metered **WASI P2 Component** or isolated Proxmox sandbox with zero ambient credentials.
- **Deterministic Anti-Loop:** Any `(runbook_name, target)` combination present in `past_attempts` is deterministically blocked before LLM execution can repeat a failed remediation.
- **Confidence + Risk Gate:** Any `RiskClass::R3` or higher remediation with `confidence_score < 0.90` automatically downgrades from `ExecuteRunbook` to `EscalateHuman`. `RiskClass::R5` (governance/secrets/prod destructive) is ALWAYS denied for autonomous execution.
- **Active Skill Crystallization:** Verified successful multi-step recoveries emit a structured `CrystallizedSkillCandidate` for `nero-evolution::SkillFactory`.

### 3.4 Multi-Dialect Lexical/AST Read-Only SQL Safety Guard
Before ANY agent or MCP tool executes diagnostic SQL against PostgreSQL 18 or Oracle, **`nero-sentinel::sql_guard`** strips `--` line comments, `/* ... */` block comments (nested ones are refused, because PostgreSQL and Oracle read them differently), and string/dollar-quoted literals (`'...'`, `$$...$$`) to inspect the true executable token stream:
- Rejects stacked multi-statements (`SELECT 1; DROP TABLE ...`)
- Rejects writable CTEs (`WITH d AS (DELETE FROM ... RETURNING *) SELECT * FROM d`)
- Rejects `SELECT ... INTO` table creation and `FOR UPDATE` row locking
- Blocks server-side RCE & file-read vectors (`COPY ... TO PROGRAM`, `pg_read_file`, `pg_ls_dir`, `lo_import`, `DBMS_SCHEDULER`, `UTL_FILE`, `ALTER SYSTEM`, `GRANT`, `TRUNCATE`, `DROP`, `DELETE`, `UPDATE`, `INSERT`)
- Permits strictly read-only `SELECT` / `WITH ... SELECT` / `EXPLAIN` (non-`ANALYZE` when read-only) / `SHOW`, plus an explicit `HypoPgSimulation` mode strictly allowing `hypopg_create_index` / `hypopg_reset` in read-only sandbox sessions.

### 3.5 HypoPG Hypothetical Index Cost Advisor
Inspired by `crystaldba/postgres-mcp` and `isdaniel/pgtuner_mcp`, NERO never guesses database indexes from LLM heuristics alone. `HypoPgAdvisor` evaluates baseline vs. hypothetical `EXPLAIN` total costs, enforces a minimum net cost-reduction threshold (default ≥ 30%), checks for redundant left-prefix overlap against existing indexes, and flags write-amplification / table bloat risks before generating a reversible `CREATE INDEX CONCURRENTLY` recommendation.

### 3.6 High-Density Fleet Registry, 5-Pillar Compliance & Sandbox-Only Chaos
- **High-Density O(1) A–Z Fleet Index:** Scales cleanly to 4,000+ databases with instant A–Z bucketing by **Name** or **Host**, substring filtering, and **Gateway-grouped online/offline rollups**.
- **5-Pillar Compliance Auditor:** Scores every target across **Census** (gateway + owner metadata), **Performance** (version/AWR/plan stability), **Capacity** (tablespace/storage thresholds), **Replication** (PG streaming / Oracle DataGuard / GoldenGate lag), and **Best Practices** (large unpartitioned tables, stale stats, bind-variable pressure).
- **Fail-Closed Sandbox Chaos Injector:** Tests Sentinel & Watcher end-to-end with controlled CPU spike, lock contention, or connection flood scenarios — **hard-rejecting** any target whose `environment != "sandbox"`!

### 3.6.1 Inventory & Collector
The registry starts empty and holds only databases registered by the operator; `nero-sentinel::collector` reads the PostgreSQL ones and starts `nero-oracle-collector` for the Oracle ones ([ADR-0032](../adr/0032-sentinel-oracle-collector-in-its-own-process.md)). A value that was not measured is reported as not measured. See [ADR-0029](../adr/0029-sentinel-real-inventory-and-read-only-collector.md) and the [runbook](../runbooks/register-a-database.md). Findings become alerts, with Telegram messages and a daily report: [ADR-0030](../adr/0030-sentinel-alerts-telegram-and-daily-report.md). Unregistered databases are searched only on allowed addresses: [ADR-0031](../adr/0031-sentinel-discovery-on-allowed-addresses.md). Problems found by Checkmk and Oracle Enterprise Manager are read too: [ADR-0033](../adr/0033-sentinel-reads-checkmk-and-enterprise-manager.md). Diagnosis of an alert, repair notes and changes asked for in chat: [ADR-0034](../adr/0034-sentinel-diagnosis-notes-and-approvals.md).

### 3.7 Ecosystem Interoperability (NeroFs, NeroNet, Sovereign Homelab)
- **`NeroFs`:** Future drop-in backend for `nero-memory::artifacts::ClaimCheckStore` (WAL-backed content-addressed storage for large AWR/forensic dumps).
- **`neronet-proxy`:** Private WireGuard/overlay mesh bridging remote Proxmox/homelab DB gateways without opening public database ports.
- **`PG-DN_scripts` & `dba_oracle_lab`:** Curated seed packs for `nero-sentinel::sql_packs` and safe lab validation targets.
