# ADR-0023: Zero-Credentials-in-Sandbox, Anti-SSRF Egress Proxy & Admin Control-Plane Auth

- **Status:** Accepted (v4.0)
- **Date:** 2026-12-25

## Context
A deep v3.1 → v4.0 security excavation identified two remaining high-severity gaps:
1. **Sandbox Credential Exfiltration Risk:** Mounting `.env` files or API keys inside autonomous coding sandboxes enables a single indirect prompt injection (`env | base64 | curl`) to exfiltrate secrets even with regex output filters.
2. **Unauthenticated Local Governance Control Plane:** In v3.1, mutating governance routes (`/api/v1/governance/grants`, `/api/v1/governance/kill-switch`, `/api/v1/governance/mcp-pins`, and Rust `/v1/grants`) accepted unauthenticated local HTTP requests. Any compromised local process reaching loopback could self-grant `R3` auto-deploy or disable the Kill Switch.

## Decision
1. **Zero-Credentials-in-Sandbox + Transit-Time Secret Injection (`EgressProxyEngine` in `crates/nero-tool-gateway`):**
   - Autonomous engineering sandboxes start with **zero production secrets** in environment variables or mounted files, **`CAP_NET_RAW` dropped** (blocking raw TCP socket proxy bypass), and internal proxy-only DNS (mitigating DNS subdomain exfiltration).
   - Outbound HTTP requests flow through `nero-tool-gateway`'s **Anti-SSRF Egress Engine**, which deterministically rejects raw IP literals, RFC 1918 private networks (`10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`), loopback (`127.0.0.0/8`, `::1`, `localhost`), and link-local / cloud metadata endpoints (`169.254.169.254`).
   - Only explicitly allowlisted hostnames pass, and authentication headers (`Authorization: Bearer ...`, `X-Api-Key`) are injected **at transit time inside the Rust gateway** from short-TTL OpenBao leases — the sandbox never observes the raw secret.
2. **Mandatory Constant-Time Admin Authentication Across Both Rust & Python Control Planes:**
   - All mutating governance endpoints in Rust `nero-tool-gatewayd` and Python `nero-api` require `X-Nero-Admin-Token` (or `Authorization: Bearer <token>`) verified in constant time against `NERO_ADMIN_TOKEN`.
   - When `NERO_ENV=production`, startup fails closed if `NERO_ADMIN_TOKEN` is unset.
3. **Live MCP 2026-07-28 Stateless `/mcp` Endpoint in Rust:**
   - `nero-tool-gatewayd` serves `POST /mcp` enforcing strict `Origin` header validation (blocking DNS rebinding), stateless JSON-RPC 2.0 (rejecting sticky legacy `Mcp-Session-Id` statefulness), and mandatory SHA-256 `McpToolPin` verification on every `tools/call`.

## Consequences
- **Pros:** Eliminates credential theft from compromised sandboxes, closes local privilege escalation against governance APIs, and enforces MCP 2026-07-28 + OWASP `ASI02`/`ASI04` directly on the wire.
- **Cons:** Operators and Mission Control UI must supply `NERO_ADMIN_TOKEN` for governance mutations (never for read-only `/health`, `/overview`, or `/metrics`).
