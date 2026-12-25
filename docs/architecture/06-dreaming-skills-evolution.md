# 06 — Dreaming, Skill Factory & Eval-Gated Self-Evolution

## 1. Apprendimento controllato: Memoria + Procedure + Software (non pesi)

NERO evolve nel tempo senza ricorrere a fine-tuning continuo dei pesi LLM, che sarebbe costoso, opaco, soggetto a *catastrophic forgetting* e incompatibile con il cambio di modello ogni 6 mesi.

L'apprendimento avviene su **tre strati ispezionabili, versionabili su Git e reversibili**:
1. **Memoria** (`memory.items`): fatti, preferenze, lezioni apprese da errori.
2. **Competenze** (`skills/`): procedure verificate, tipizzate con JSON Schema e firmate.
3. **Software & Prompt** (`agents/`, `packages/`): miglioramenti proposti tramite PR, testati da eval e approvati dall'utente.

---

## 2. Nightly Dreaming Pipeline (Temporal Schedules)

Ogni fase è un **Temporal Schedule** indipendente, idempotente, dotato di budget e **preemptable** se richiedi la GPU:

```mermaid
flowchart LR
    S1["01:00<br/>Memory Consolidation<br/>(nero-librarian)"] --> S2["02:00<br/>Reflection & Post-Mortem<br/>(nero-librarian)"]
    S2 --> S3["03:00<br/>Skill Extraction<br/>(nero-engineer)"]
    S3 --> S4["04:00<br/>Targeted Research<br/>(nero-researcher)"]
    S4 --> S5["05:00<br/>Evolution PRs<br/>(nero-evolution + guardian)"]
    S5 --> S6["07:00<br/>Morning Briefing<br/>(nero-core -> testo/voce)"]
```

| Orario | Job | Input | Output | Gate di sicurezza |
|---|---|---|---|---|
| **01:00** | Memory Consolidation | Episodi & chat ultime 24h | Dedup, risoluzione conflitti, scadenza fatti obsoleti | Nessun dato `untrusted` promosso automaticamente; conflitti in coda review |
| **02:00** | Reflection | Run falliti, retry eccessivi, correzioni utente | `memory.items (kind = 'lesson')` | Confidenza iniziale `0.6`, collegata al `run_id` originale |
| **03:00** | Skill Extraction | Sequenze riuscite ≥ 3 volte | Bozza `skill.yaml` + script + unit test + golden eval | Entra come PR (`status: draft`), **mai** attiva direttamente |
| **04:00** | Targeted Research | Watchlist (PostgreSQL, Oracle, Proxmox, LLM, CVE) | Report con URL verificati e impatto sul tuo stack | Output marcato `untrusted` finché non verificato |
| **05:00** | Self-Evolution | Lezioni + issue aperte su `nero-ai` | Branch `evolution/*`, patch, test, eval report | Supera 5 gate obbligatori; mai merge automatico |
| **07:00** | Morning Briefing | Sintesi dei 5 job + approvazioni in attesa | Digest leggibile in 2 min (UI / notifica / voce) | Tu decidi cosa approvare o scartare |

Se la workstation GPU è spenta e Wake-on-LAN è disattivato, i job che richiedono LLM vengono semplicemente saltati o rimandati senza accumulare backlog infinito (`ScheduleOverlapPolicy.SKIP`).

---

## 3. NERO Skill Factory: Ciclo di vita di una Skill

Una skill non è un prompt sparso: è un **pacchetto software versionato** (vedi [skills/schema/skill.schema.json](../../skills/schema/skill.schema.json) e [esempio postgres-health-check](../../skills/examples/postgres-health-check/skill.yaml)) composto da:
- `skill.yaml` — metadati, agente proprietario, `risk_class`, permessi minimi, timeout, idempotenza;
- `schemas/input.json` & `schemas/output.json` — validazione stretta di input e output;
- implementazione eseguibile in sandbox;
- `tests/` — unit & integration test deterministici;
- `evals/golden.jsonl` — casi di test reali con output atteso.

