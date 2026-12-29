# ADR-0026: NERO AI v6.0 — Blackwell Basalt STQ Primary + Ollama Failover, Pure-Rust Autonomous Harness, Lifecycle Hooks & Local Voice

- **Status:** Accepted
- **Date:** 2026-12-29
- **Extends:** [ADR-0006](0006-single-resident-gpu-model-and-batch-swap.md), [ADR-0008](0008-model-independent-security-and-uncensored-support.md), [ADR-0012](0012-mcp-gateway-streamable-http-two-hop-auth.md), [ADR-0024](0024-rust-model-router-observation-masking-and-live-e2e.md), [ADR-0025](0025-v5-sentinel-engine-wasm-sandbox-and-ast-sql-guard.md)

## Context

To transform NERO AI from a validated control-plane architecture into a 24/7 high-throughput personal Autonomous Intelligence OS on a single **NVIDIA GeForce RTX 5070 Ti (16 GB VRAM, Blackwell `sm_120`)** paired with **Rootless Podman 6+** and **Proxmox VE**, four architectural upgrades were required:

1. **Blackwell-Native Inference with Single-GPU Swapping & Zero Single Point of Failure:**
   - Standard 4-bit GGUF quantization leaves Blackwell `sm_120` tensor bandwidth underutilized and cannot fit 30B–35B flagship models alongside long KV caches inside 16 GB VRAM without heavy CPU offloading.
   - **Basalt v0.12.0** supports native **STQ** (Sub-Tensor Quantization), **DFlash-2** speculative decoding, **dynamic vision** loading, and `version: 2` multi-model single-GPU eviction (`max-loaded-models: 1`, `vram-reserve-mib: 600`), allowing both **`Muse-Glimmer-1.5-30B-Unbound-STQ-2.50bpw-Attn3.00.basalt`** (`coder` / NERO Engineer, 12.40 GB) and **`Qwen4-35B-A3B-Uncensored-STQ-3.000bpw-16GB.basalt`** (`general` / NERO Core, 11.40 GiB VRAM routed experts + SSD n-gram table) to serve seamlessly on a single RTX 5070 Ti.
   - However, NERO must remain resilient whenever Basalt is paused, upgrading, or swapping models, and must continue serving low-latency CPU/lightweight Reflex routing (`qwen3:4b`) and 1024-dim semantic embeddings (`bge-m3`).
2. **Best-of-Breed Autonomous Harness (`crates/nero-harness`, 12th Rust Crate):**
   - Modern agent failures stem from premature stopping on multi-step goals, unguarded tool execution, prompt-injected destructive SQL, secret leakage into tool outputs, and unrecoverable stalls.
   - Combining **Claude Code–grade deterministic Lifecycle Hooks** (`SessionStart`, `PreToolUse`, `PostToolUse`, `OnError`, `PreCompact`, `Stop`, `SubagentStop`), **Goose/OpenHands-grade Native MCP Tool-Calling Dispatch**, and a **non-stop checkpointed `/goal` loop** with an anti-premature-stop gate (`BlockStop` until every success criterion is verified) delivers maximum autonomy without sacrificing deterministic zero-trust governance.
3. **Full Local Open-Source Voice Pipeline (`services/nero-voice`):**
   - Provide an OpenAI-compatible speech sidecar combining **Faster Whisper** (multilingual STT with Silero VAD on CPU `int8` to avoid VRAM contention) and **Qwen3-TTS** (`Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice`) wired directly to `nero-apid`'s memory-augmented `/api/v1/chat` endpoint, with optional Basalt `POST /pause` / `POST /wake` VRAM handoff.
4. **Rootless Podman 6+ & Proxmox VE IaC:**
   - Package all 6 pure-Rust release binaries into a minimal non-root Debian Trixie OCI image (`localhost/nero-os:0.6.0`, ~134 MB) deployed across 7 Podman containers (`nero-postgres` PG18+pgvector, `nero-valkey` Valkey 9, `nero-opa` v1.23.3, `nero-gpu-managerd`, `nero-model-routerd`, `nero-tool-gatewayd`, `nero-apid`), complemented by Quadlet systemd units and Proxmox VE Cloud-Init + Ansible provisioning plus read-only PVE API v2 telemetry (`ProxmoxClient`).

## Decision

1. **Dual-Engine `ModelRouter` (Basalt Primary + Ollama Same-Request Circuit-Breaker Failover):**
   - When `NERO_BASALT_BASE_URL` is configured, `coder` routes primarily to Basalt (`Muse-Glimmer-1.5-30B-Unbound` STQ) and `general` routes primarily to Basalt (`Qwen4-35B-A3B-Uncensored` STQ).
   - If the primary Basalt endpoint is unreachable, paused, or returns 5xx, `ModelRouter` records the failure in its per-route circuit breaker and transparently fails over within the same request to `NERO_LLM_BASE_URL` (Ollama `qwen2.5-coder:14b` / `huihui_ai/qwen3-abliterated:14b`).
   - `reflex` (`qwen3:4b`) and `/v1/embeddings` (`bge-m3`, 1024-dim) route directly to Ollama to minimize GPU eviction thrashing.
2. **Add `crates/nero-harness` (12th Crate in Pure-Rust Workspace v0.6.0):**
   - `HookEngine`: Deterministic built-in hooks (`sql_ast_guard`, `governance_immutable_lock`, `secret_redactor`, `goal_completion_gate`) plus configurable HTTP webhooks across all 7 lifecycle phases.
   - `dispatch_tool_with_hooks`: Enforces `PreToolUse` → `ToolGateway` (Kill-Switch + OPA v1 + MCP SHA-256 Pinning + CaMeL) → `PostToolUse` secret redaction.
   - `GoalHarnessEngine`: Non-stop checkpointed `/goal` loop with HippoRAG 2 grounding, live `ModelRouter` reasoning, MAST anti-stall detection, and `Stop` hook anti-premature-stop verification.
   - Expose all Harness endpoints under `/api/v1/harness/*` and embed live Chat + `/goal` Harness + Hooks controls in Mission Control v6.0.
3. **Add `services/nero-voice` Sidecar (`Faster Whisper` + `Qwen3-TTS`) & Live GPU Telemetry (`GET /api/v1/gpu/hardware`):**
   - Expose `/health`, `/v1/audio/transcriptions`, `/v1/audio/speech`, and `/v1/voice/turn` on `:8093`, keeping STT on CPU `int8` by default so the RTX 5070 Ti remains dedicated to Basalt inference.
   - Expose parsed live `nvidia-smi` telemetry in `nero-gpu-manager` and `nero-apid`, plus read-only Proxmox VE API v2 status in `nero-sentinel`.

## Consequences

- **Positive:** Unlocks Blackwell-native 30B–35B uncensored/unbound inference on a single 16 GB RTX 5070 Ti with zero-downtime failover; eliminates premature stopping and unguarded tool dispatch via deterministic Rust lifecycle hooks; provides verifiable voice round-trips and 7-container rootless Podman reproducibility.
- **Trade-off:** Running a single 16 GB GPU requires disciplined VRAM handoff when switching between Basalt 30B/35B models, Ollama fallback models, and CUDA TTS; Basalt's `max-loaded-models: 1`, `POST /pause`, and NERO Voice's default CPU STT/TTS option make this handoff explicit and deterministic.
