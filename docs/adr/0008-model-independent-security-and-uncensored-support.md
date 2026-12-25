# ADR-0008: Model-Independent Security & Full Uncensored / Abliterated / Unbound / LoRA Support

- **Status:** Accepted (**Supersedes v2 ADR-0008**)
- **Date:** 2026-12-25

## Context
NERO AI v2 prohibited abliterated/uncensored models for `NERO Guardian` and write-capable agents. That conflated *model-layer censorship* with *platform-layer security* and contradicted the explicit requirement to support stock, uncensored, abliterated, unbound, fine-tuned, distilled, MoE, dense, multimodal, reasoning, and LoRA models purely on benchmark merit.

## Decision
- Remove all bans or penalties on uncensored, abliterated, or unbound models across OPA (`policies/tools.rego`), Rust (`nero-tool-gateway`), Python (`nero_policy`), and agent JSON schemas.
- Separate **cognitive freedom** from **operational safety**:
  - LLMs reason freely without artificial platform censorship;
  - external side-effects are governed 100% deterministically by `nero-tool-gateway`, OPA v1, Persistent Granular Grants, isolated `VLAN sandbox`, Taint & Lethal Trifecta blocks, OpenBao dynamic secrets, and the SHA-256 Audit Chain.
- Base all model promotions solely on reproducible benchmarks in **NERO Model Arena** and **NERO Rust Arena**.

## Consequences
- **Pros:** Full access to top local models (`Qwen4-35B-A3B Uncensored STQ`, `Muse Glimmer 1.5 30B Unbound`), zero false refusals on systems/security/DBA debugging, and genuinely robust model-independent security.
- **Cons:** Requires strict operational discipline keeping the Tool Gateway, OPA, and sandbox firewall fail-closed (mandatory for any autonomous agent regardless of model).
