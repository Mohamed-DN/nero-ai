# Roadmap

What is true on 1 January 2027, and what comes next. Each step is done when its proof exists, not when its code does. The first plan (Python, LangGraph, Temporal) was replaced by the Rust core; it remains in the Git history and in the [ADRs](adr/README.md).

## Works today
- **Core:** one Rust program with chat, tools, sessions, goals, missions and schedules, kept in PostgreSQL 19. See the [handover](../HANDOVER.md) for what was proven and how.
- **Private chats:** one mode reads memory and writes nothing, one does neither.
- **Choice of memory:** all, only work or only personal, enforced by the server and by PostgreSQL. ADR [0036](adr/0036-work-and-personal-memory.md).
- **Guards:** tool gateway with OPA, kill switch, audit chain, WebAssembly sandbox.
- **Sentinel:** PostgreSQL, Oracle and Valkey inventory, alerts, Telegram, daily report, discovery, Checkmk, Enterprise Manager, diagnosis with repair notes, changes from chat after approval. ADRs [0029](adr/0029-sentinel-real-inventory-and-read-only-collector.md) to [0034](adr/0034-sentinel-diagnosis-notes-and-approvals.md).

## Next

| Step | Done when |
|---|---|
| Scripts and procedures in the search memory | A question finds the right procedure and names its file |
| Sentinel pages and Grafana dashboards in English and Italian | Every number on a page comes from a stored reading |
| Installation of the current version on the workstation | Migrations applied, a backup restored once before |
| 24 hours without anyone watching | The log of a full day, with a restart in the middle |
| First read of a real Proxmox host | Readings agree with the Proxmox page, with a read-only token |

## Later
- Measure the local models again on the workstation, also for diagnosis and search by meaning.
- A recovery drill on a schedule: [runbook](runbooks/disaster-recovery-drill.md).
- Voice on more than one device.
- Coding work in a virtual machine of its own, apart from the host.

## Not tried
Enterprise Manager only against a stand-in. Data Guard, RAC and ASM never.

## Set aside
Temporal, LangGraph, OpenBao, and self-improvement by training. None has shown a need that the current core does not meet.
