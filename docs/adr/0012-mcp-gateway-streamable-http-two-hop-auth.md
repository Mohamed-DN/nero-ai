# ADR-0012: Centralized MCP Gateway Over Streamable HTTP with Two-Hop OAuth 2.1

- **Status:** Accepted
- **Date:** 2026-12-25

## Context
The Model Context Protocol (**MCP 2026-07-28 revision**, Linux Foundation AAIF) standardizes remote tool access over **stateless Streamable HTTP**. Connecting agents directly to remote MCP servers with static keys risks token passthrough, DNS rebinding, credential phishing via elicitation, and bypass of centralized audit and taint controls.

## Decision
- Route all agent-to-tool traffic through the centralized Rust **`nero-tool-gateway` (PEP)**.
- Enforce **MCP 2026-07-28 stateless Streamable HTTP**:
  - Single `POST` endpoint returning JSON or request-scoped SSE (legacy `Mcp-Session-Id` header and standalone `GET` stream are removed);
  - Long-lived server notifications use `subscriptions/listen` instead of sticky session headers;
  - Strict `Origin` validation and payload bounds prevent DNS rebinding.
- Enforce **OAuth 2.1** compliant with **RFC 9728** (Protected Resource Metadata) and **RFC 8707** (Resource Indicators binding tokens to specific target MCP servers — zero token passthrough).
- Enforce **Elicitation security rules**: allow **Form Mode** (JSON Schema) strictly for non-sensitive structured input; mandate **URL Mode** for authentication, API keys, secrets, or payments (never collect secrets via Form Mode).
- Do not build new dependencies on **MCP Sampling** (deprecated via **SEP-2577**); adopt **MCP Tasks** as an official extension mapped onto Temporal durable activities when long-running tool calls require asynchronous status polling.
- Issue short-TTL (5-minute) dynamic backend credentials strictly from **OpenBao** to `nero-tool-gateway`, never directly to LLM contexts or sandboxes.

## Consequences
- **Pros:** Unified enforcement point for OPA, idempotency, taint tracking, kill switch, and SHA-256 audit logging.
- **Cons:** `nero-tool-gateway` is a critical path component — mitigated by stateless Rust Axum design, health checks, and fail-closed defaults.
