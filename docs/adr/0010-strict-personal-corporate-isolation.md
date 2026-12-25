# ADR-0010: Strict Technical Air-Gap Between Personal Platform and Corporate Environments

- **Status:** Accepted
- **Date:** 2026-12-25

## Context
A self-hosted autonomous OS aggregates long-term memory, logs, artifacts, and encrypted backups on personal hardware. Any accidental ingestion of corporate credentials, database schemas, or proprietary documents would create severe security and contractual risk.

## Decision
Enforce a hard technical air-gap:
1. Zero VPNs, routes, or proxies between NERO Proxmox/GPU nodes and any corporate network.
2. Zero corporate credentials, SQL dumps, or proprietary documents stored in NERO memory, Forgejo, or OpenBao.
3. Policy invariant in OPA & Rust `nero-tool-gateway`: any target classified `corporate` is unconditionally `deny`.

## Consequences
- **Pros:** Zero corporate data-leak risk; complete freedom to experiment inside personal homelabs.
- **Cons:** None for a personal intelligence OS.
