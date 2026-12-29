# NERO AI — Engineering & Agent Operating Contract (`AGENTS.md`)

Every coding agent and human contributor working in this repository follows four combined workflows plus strict anti-slop and design rules. For current live status, workstation topology, solved pitfalls, and the prioritized backlog, start with [HANDOVER.md](HANDOVER.md).

## 1. The Four Stacks

1. **GStack (Decisions & Shipping — `garrytan/gstack`)**
   - Question scope before coding (`office-hours` / `plan-eng-review`).
   - Run pre-landing review (`review`): fix provable bugs, escalate genuine design choices.
   - Ship only with evidence (`ship`): every commit/PR states what ran, exact test outputs, and rollback path.
2. **PStack (Planning, Verification & Rigor — `backnotprop/pstack`)**
   - Reproduce defects before editing; measure before/after baselines (`hillclimb`).
   - Prefer fewer lines of verifiable code over speculative abstractions.
   - Close existing gaps and bugs before adding new features.
3. **MStack (Skills & Code Quality — `mattpocock/skills`)**
   - Use the shared vocabulary in [CONTEXT.md](CONTEXT.md).
   - Build deep modules behind small interfaces; keep red-green-refactor feedback loops tight (`cargo test`, `clippy -D warnings`, `opa test`, `pytest`).
   - Record non-obvious architectural tradeoffs in [docs/adr/](docs/adr/README.md).
4. **AStack (Compounding Knowledge — Karpathy LLM Wiki)**
   - Do not leave decisions or benchmark insights trapped in chat logs.
   - Maintain the interlinked knowledge base in [wiki/](wiki/index.md) following [wiki/SCHEMA.md](wiki/SCHEMA.md) (`Ingest → Query → Lint`) and append every change to [wiki/log.md](wiki/log.md).

## 2. Design System & UI Rules (`Impeccable + Taste Skill + DESIGN.md + Emil Kowalski + Unslop`)

- Read [DESIGN.md](DESIGN.md) before touching any HTML, CSS, or frontend component.
- Follow the **NERO Instrument** visual identity (Graphite dark console / Mineral Paper public site, Vermilion `#D94E28` sole CTA, `Space Grotesk` + `Instrument Sans` + `JetBrains Mono` with `tabular-nums`, `1px` translucent hairlines, `cubic-bezier(0.22, 1, 0.36, 1)` ease-out motion).
- Support both **English (`en`)** and **Italian (`it`)** natively on user-facing web surfaces.
- Never ship purple/cyan gradients, neon glows, nested cards, fake KPIs, or unverified badges.

## 3. Anti-AI-Slop Writing & Honesty Rules (`stop-slop` + `Humanizer`)

- Cut filler phrases, adverbs, passive voice, and repetitive "not X, it's Y" contrasts.
- Back every claim with a file path, command, commit, or measured number.
- State clearly when something is unverified on physical hardware or only implemented as a stub.
- Evaluate **Idea**, **Specification**, **Implementation**, and **Product** separately without inflating scores.

## 4. Hard Engineering Invariants

- **PostgreSQL 19 (`pgvector/pgvector:pg19`) + Valkey 9** (zero Redis servers, zero `redis` Rust crates in `Cargo.lock` / `deny.toml`).
- **Uncensored / Unbound models fully supported**; safety lives deterministically outside the LLM (`OPA v1`, `nero-tool-gateway`, `nero-harness` hooks).
- **Zero private corporate identifiers** in this public repository (enforced by `tests/test_repository_integrity.py`).
- **Zero `.unwrap()` in production Rust paths** and zero `#[allow(...)]` to bypass Clippy warnings.