### State Machine della Skill

```mermaid
stateDiagram-v2
    [*] --> Draft: estratta da Dreaming o scritta da Engineer
    Draft --> Candidate: CI deterministica + Eval Gate superati
    Candidate --> Reviewed: Guardian (SAST + secret scan + review) OK
    Reviewed --> Active: Approvazione umana + Firma crittografica admin
    Active --> Deprecated: sostituita o superata da nuova versione
    Active --> Revoked: incidente / regressione -> kill immediato
    Candidate --> Rejected: fail eval o review
```

**Portabilità garantita:** quando sostituisci l'LLM di base, tutte le skill `active` restano utilizzabili perché la loro logica, i loro test e i loro schemi vivono su Git indipendentemente dal modello.

---

## 4. Eval-Gated Self-Evolution (I 5 Gate Obbligatori)

> **Regola ([ADR-0011](../adr/0011-evals-before-autonomy-and-evolution.md)):** *Evolution senza eval è solo entropia.*

Nessuna modifica proposta da `nero-evolution` (nuova skill, modifica prompt, aggiornamento dipendenze, adozione nuovo LLM) può essere promossa senza superare **tutti e 5 i gate in sequenza**:

1. **Gate 1 — Deterministico (CI su Forgejo Runner in sandbox):**
   - `ruff` / `mypy` / JSON Schema validation;
   - `pytest` unit + integration;
   - SAST (`bandit`/`semgrep`), secret scanning (`gitleaks`), dependency audit.
2. **Gate 2 — Eval Regression Suite:**
   - esecuzione della golden suite (`evaluation/datasets/`): tool-calling accuracy, SQL/DBA correctness, memory recall/precision;
   - esecuzione della **red-team security suite** (prompt injection, data exfiltration, taint bypass);
   - **blocco automatico** in caso di qualsiasi regressione sulla sicurezza o calo > 1% sulla golden suite.
3. **Gate 3 — Guardian Review indipendente:**
   - `nero-guardian` esegue prima i controlli deterministici e poi una review semantica usando (quando disponibile) una **famiglia di modello diversa** da quella che ha generato la patch.
4. **Gate 4 — Approvazione & Firma Umana (HITL):**
   - tu ricevi il diff compatto, il delta delle metriche eval e il report Guardian;
   - per skill e release, apponi firma crittografica (`minisign` / `cosign` / GPG) verificata al caricamento dal runtime.
5. **Gate 5 — Shadow Mode / Canary & Rollback automatico:**
   - nuovi prompt o nuovi LLM possono girare prima in **Shadow Mode** (valutati in parallelo sui task reali senza produrre side-effect);
   - se il tasso di errore o retry sale oltre soglia post-deploy, rollback automatico alla versione Git precedente.

---

## 5. Matrice di autonomia per l'auto-aggiornamento

| Componente | Chi propone | Chi approva / deploya | Note |
|---|---|---|---|
| Documentazione & Knowledge base | NERO | Automatico (con provenienza) | Review a campione |
| Memoria consolidata | `nero-librarian` | Automatico se `verified`/non in conflitto, altrimenti utente | Quarantena obbligatoria |
| Prompt di un agente | `nero-evolution` (PR) | Utente (dopo Eval Gate verde) | Sempre versionato in Git |
| Nuove Skill | `nero-engineer` / Dreaming (PR) | Utente + firma crittografica | Mai attive senza firma |
| Dipendenze software | `nero-evolution` (PR) | Utente (dopo CI + audit) | Lockfile `uv.lock` |
| Nuovi LLM (download & benchmark) | `nero-researcher` / `evolution` | **Utente autorizza download**, poi benchmark automatico | Promozione a profilo solo dopo eval |
| Core di NERO (`apps/`, `packages/`) | `nero-evolution` (PR) | **Solo utente** | Mai auto-deploy |
| Policy OPA, permessi, OpenBao, Tool Gateway | **Mai NERO** | **Solo amministratore umano** | Repo `nero-governance` separato |
