# ADR-0013: 15-Component Cognitive OS Without Microservice Sprawl

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
Building a complete personal cognitive OS requires 15 distinct functions (Core, Reflex, Attention, Goals, Planner, World Model, Memory, Context Compiler, Curiosity, Metacognition, Dreaming, Evolution, Simulation, Guardian, Executive), yet deploying 15 microservices or 15 separate LLMs would wreck single-operator maintainability and exhaust 16 GB VRAM.

## Decision
Assign each capability to its optimal substrate:
- **Deterministic software modules (<10 ms CPU):** Attention, Goals, World Model, Context Compiler, Memory Retrieval/Quarantine, Policy/Grants, Audit.
- **Always-on CPU Small LLM (2B–4B Q4):** `NERO Reflex` for 24/7 routing and event triage.
- **Durable Temporal Workflows:** Planner, Dreaming, Evolution, Executive.
- **Isolated Sandbox Execution:** Simulation (real dry-runs), Engineering (OpenHands + `rust-analyzer`), Guardian deterministic gates.
- **GPU Lease-Managed LLMs:** Core (`general`), Engineer / Rust Engineer (`coder`), Guardian LLM review (`reviewer`).

## Consequences
- **Pros:** Full cognitive architecture with low RAM/VRAM footprint and clear package boundaries.
- **Cons:** Requires strict interface discipline across `packages/nero_*` and `crates/nero-*`.
