# ADR-0003: Agents as Versioned Declarative Manifests (Agents as Data)

- **Status:** Accepted
- **Date:** 2026-12-25

## Context
Encoding every specialist agent as a bespoke Python package multiplies duplicated boilerplate, obscures permissions, and slows agent evolution.

## Decision
- Define every permanent agent as a versioned YAML manifest (`agents/<name>/agent.yaml`) validated in CI against `agents/schema/agent.schema.json`.
- Each manifest declares role, A2A capabilities, abstract model profile (never hardcoded weights), spawning bounds, allowed tools, memory read/write scopes, autonomy ceiling, resource budgets, and held-out eval dataset.
- Model `Voice` as an I/O channel connected to `NERO Core`, not an independent agent.

## Consequences
- **Pros:** Auditable Git diffs, centralized schema validation, fast agent specialization, clean separation of agent identity from LLM weights.
- **Cons:** Specialized execution harnesses (OpenHands, `rust-analyzer`) remain exposed as typed tools/activities invoked via the manifest.
