# ADR-0021: Temporal Claim-Check Pattern, Activity Heartbeats & MAST Multi-Agent Guards

- **Status:** Accepted (v3.1)
- **Date:** 2026-12-25

## Context
Two empirical failure classes jeopardize long-horizon autonomous agent systems:
1. **Temporal Payload Limits & Event History Bloat:** Temporal enforces hard payload limits (**2 MB per payload**, **4 MB per gRPC request**). Passing large Git diffs, scraped documentation, compiled contexts, or raw compiler logs directly through Temporal workflow state or `temporalio-langgraph` activity boundaries triggers runtime failures and bloats `temporal_visibility`. Furthermore, multi-minute GPU inference or `cargo test` runs appear hung without explicit heartbeats.
2. **MAST Multi-Agent Failure Taxonomy (UC Berkeley, 2025/2026):** Analysis of 1,600+ multi-agent execution traces across popular frameworks revealed **41%–86.7% failure rates**, dominated by **Step Repetition (15.7%)**, **Reasoning-Action Mismatch (13.2%)**, **Termination Unawareness (12.4%)**, and **Self-Grading Verification (9.1%)**, exacerbated by coordination tax when unnecessary sub-agents are spawned.

## Decision
1. **Mandatory Temporal Claim-Check Pattern (`packages/nero_core/artifacts.py` + `execution.artifact_blobs`):**
   - Any payload exceeding **64 KiB** (and strictly before Temporal's 2 MiB ceiling) is offloaded to the content-addressed **Claim-Check Artifact Store** (local NVMe / Tier-2 SeaweedFS) indexed by SHA-256.
   - Temporal workflows and LangGraph state transitions pass only lightweight `ArtifactRef { uri, sha256, size_bytes, content_type }` pointers and verify SHA-256 integrity on dereference.
2. **Dual Heartbeat Discipline:**
   - All long-running GPU inference, Rust compilation, and browser automation steps execute exclusively inside Temporal **Activities** (preserving deterministic workflow replay) with mandatory `activity.beat()` + LangGraph node `heartbeat()` every ≤15 seconds, synchronized with Rust `nero-gpu-manager` **lease TTL heartbeats (`renew_lease`)**.
3. **Deterministic MAST Runtime Countermeasures (`MastRuntimeGuard` in `packages/nero_agents/spawner.py`):**
   - **Single-Agent-First Scaling Rule:** Reject speculative multi-agent spawning unless the task genuinely demands distinct toolsets, distinct isolation boundaries, or parallel independent research.
   - **Action-Hash Repetition Breaker:** Hash `(tool_name, canonical_args)` on every turn; 3 identical repetitions within a sliding window deterministically halt or escalate the run (`mast_step_repetition_detected`).
   - **Externalized Termination Verification:** Agents cannot self-certify completion on engineering/DBA missions; the workflow requires deterministic external exit checks (compiler exit code, `pytest`/`cargo test`, SQL assertion, or `NERO Guardian` sign-off).

## Consequences
- **Pros:** Eliminates Temporal history blowups, prevents silent GPU lease deadlocks on worker crashes, and directly targets the top 4 empirically measured multi-agent failure modes from MAST.
- **Cons:** Activities must dereference `ArtifactRef` pointers before reading large blobs; mitigated by a transparent helper in `nero_core.artifacts`.
