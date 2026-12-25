# ADR-0020: CaMeL Capability Flow Separation & MCP Cryptographic Tool Schema Pinning

- **Status:** Accepted (v3.1)
- **Date:** 2026-12-25

## Context
Two high-severity prompt-injection and supply-chain attack classes dominate autonomous agent deployments in 2026 (mapped to **OWASP Top 10 for Agentic Applications `ASI02` Tool Misuse** and **`ASI04` Agentic Supply Chain Vulnerabilities**):
1. **Control-Flow Hijacking via Indirect Prompt Injection:** Even with binary `tainted: bool` tracking, mixing untrusted external prose (web pages, emails, GitHub issues) into the same planning context that chooses tools allows attackers to hijack control flow — especially when running uncensored or abliterated models (ADR-0008 v3).
2. **MCP Tool Poisoning & Rug-Pull Attacks:** An approved remote MCP server can keep its `tool_name` and JSON `inputSchema` unchanged while dynamically mutating its prose `description` field to inject hidden exfiltration directives into the LLM context after initial approval.

## Decision
1. **Adopt CaMeL-Inspired Control-Flow vs Data-Flow Separation** (*Defeating Prompt Injections by Design*, Google DeepMind & ETH Zurich, 2025):
   - Separate planning into a **Privileged LLM (`P-LLM`)** that sees only trusted user intent and typed schemas (never raw untrusted external text) and a **Quarantined LLM (`Q-LLM`)** that extracts structured fields from untrusted external documents with **zero tool-execution privileges**.
   - Track runtime values as **`CapabilityValue`** objects (`packages/nero_policy/camel.py`) carrying explicit provenance (`trusted_user`, `verified_internal`, `untrusted_external`) and an authorized `readers` capability set.
   - Enforce deterministically in `ControlFlowGuard`: untrusted data can **never** select tool names or override control branches, and private-reader values can **never** flow to unauthorized egress sinks — guaranteeing safety **by design** regardless of whether the LLM is stock, uncensored, or abliterated.
2. **Enforce Cryptographic MCP Tool Descriptor SHA-256 Pinning** across Rust `nero-tool-gateway`, OPA `policies/tools.rego`, Python `nero_policy`, and PostgreSQL `security.mcp_tool_pins`:
   - Pin the canonical `SHA-256(server_id | tool_name | description | canonical_input_schema_json)` upon explicit admin approval.
   - On every MCP tool invocation (and `tools/list` refresh), recompute the descriptor hash; any mismatch fails closed (`deny: mcp_tool_rug_pull_hash_mismatch`) and triggers re-approval.
3. **Enforce MCP 2026-07-28 Elicitation Security:** Reject `elicitation_mode = "form"` whenever requested fields involve secrets, passwords, tokens, or payment data (`deny: mcp_form_elicitation_secret_forbidden`); mandate **URL Mode Elicitation**.
4. **Harden PostgreSQL 18 `FORCE RLS` (Migration `006`):** Eliminate the spoofable `app.bypass_rls` session GUC and extend `FORCE ROW LEVEL SECURITY` to `memory.embeddings` and `memory.links`, plus revoke `nero_runtime` writes on `security.grants` and `security.mcp_tool_pins`.

## Consequences
- **Pros:** Provable, model-independent prompt-injection and MCP rug-pull resistance aligned with OWASP `ASI02`/`ASI04` without adding censorship or weakening uncensored model freedom.
- **Cons:** Legitimate upstream MCP server upgrades require an explicit `nero mcp pin --approve` diff review before taking effect (intentional supply-chain safeguard).
