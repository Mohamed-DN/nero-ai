# ADR-0014: Persistent Granular Grants, Unrestricted Sandbox Autonomy & Low-Risk Auto-Deploy

- **Status:** Accepted (v3)
- **Date:** 2026-12-25

## Context
Forcing human confirmation on ordinary file edits, dependency installs, container test labs, web research, or verified low-risk optimizations makes agents passive and breaks 24/7 autonomous productivity.

## Decision
- Introduce **Persistent Granular Grants** (`security.grants`) scoped by project, environment, agent, tool, max risk class (`R0–R3`), `allow_auto_deploy_low_risk`, `allow_dynamic_spawn`, and optional expiration, revocable instantaneously in Mission Control.
- Allow **unrestricted autonomous engineering** inside isolated `sandbox` and `lab` environments.
- Permit **automatic canary deployment + automatic rollback** for grant-covered low-risk improvements once CI, tamper-proof held-out evals, and `NERO Guardian` all pass.
- Preserve non-bypassable controls on `R4` irreversible external actions, `R5` governance/secrets/held-out evals (`deny`), Lethal Trifecta (`deny`), corporate air-gap (`deny`), and Global Kill Switch.

## Consequences
- **Pros:** High autonomous velocity without sacrificing real operational safety.
- **Cons:** Demands strict Proxmox VLAN firewall separation between `VLAN sandbox` and `VLAN core/mgmt`.
