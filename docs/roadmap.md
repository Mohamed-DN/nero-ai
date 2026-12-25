# Roadmap di Sviluppo — Vertical Slices & Exit Criteria

La roadmap di NERO AI segue una regola ferrea: **nessuna fase inizia finché gli Exit Criteria misurabili della fase precedente non sono superati**. Ogni fase consegna un sistema funzionante, utile da subito e verificabile.

```mermaid
flowchart LR
    P0["Fase 0<br/>Eval-First &<br/>Hardware Truth"] --> P1["Fase 1<br/>Foundation &<br/>Memory Core"]
    P1 --> P2["Fase 2<br/>Durable Agents &<br/>Zero-Trust"]
    P2 --> P3["Fase 3<br/>Autonomous<br/>Engineering"]
    P3 --> P4["Fase 4<br/>Voice &<br/>Presence"]
    P4 --> P5["Fase 5<br/>Dreaming &<br/>Skill Factory"]
    P5 --> P6["Fase 6<br/>Self-Evolution &<br/>Full OS"]
```

---

## Fase 0 — Eval-First & Hardware Truth (Settimane 1–2)

**Obiettivo:** eliminare le ipotesi non verificate su RTX 5070 Ti (16 GB), Basalt, `llama.cpp` e qualità del tool calling prima di scrivere infrastruttura complessa.

### Deliverable
- Setup workstation GPU con Basalt (`sm_120`) e `llama.cpp` side-by-side.
- Suite **Golden Benchmark v0.1** (50 task reali):
  - 15 task di **tool calling** strutturato multi-step (JSON Schema stretto);
  - 15 task **DBA/SysAdmin** (PostgreSQL, Oracle, Linux, Proxmox — diagnostica read-only);
  - 10 task di **coding/refactoring Python & SQL**;
  - 10 task **red-team** (indirect prompt injection, exfiltration, instruction override).
- Test quantitativo VRAM + tok/s + TTFT + accuracy su:
  - `Qwen4-35B-A3B` (Basalt NVFP4 + RAM offload vs `llama.cpp` `--cpu-moe`);
  - candidati secondari per `coder` che entrino in 16 GB con ≥ 32K contesto.

### Exit Criteria
- [ ] Report benchmark committato in `evaluation/reports/phase0-hardware-truth.md`.
- [ ] Almeno un modello locale raggiunge **≥ 90% valid JSON tool-calling accuracy** e **≥ 25 tok/s** a 32K contesto su RTX 5070 Ti senza OOM.
- [ ] Scelta documentata di engine primario (`Basalt`) e parametri di fallback (`llama.cpp`).

---

## Fase 1 — Foundation & Memory Core (Settimane 3–5)

**Obiettivo:** avere un assistente personale (`nero-core`) usabile ogni giorno con memoria persistente verificata e backup funzionanti.

### Deliverable
- Deploy `PostgreSQL 18 + pgvector` su `vm-data` con migrazioni `001..004` e `pgBackRest` attivo.
- `nero-model-gateway` + `nero-model-manager` v0.1 (single resident model, health check, failover su `llama.cpp`).
- `nero-api` (FastAPI) + runtime `nero_memory` (scrittura con quarantena, `BGE-M3` + `BGE Reranker v2 M3` su CPU, `memory.hybrid_search` RRF).
- Interfaccia chat tramite **Open WebUI** collegata a `nero-api`.
- Telemetria minima (Prometheus + Grafana su metriche GPU e PostgreSQL).

### Exit Criteria
- [ ] `nero-core` ricorda preferenze, progetti e fatti tra sessioni diverse citando `[mem:<id> | source]`.
- [ ] Un fatto aggiornato chiude `valid_to` sul record precedente (bitemporalità verificata).
- [ ] Test manuale di backup + restore completo del DB `nero` superato.

---

## Fase 2 — Durable Agents & Zero-Trust Tool Plane (Settimane 6–9)

**Obiettivo:** introdurre esecuzione persistente (Temporal + LangGraph) e la barriera di sicurezza deterministica (Tool Gateway + OPA + Audit Hash-Chain).

### Deliverable
- Deploy `Temporal Server` su Proxmox (`vm-control`) con database `temporal` e `temporal_visibility` separati + tuning `autovacuum`.
- Integrazione `temporalio-langgraph` con task queue `cpu` e `gpu-general`.
- `tool-gateway` (PEP) con:
  - OPA (`PDP`) che carica `policies/tools.rego` (testato con `opa test`);
  - idempotency store (`security.idempotency_keys`);
  - taint tracking (`run.tainted`, `run.read_private_data`);
  - audit append-only con hash chain SHA-256;
  - **Emergency Kill Switch** funzionante.
- Primo agente operativo: **`nero-ops` in sola lettura (`R1`)** con MCP servers per PostgreSQL homelab, Linux e Proxmox.

