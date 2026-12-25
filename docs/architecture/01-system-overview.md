# 01 — NERO AI v3 Master System Overview

## 1. Personal Autonomous Intelligence OS (Hybrid Rust + Python)

NERO AI v3 is architected across **7 decoupled planes** running on a **24/7 Proxmox VE always-on core** paired with an **on-demand NVIDIA RTX 5070 Ti (16 GB Blackwell) GPU workstation**:

| Plane | Operational State | Primary Language | Responsibilities | Physical Placement |
|---|---|---|---|---|
| **1. Presence & Interaction** | On-demand | TypeScript/HTML, Rust CLI, Python Voice | Mission Control Web UI, `nero-cli`, Voice Gateway (LiveKit/Whisper/Qwen3-TTS), Isolated Computer Use Virtual Desktop | Proxmox (`vm-control`) + Remote WireGuard peers |
| **2. Cognitive OS** | Always-On 24/7 | Python (+ Rust CPU Reflex runner) | `NERO Reflex` (2B–4B CPU), Attention, Persistent Goals, World Model, Context Compiler, 10-Dimension Memory Engine | Proxmox (`vm-control`) |
| **3. Durable Execution & Multi-Agent** | Always-On 24/7 | Python (`Temporal`, `LangGraph`, `OpenHands`) | FastAPI Control Plane, Temporal Server, LangGraph-in-Temporal workers, A2A collaboration, Blackboard, Dynamic Spawner, `NERO Engineer` & `NERO Rust Engineer` | Proxmox (`vm-control` + `VLAN sandbox`) |
| **4. Evolution, Dreaming & Arena** | Event-driven / Idle / Batch | Python + Rust (`evaluations/rust`) | 11-step RSI Engine (DGM archive + GEPA), Event-driven + Idle Dreaming, Skill Factory, Model Arena (IT/EN/AR), **NERO Rust Arena**, Tamper-Proof Evaluator | Proxmox + GPU Batch |
| **5. Zero-Trust Action & Governance** | Always-On 24/7 | **Rust** (`nero-tool-gateway`) + OPA Rego | Tool/MCP Gateway (PEP), Persistent Granular Grants, Idempotency (`DashMap`/SQL), Taint & Lethal Trifecta enforcement, Kill Switch, OpenBao dynamic secrets, Isolated Sandboxes | Proxmox (`vm-control` + `vm-sec` + `VLAN sandbox`) |
| **6. Intelligence & Hardware** | On-demand / Batch / WoL | **Rust** (`nero-gpu-manager`) + C++/CUDA engines | 16 GB VRAM Lease FSM (P0–P4), Preemption, Prefix-Cache Affinity, Thermal/Power/OOM supervision, Basalt (STQ/NVFP4/DFlash 2), ExLlamaV3 (EXL3/FP8 KV), `ik_llama.cpp` / `llama.cpp` | GPU Workstation (`VLAN gpu`) |
| **7. Data, Hot State, Audit & Observability** | Always-On 24/7 | SQL (PG18) + Valkey 9 + OTel/Prom/Grafana | PostgreSQL 18 (`nero`, `temporal`, `temporal_visibility`, `forgejo`), **Valkey 9 + Valkey GLIDE** (BSD-3-Clause; zero Redis — [ADR-0019](../adr/0019-valkey-9-and-glide-over-redis.md)), `FORCE RLS`, Serialized SHA-256 Audit Chain, Forgejo + separate `nero-governance`, `pgBackRest` + `Restic` | Proxmox (`vm-data` + `vm-sec` + `vm-obs`) |

---

## 2. Trust Boundaries & Network Isolation

