# Proxmox VE & Network Topology

## 1. Layout delle VM (Always-On su Proxmox)

Proxmox VE + Ansible + Docker Compose offrono isolamento forte (VM/VLAN/firewall) con un decimo della complessità operativa di Kubernetes.

| VM / Nodo | VLAN | vCPU | RAM (Min / Consigliata) | Storage | Servizi ospitati |
|---|---|---|---|---|---|
| `vm-control` | `core` (VLAN 20) | 4–6 | 8 / 16 GB | 80 GB NVMe | `nero-api`, Temporal Server, CPU workers, `tool-gateway`, OPA, Open WebUI / Mission Control |
| `vm-data` | `core` (VLAN 20) | 4–6 | 12 / 24 GB | 500 GB–1 TB NVMe | PostgreSQL 18 (`nero`, `temporal`, `temporal_visibility`, `forgejo`), Artefact Store, `pgBackRest` |
| `vm-sec` | `mgmt` (VLAN 10) | 2 | 4 / 8 GB | 100 GB NVMe | OpenBao, Forgejo + Actions Runner, repo `nero-governance` |
| `vm-obs` | `core` (VLAN 20) | 2–4 | 4 / 16 GB | 200 GB NVMe | Prometheus, Grafana, OTel Collector *(+ ClickHouse & Langfuse solo in Fase 5)* |
| `sandbox-*` | `sandbox` (VLAN 30) | 4 | 8 / 16 GB | 100 GB (effimero) | OpenHands workspaces, Playwright browser, esecuzione skill, Egress Proxy |
| `workstation-gpu` *(fisica)* | `gpu` (VLAN 40) | 12–16 | 32 / **64 GB** | 2 TB NVMe | **RTX 5070 Ti 16 GB**, Basalt, `llama.cpp`, `nero-model-manager`, Temporal `gpu-*` worker |

---

## 2. Matrice Firewall VLAN (Default Deny)

| Sorgente → Destinazione | `mgmt` (10) | `core` (20) | `sandbox` (30) | `gpu` (40) | `remote` (WG) | Internet |
|---|---|---|---|---|---|---|
| **`mgmt` (admin)** | Allow | Allow | Allow | Allow | — | Aggiornamenti |
| **`core` (control/data)** | Solo OpenBao (8200) & Forgejo (443) | Interno controllato | Solo `tool-gateway` → Sandbox | Solo `model-gateway` (8090) & WoL | — | Solo via proxy/SearXNG |
| **`sandbox`** | **DENY** | **DENY** *(eccetto risposta a `tool-gateway`)* | Isolamento peer-to-peer | **DENY** | **DENY** | **Solo Egress Proxy allowlist** |
| **`gpu` (workstation)** | **DENY** | Solo Temporal gRPC (7233) outbound (pull) | **DENY** | — | **DENY** | Download modelli solo su autorizzazione admin |
| **`remote` (WireGuard)** | **DENY** | Solo `nero-api` (443) & LiveKit | **DENY** | **DENY** | — | — |
| **Reti aziendali** | **AIR-GAP (nessuna route)** | **AIR-GAP** | **AIR-GAP** | **AIR-GAP** | **AIR-GAP** | — |

---

## 3. Provisioning & Reproducibilità

- **Proxmox VM templates:** cloud-init Debian/Ubuntu minimal con `qemu-guest-agent` e hardening SSH (solo chiavi).
- **Ansible (`infrastructure/ansible/`):** idempotente per bootstrap VM, firewall, PostgreSQL 18, `pgBackRest`, `Restic`, WireGuard e systemd unit.
- **Workstation GPU:** i worker Temporal `gpu-general` e `gpu-coder` si connettono in **pull** verso `vm-control:7233` (mTLS). Nessuna porta sulla workstation è esposta verso la rete.
