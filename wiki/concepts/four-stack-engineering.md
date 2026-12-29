---
updated: 2026-12-29
sources:
  - AGENTS.md
  - DESIGN.md
  - CONTEXT.md
status: active-standard
---

# Four-Stack & Anti-Slop Engineering System

NERO AI combines four open-source engineering workflows with a concrete design and writing discipline:

| Layer | Source Repo | What We Adopted in NERO AI |
|---|---|---|
| **GStack** | `garrytan/gstack` | Pre-code scoping (`office-hours`), pre-landing bug review (`review`), evidence-backed shipping (`ship`), and publishing real failures alongside wins. |
| **PStack** | `backnotprop/pstack` | Playbook rigor, reproduce-before-fix, before/after metric hillclimbing (`nero-rust-arena`), closing real gaps before adding features. |
| **MStack** | `mattpocock/skills` | Ubiquitous language glossary (`CONTEXT.md`), deep modules behind simple interfaces, red-green-refactor loops (`cargo test`, `opa test`, `pytest`). |
| **AStack** | Karpathy Gist `442a6bf...` | Persistent LLM Wiki (`wiki/SCHEMA.md`, `index.md`, `log.md`) so benchmarks and decisions compound across sessions. |
| **Design Combo** | `google-labs-code/design.md` + `pbakaus/impeccable` + `Leonxlnx/taste-skill` + `emilkowalski/skills` + `heydamir/unslop` | Permanent `DESIGN.md` ("NERO Instrument"): graphite dark / mineral paper light, single Vermilion CTA `#D94E28`, `Space Grotesk` + `Instrument Sans` + `JetBrains Mono` (`tabular-nums`), `1px` hairlines, `cubic-bezier(0.22, 1, 0.36, 1)` ease-out motion, workbench rail instead of card soup. |
| **Anti-Slop Prose** | `hardikpandya/stop-slop` + `blader/humanizer` | Active voice, no adverbs or buzzwords, no "not X, it's Y" templates, every claim backed by file/number, explicit unverified disclosures. |

Related: [DESIGN.md](../../DESIGN.md) · [CONTEXT.md](../../CONTEXT.md) · [AGENTS.md](../../AGENTS.md)