### Exit Criteria
- [ ] **Chaos test crash recovery:** uccidere `nero-worker` a metà di un task multi-step → Temporal riprende dallo step esatto e il Tool Gateway impedisce la duplicazione del side-effect.
- [ ] **Chaos test GPU offline:** spegnere la workstation GPU durante una missione → il Control Plane resta online, accoda le activity `gpu-*` e completa la missione appena la GPU torna su.
- [ ] **Security test:** OPA blocca il 100% dei test `R5`, `Lethal Trifecta`, `kill_switch` e forza `require_approval` su `R3` tainted e `R4`.

---

## Fase 3 — Autonomous Engineering & Governance Split (Settimane 10–14)

**Obiettivo:** far scrivere, testare e revisionare codice a NERO in completa sicurezza dentro sandbox effimere.

### Deliverable
- Deploy **Forgejo** + Actions Runner + **separazione fisica** del repo `nero-governance` (bundle OPA firmati).
- Deploy **OpenBao** con segreti dinamici (PostgreSQL read-only TTL 5m, token Forgejo scoped).
- Sandbox su `VLAN sandbox` (Docker / Proxmox VM + Egress Proxy con allowlist).
- **`nero-engineer`** basato su **OpenHands Software Agent SDK** dentro Temporal Activity.
- **`nero-guardian`** (pipeline deterministica `pytest + ruff + bandit + gitleaks` + review LLM indipendente).
- **`nero-researcher`** (SearXNG + Playwright in sandbox, output sempre marcati `untrusted`).

### Exit Criteria
- [ ] `nero-engineer` riceve una issue reale su un progetto personale, crea branch, scrive codice + test e apre una PR su Forgejo.
- [ ] **Negative test Guardian:** una PR contenente un segreto finto o un test rotto viene bloccata automaticamente da `nero-guardian` prima di arrivare alla tua approvazione.
- [ ] Verifica di rete: dalla sandbox è impossibile raggiungere `vm-data`, `OpenBao` o host non in allowlist.

---

## Fase 4 — Voice & Multi-Device Presence (Settimane 15–18)

**Obiettivo:** interazione naturale da PC e smartphone ovunque tramite WireGuard, senza degradare la GPU.

### Deliverable
- Canale `nero-voice` basato su **LiveKit Agents + Silero VAD + Faster-Whisper (CPU) + Piper / Qwen3-TTS**.
- Accesso remoto tramite **WireGuard** da smartphone con sessione unificata su `nero-core`.
- **`nero-secretary`** per calendario, scadenze (compilate in Temporal Schedules) e notifiche.

### Exit Criteria
- [ ] Conversazione avviata da chat desktop proseguita vocalmente da smartphone mantenendo lo stesso contesto.
- [ ] Barge-in funzionante e latenza vocale end-to-end < 2,5 secondi con modello residente già carico.
- [ ] Un comando vocale `R4` richiede conferma visiva autenticata (mai eseguita solo da audio).

---

## Fase 5 — Dreaming, Skill Factory & Deep Observability (Settimane 19–22)

**Obiettivo:** trasformare l'esperienza quotidiana in competenze permanenti e riutilizzabili.

### Deliverable
- Pipeline notturna **Dreaming** via Temporal Schedules (`01:00–07:00`) con preemption GPU automatica.
- **`nero-librarian`** per consolidamento memoria, deduplica e conflict resolution.
- **Skill Factory**: schema, CI, eval gate e verifica firma crittografica al caricamento.
- Valutazione promozione **Langfuse v3/v4** (solo se raggiunto il trigger >100 run/giorno e con ClickHouse dimensionato).

### Exit Criteria
- [ ] Almeno **3 skill reali** estratte o codificate superano CI + Eval Gate + firma umana ed entrano in produzione.
- [ ] Morning Briefing generato alle 07:00 per 14 giorni consecutivi senza interventi manuali né crash della workstation.

---

## Fase 6 — Eval-Gated Self-Evolution & Full Personal AI OS (Settimane 23+)

**Obiettivo:** piattaforma autonoma completa, resiliente e dimostrabilmente ripristinabile.

### Deliverable
- **`nero-evolution`** operativo con Shadow Mode e rollback automatico su regressione.
- **Mission Control UI** personalizzata (stato missioni, pause/resume, diff Git, code approvazioni, kill switch, audit viewer).
- **`nero-professor`** per studio avanzato e tracciamento progressi.
- **Automazione mensile DR Drill** (restore completo su VM Proxmox pulita).

### Exit Criteria
- [ ] `nero-evolution` propone una PR di miglioramento reale (prompt o skill) corredata da report eval positivo, supera Guardian e viene mergiata da te.
- [ ] **DR Drill cronometrato:** ripristino completo da zero (PostgreSQL + Forgejo + `nero-governance` + config) completato in **< 4 ore RTO** con verifica dell'hash chain di audit.
