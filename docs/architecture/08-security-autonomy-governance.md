# 08 — Model-Independent Security, Persistent Granular Grants & Threat Model

## 1. Core Security Principle: Free Reasoning, Controlled Consequences

Per [ADR-0008](../adr/0008-model-independent-security-and-uncensored-support.md), **NERO does not rely on LLM censorship for safety**. Stock, uncensored, abliterated, unbound, fine-tuned, and LoRA models are all first-class citizens. Security is enforced **100% deterministically outside the LLM** by Rust `nero-tool-gateway` (PEP) + OPA v1 (PDP) + OpenBao + VLAN Sandbox isolation + SHA-256 Audit Chain.

---

## 2. Maximum Sustainable Autonomy: Persistent Granular Grants

Instead of harassing you with repetitive approval prompts, NERO uses **Persistent Granular Grants** ([ADR-0014](../adr/0014-persistent-granular-grants-and-sandbox-autonomy.md)) scoped by `projects`, `environments`, `agents`, `tools`, `max_risk_class (R0–R3)`, `allow_auto_deploy_low_risk`, `allow_dynamic_spawn`, and optional expiry — all inspectable and revocable in one click from Mission Control:

- **Unrestricted Autonomous Engineering in `sandbox` / `lab`:** Agents install Rust/Python toolchains, create crates/repos/branches, run compilers/tests/containers/benchmarks, browse documentation, use virtual desktops, spawn bounded temporary specialists, and iterate autonomously with **zero unnecessary confirmations**.
- **Non-Negotiable Independent Controls (Never Bypassed):**
  1. `R4` irreversible external actions / critical live systems / sensitive data transfers → explicit human approval (never voice-only).
  2. `R5` governance, OPA policies, OpenBao secrets, `nero-tool-gateway` auth rules, held-out eval suites → **`deny` for all agents** (physically separate `nero-governance` repo).
  3. **Lethal Trifecta** (`read_private_data && tainted && egress`) → **`deny`**.
  4. **Corporate Air-Gap** (`target.classification == "corporate"`) → **`deny`**.
  5. **Global Kill Switch** → halts all non-`R0` actions across Rust gateway & OPA immediately.

---

## 3. Complete Threat Model

| ID | Threat | Model-Independent Deterministic Control |
|---|---|---|
| **T1** | Indirect Prompt Injection (web, crates, issues, email) | Dynamic `run.tainted` tracking + Lethal Trifecta block + egress allowlist |
| **T2** | Sensitive Data Exfiltration | OPA denies `egress` when `read_private_data && tainted`; `VLAN sandbox` has zero route to `vm-data` or `OpenBao` |
| **T3** | Memory Poisoning | Mandatory quarantine + SQL `CHECK` preventing `untrusted` promotion + `FORCE ROW LEVEL SECURITY` with non-superuser `nero_runtime` |
| **T4** | Eval Gaming / Test Cheating | Held-out suites locked in read-only repo + `suite_sha256` verification + complete case coverage check + Rust anti-cheat diff inspector (blocks test deletion & `#[allow(warnings)]`) |
| **T5** | Governance Self-Modification | Separate `nero-governance` repo with zero agent write tokens + signed OPA bundles + `R5` hard-deny |
| **T6** | Privilege Escalation via Spawning | Hard monotonicity invariant (`child_privileges ⊆ parent_privileges`) + `max_spawn_depth <= 2` enforced in both OPA and Rust/Python runtimes |
| **T7** | Credential Theft | Zero static credentials in prompts/sandboxes; OpenBao dynamic short-TTL (5m) leases issued exclusively to `nero-tool-gateway` |
| **T8** | MCP Two-Hop / Elicitation Phishing / DNS Rebinding | **MCP 2026-07-28** stateless Streamable HTTP + OAuth 2.1 (RFC 8707 Resource Indicators + RFC 9728 Metadata) + strict `Origin` validation + mandatory **URL Mode Elicitation** for secrets/auth (Form Mode banned for credentials) |
| **T9** | Audit Chain Race / Tampering | Serialized `audit_chain_head (FOR UPDATE)` trigger + append-only trigger + periodic `verify_audit_chain()` |
| **T10** | Runaway Loops / Infinite Debate | Hard wall-time/token/tool budgets + stagnation detector + `max_debate_rounds = 2` + Global Kill Switch |