```mermaid
flowchart TB
    subgraph Z0["Zone 0: Untrusted External World"]
        INET["Internet / Web / Crates.io / Hugging Face / Papers / External Repos"]
    end

    subgraph Z1["Zone 1: Ephemeral Engineering Sandbox (VLAN sandbox)"]
        SBX["OpenHands + Full Rust Toolchain + rust-analyzer<br/>Playwright + Isolated Virtual Desktop (Xvfb/noVNC)<br/>Skill & Experiment Containers"]
        EGR["Egress Proxy (Allowlist + Logging)"]
    end

    subgraph Z2["Zone 2: Control & Zero-Trust Action Plane (VLAN core)"]
        API["nero-api + Mission Control"]
        TMP["Temporal + Python Multi-Agent Workers + NERO Reflex (CPU)"]
        TGW["nero-tool-gateway (Rust PEP) + OPA (PDP)"]
    end

    subgraph Z3["Zone 3: Intelligence Plane (VLAN gpu)"]
        GPU["nero-gpu-manager (Rust) + Basalt / ExLlamaV3 / llama.cpp"]
    end

    subgraph Z4["Zone 4: Crown Jewels (VLAN mgmt & data)"]
        PG[("PostgreSQL 18 (non-superuser nero_runtime + FORCE RLS)")]
        BAO["OpenBao (Dynamic Short-TTL Secrets)"]
        GOV["nero-governance Repo (Signed OPA Bundles & Held-Out Evals)"]
    end

    INET <--> EGR
    EGR <--> SBX
    TGW -->|"Authorized commands + short-TTL leases"| SBX
    TMP -->|"Sanitized inference prompts (zero secrets)"| GPU
    TMP -->|"Tool invocation + run_id + taint + idempotency_key"| TGW
    TGW -->|"Signed bundles"| GOV
    TGW -->|"Dynamic secret lease"| BAO
    TGW -->|"Append-only SHA-256 audit"| PG
    API --> TMP
```

### Non-Negotiable Boundary Rules
1. **Unrestricted sandbox experimentation, zero crown-jewel reachability:** `Zone 1` can install toolchains, compile Rust crates, run containers, and test freely, but has zero network route to `vm-data`, `OpenBao`, or Proxmox management APIs.
2. **Stateless, secret-free GPU plane:** `Zone 3` never holds DB/Git/SSH credentials and connects to Temporal via outbound pull (`mTLS`).
3. **Model-independent security:** Uncensored/abliterated/unbound models run with zero artificial platform censorship; `nero-tool-gateway` + OPA govern external effects deterministically.
4. **Hard corporate air-gap ([ADR-0010](../adr/0010-strict-personal-corporate-isolation.md)):** No corporate VPNs, routes, credentials, or datasets ever enter NERO.
5. **Alive 24/7 even with GPU off:** `NERO Reflex` (CPU 2B–4B), World Model, Goals, Memory, Temporal, and Mission Control remain 100% live when the RTX 5070 Ti workstation is powered down.

---

## 3. Protocol Matrix (North-South MCP + East-West A2A)

| Boundary | Protocol | Auth / Security |
|---|---|---|
| Browser / Mobile → `nero-api` | HTTPS / SSE / WebRTC over WireGuard | Personal OIDC/JWT + admin token for governance |
| Workers ↔ Temporal | gRPC (mTLS) | Internal PKI |
| Agent ↔ Agent (**East-West**) | **A2A (Agent2Agent, AAIF)** | Agent Cards + scoped budget/privilege slices |
| Agent → `nero-tool-gateway` → MCP (**North-South**) | **MCP 2026-07-28 Stateless Streamable HTTP** | **OAuth 2.1 + RFC 8707 Resource Indicators + RFC 9728 Metadata** + `Origin` check + URL-mode Elicitation for auth/secrets + `subscriptions/listen` |
| Rust & Python Services → Hot Cache / Streams | **Valkey 9 via Valkey GLIDE (Rust Core)** | Internal mTLS/ACL over `VLAN core`/`data` (`HEXPIRE`, Path Hash, Streams — zero Redis) |
| `nero-tool-gateway` → OpenBao | HTTPS | AppRole/JWT → 5-minute dynamic DB/Git leases |
| Workers → `nero-gpu-manager` | Local HTTP / UDS (OpenAI-compatible + Lease API) | Internal service bearer token |
