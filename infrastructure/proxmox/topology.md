# Proxmox VE & Physical Network Topology

## 1. Always-On Proxmox VM Layout + On-Demand GPU Workstation

Proxmox VE + Ansible + Docker Compose deliver strong hardware/VLAN isolation with a fraction of Kubernetes' solo-operator burden.

| Node / VM | VLAN | vCPU | RAM (Min / Recommended) | Storage | Hosted Workloads |
|---|---|---|---|---|---|
| `vm-control` | `core` (VLAN 20) | 4–8 | 12 / 24 GB | 100 GB NVMe | `nero-api` + Mission Control UI, Temporal Server, Python workers, **NERO Reflex (CPU 2B–4B)**, Rust `nero-tool-gateway`, OPA v1 |
| `vm-data` | `core` (VLAN 20) | 4–6 | 12 / 24 GB | 500 GB–1 TB NVMe | PostgreSQL 18 (`nero`, `temporal`, `temporal_visibility`, `forgejo`), **Valkey 9** (BSD-3-Clause; zero Redis), Claim-Check Artifact Store, `pgBackRest` |
| `vm-sec` | `mgmt` (VLAN 10) | 2 | 4 / 8 GB | 100 GB NVMe | OpenBao, Forgejo + Actions Runner, separate `nero-governance` repo |
| `vm-obs` | `core` (VLAN 20) | 2–4 | 4 / 16 GB | 200 GB NVMe | Prometheus, Grafana, OTel Collector *(+ ClickHouse & Langfuse backed by Valkey 9 only if Tier-2 trigger crossed)* |
| `sandbox-*` | `sandbox` (VLAN 30) | 4–8 | 8 / 16 GB | 150 GB (ephemeral) | **Nested-KVM Firecracker/Kata microVMs** (`kvm_intel/kvm_amd nested=1`) or **gVisor `runsc`** fallback ([ADR-0022](../../docs/adr/0022-proxmox-sandbox-isolation-and-sleep-time-compute.md)); OpenHands workspaces, full Rust toolchain + `rust-analyzer`, Playwright, Virtual Desktop (Xvfb/noVNC), Egress Proxy |
| `workstation-gpu` *(physical)* | `gpu` (VLAN 40) | 12–16 | 32 / **64 GB DDR5** | 2–4 TB NVMe | **RTX 5070 Ti 16 GB**, Rust `nero-gpu-managerd`, Basalt (STQ/DFlash 2), ExLlamaV3 (EXL3/FP8 KV), `ik_llama.cpp` / `llama.cpp`, Temporal `gpu-*` pull worker |

---

## 2. Default-Deny VLAN Firewall Matrix

| Source → Destination | `mgmt` (10) | `core` (20) | `sandbox` (30) | `gpu` (40) | `remote` (WG) | Internet |
|---|---|---|---|---|---|---|
| **`mgmt` (admin)** | Allow | Allow | Allow | Allow | — | Package updates |
| **`core` (control/data)** | OpenBao (8200) & Forgejo (443) only | Controlled internal | `nero-tool-gateway` → Sandbox only | `nero-gpu-manager` & WoL only | — | Via proxy / SearXNG |
| **`sandbox`** | **DENY** | **DENY** *(established responses to gateway only)* | Peer-isolated | **DENY** | **DENY** | **Egress Proxy allowlist + logging** |
| **`gpu` (workstation)** | **DENY** | Outbound Temporal gRPC (7233, mTLS pull) | **DENY** | — | **DENY** | Model downloads on authorized grant |
| **`remote` (WireGuard)** | **DENY** | `nero-api` (443) & LiveKit only | **DENY** | **DENY** | — | — |
| **Corporate Networks** | **AIR-GAP (zero routes)** | **AIR-GAP** | **AIR-GAP** | **AIR-GAP** | **AIR-GAP** | — |
