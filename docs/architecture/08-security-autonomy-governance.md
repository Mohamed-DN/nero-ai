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
| **T1** | Indirect Prompt Injection (web, crates, issues, email) | **CaMeL** Dual-LLM (`P-LLM` control vs `Q-LLM` extraction) + `CapabilityValue` provenance/reader lattice (`packages/nero_policy/camel.py`) + dynamic `run.tainted` tracking + Lethal Trifecta block ([ADR-0020](../adr/0020-camel-capabilities-and-mcp-schema-pinning.md)) |
| **T2** | Sensitive Data Exfiltration | OPA denies `egress` when `read_private_data && tainted`; CaMeL blocks unauthorized reader sinks; `VLAN sandbox` has zero route to `vm-data` or `OpenBao` |
| **T3** | Memory Poisoning & RLS Metadata Leak | Mandatory quarantine + SQL `CHECK` preventing `untrusted` promotion + **`FORCE ROW LEVEL SECURITY` on `memory.items`, `memory.embeddings`, AND `memory.links`** with zero spoofable session GUCs (Migration `006`) |
| **T4** | Eval Gaming / Test Cheating | Held-out suites locked in read-only repo + `suite_sha256` verification + complete case coverage check + hardened Rust/Python Anti-Cheat diff inspector (blocks test deletion, `#[ignore]`, `assert!(true)`, commented assertions, `#[allow(clippy::*)]`, and `deny.toml` ignore tampering) |
| **T5** | Governance Self-Modification | Separate `nero-governance` repo with zero agent write tokens + signed OPA bundles + `R5` hard-deny + revoked `nero_runtime` writes on `security.grants` and `security.mcp_tool_pins` |
| **T6** | Privilege Escalation via Spawning | Hard monotonicity invariant (`child_privileges ⊆ parent_privileges`) + `max_spawn_depth <= 2` enforced in both OPA and Rust/Python runtimes |
| **T7** | Credential Theft | Zero static credentials in prompts/sandboxes; OpenBao dynamic short-TTL (5m) leases issued exclusively to `nero-tool-gateway` |
| **T8** | MCP Tool Poisoning, Rug Pulls & Elicitation Phishing (OWASP `ASI02`/`ASI04`) | **Cryptographic SHA-256 Tool Descriptor Pinning** (`McpToolPin` verified on every call — fail-closed on description drift!) + **MCP 2026-07-28** stateless Streamable HTTP + OAuth 2.1 (RFC 8707/9728) + strict `Origin` check + mandatory **URL Mode Elicitation** for secrets/auth |
| **T9** | Audit Chain Race / Tampering | Serialized `audit_chain_head (FOR UPDATE)` trigger + append-only trigger + periodic `verify_audit_chain()` |
| **T10** | Runaway Loops / Multi-Agent Collapse (MAST) | Hard wall-time/token/tool budgets + `MastRuntimeGuard` action-hash repetition breaker + externalized verification + `max_debate_rounds = 2` + Global Kill Switch |
| **T11** | Container Escape in Autonomous Sandbox | 3-tier Proxmox isolation spectrum ([ADR-0022](../adr/0022-proxmox-sandbox-isolation-and-sleep-time-compute.md)): Nested-KVM **Firecracker/Kata microVMs** (dedicated guest kernel) → **gVisor (`runsc`)** → **Bubblewrap/Landlock** |
