# ADR-0022: Proxmox Multi-Tier Sandbox Isolation Spectrum & Letta Sleep-Time Compute

- **Status:** Accepted (v3.1)
- **Date:** 2026-12-25

## Context
1. **Sandbox Isolation on Proxmox VE:** NERO agents enjoy unrestricted autonomous engineering freedom inside `VLAN sandbox` (compiling Rust/Python, installing dependencies, browsing, running containers). Shared-kernel Docker containers alone expose the Linux host kernel to container-escape exploits if an agent executes malicious third-party code or suffers a prompt injection. Conversely, deploying heavy full VMs per shell command introduces unacceptable latency.
2. **Context Rot vs Interactive Latency:** Reorganizing and consolidating memory inline during user chat degrades Time-to-First-Token (TTFT), while never reorganizing raw episodic logs causes retrieval noise and "context rot" (as demonstrated by Letta's **Sleep-Time Compute** research, 2025/2026).

## Decision
1. **Adopt a 3-Tier Sandbox Isolation Spectrum Tailored to Proxmox VE:**
   - **Tier A — Hardware MicroVMs (Firecracker / Kata Containers, <100 ms–1s boot):** Primary isolation for untrusted code execution, third-party GitHub repos, and autonomous browser/CUA runs on dedicated `vm-sandbox` with Proxmox nested KVM enabled (`options kvm_intel nested=1` or `options kvm_amd nested=1`). Dedicated guest kernel per workload contains kernel breakouts completely.
   - **Tier B — User-Space Kernel (`gVisor runsc`):** Fallback container runtime on `vm-sandbox` when nested KVM is disabled or unavailable; intercepts syscalls in user space with minimal setup friction.
   - **Tier C — OS Namespace Wrappers (`Bubblewrap` + `Landlock` + `seccomp-bpf`, <10 ms startup):** Used strictly for trusted local developer CLI subcommands inside an already-isolated workspace VM.
   - Regardless of tier, `VLAN sandbox` maintains **zero Layer-3 route** to `vm-data`, `OpenBao`, or Proxmox management APIs, with mandatory logged Egress Proxy filtering.
2. **Formalize Letta-Style Sleep-Time Compute inside NERO Dreaming:**
   - Keep the interactive user path ultra-fast (read-only against pre-consolidated memory + Valkey 9 hot cache).
   - Offload episodic replay, contradiction resolution, A-MEM link rewiring, HippoRAG 2 graph enrichment, AZR compiler self-play, and proactive pre-computation of anticipated answers into **out-of-band Sleep-Time Compute sessions** (idle GPU micro-batches + post-session triggers + nightly schedules), strictly bounded by token/time/diminishing-returns budgets.

## Consequences
- **Pros:** Defense-in-depth kernel isolation matching real Proxmox hardware capabilities while keeping autonomous engineering frictionless, plus low-latency interactive UX backed by clean, pre-consolidated memory.
- **Cons:** Nested KVM on Proxmox adds modest CPU overhead (~5–10%) inside `vm-sandbox`; acceptable because GPU inference runs directly on the dedicated bare-metal/passthrough workstation.
