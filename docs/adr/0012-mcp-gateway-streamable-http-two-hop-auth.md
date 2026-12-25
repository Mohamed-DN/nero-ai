# ADR-0012: Centralized MCP Gateway Over Streamable HTTP with Two-Hop OAuth 2.1

- **Status:** Accepted
- **Date:** 2026-12-25

## Context
The Model Context Protocol (MCP) standardizes remote tool access over **Streamable HTTP**. Connecting agents directly to remote MCP servers with static keys risks token passthrough, DNS rebinding, and bypass of centralized audit and taint controls.

## Decision
- Route all agent-to-tool traffic through the centralized Rust **`nero-tool-gateway` (PEP)**.
- Enforce **Streamable HTTP** with `Origin` validation, payload limits, and **OAuth 2.1** compliant with **RFC 9728** (Protected Resource Metadata) and **RFC 8707** (Resource Indicators binding tokens to specific target MCP servers).
- Issue short-TTL (5-minute) dynamic backend credentials strictly from **OpenBao** to `nero-tool-gateway`, never directly to LLM contexts or sandboxes.

## Consequences
- **Pros:** Unified enforcement point for OPA, idempotency, taint tracking, kill switch, and SHA-256 audit logging.
- **Cons:** `nero-tool-gateway` is a critical path component — mitigated by stateless Rust Axum design, health checks, and fail-closed defaults.
