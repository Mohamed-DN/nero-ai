# OPA Governance Policies — NERO AI v3

> [!CAUTION]
> **Mandatory production split ([ADR-0005](../docs/adr/0005-separate-governance-repository.md)):**
> In production, these policies live in a physically separate repository (`nero-governance`) to which no NERO token has write permissions, distributed to OPA as **cryptographically signed bundles**.

## Core Rules in `tools.rego` v3

1. **Model-Independent Security ([ADR-0008](../docs/adr/0008-model-independent-security-and-uncensored-support.md)):** Zero restrictions on `uncensored`, `abliterated`, `unbound`, or `lora` models.
2. **Persistent Granular Grants ([ADR-0014](../docs/adr/0014-persistent-granular-grants-and-sandbox-autonomy.md)):** Removes repetitive confirmations on pre-authorized projects, sandboxes, labs, and reversible `R0–R3` operations.
3. **Unrestricted Sandbox/Lab Experimentation:** Full engineering freedom inside `sandbox` and `lab` environments.
4. **Low-Risk Auto-Deploy Post-Eval:** Automatically deploys low-risk improvements once CI, held-out evals, and `NERO Guardian` pass under an active grant.
5. **Non-Negotiable Invariants:** `kill_switch` halts non-`R0`, `R5` governance/secrets/held-out evals are always `deny`, `Lethal Trifecta` is always `deny`, `corporate` targets are always `deny`, dynamic spawn enforces `depth <= 2` + privilege monotonicity, and `R4` requires non-voice human approval.

## Run Unit Tests

```bash
opa test policies/ -v
```
