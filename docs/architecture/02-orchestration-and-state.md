# 02 — Orchestration, Temporal + LangGraph & State Management

## 1. Il principio: un solo proprietario dello stato

L'errore più frequente nei sistemi multi-agente è sovrapporre la persistenza dell'orchestratore agentico (LangGraph), quella del workflow engine (Temporal) e quella del database applicativo (PostgreSQL). NERO risolve il problema alla radice con una separazione netta ([ADR-0001](../adr/0001-temporal-single-source-of-truth.md), [ADR-0002](../adr/0002-langgraph-inside-temporal.md)):

- **Temporal** governa *il ciclo di vita nel tempo*: persistenza, retry, timeout, backoff, attese umane (`Signals`), schedulazione (`Schedules`), routing verso CPU vs GPU (`Task Queues`).
- **LangGraph** governa *il ragionamento strutturato dentro una fase*: stato del grafo, routing condizionale tra nodi, loop *plan → act → observe → reflect*.
- **PostgreSQL `execution.*`** è un **read model CQRS** alimentato in modo idempotente per alimentare la dashboard Mission Control e le query storiche veloci.

---

## 2. Integrazione Temporal + LangGraph (`temporalio-langgraph`)

Con la disponibilità generale (GA, ottobre 2026) del pacchetto ufficiale `temporalio-langgraph`, ogni grafo LangGraph gira direttamente dentro Temporal:

- **Nodi non deterministici** (chiamate LLM, tool call via Tool Gateway, retrieval memoria, esecuzione OpenHands) vengono eseguiti come **Temporal Activities** con retry policy, heartbeat e timeout dedicati.
- **Logica di controllo** (transizioni di stato, budget check, routing tra nodi) gira in modo deterministico dentro il **Workflow**.
- **Nessun checkpointer LangGraph esterno** (`PostgresSaver`) è usato in produzione: lo stato del grafo è ricostruito deterministicamente dalla event history di Temporal.

### Pattern di riferimento

```python
from datetime import timedelta
from temporalio import workflow
from temporalio.common import RetryPolicy

@workflow.defn
class MissionWorkflow:
    def __init__(self) -> None:
        self._approved: bool | None = None
        self._paused: bool = False

    @workflow.signal
    def approve_gate(self, approved: bool) -> None:
        self._approved = approved

    @workflow.signal
    def set_paused(self, paused: bool) -> None:
        self._paused = paused

    @workflow.run
    async def run(self, mission: MissionInput) -> MissionResult:
        # Fase 1: Pianificazione (Child Workflow -> LangGraph nero-core)
        plan = await workflow.execute_child_workflow(
            PlanPhaseWorkflow.run,
            mission,
            id=f"{mission.id}-plan",
            task_queue="cpu",
        )

        # Fase 2: Ricerca / Riproduzione / Sviluppo (Child Workflows dedicati)
        for step in plan.steps:
            await workflow.wait_condition(lambda: not self._paused)
            await workflow.execute_child_workflow(
                ExecuteStepWorkflow.run,
                step,
                id=f"{mission.id}-step-{step.seq}",
                task_queue="cpu",
            )

        # Fase 3: Review indipendente (nero-guardian)
        review = await workflow.execute_child_workflow(
            GuardianReviewWorkflow.run,
            mission.id,
            id=f"{mission.id}-guardian",
            task_queue="cpu",
        )
        if not review.passed:
            return MissionResult(status="blocked_by_guardian", details=review)

        # Fase 4: Attesa approvazione umana (costo computazionale ZERO)
        await workflow.wait_condition(
            lambda: self._approved is not None,
            timeout=timedelta(days=7),
        )
        return MissionResult(status="approved" if self._approved else "rejected")
```

---

## 3. Gerarchia delle missioni e gestione dei limiti Temporal

Temporal impone limiti sani sulla storia di un singolo workflow (warning a ~10k eventi, limite duro a 50k eventi o 50 MB). Una missione autonoma di 12 ore con centinaia di tool call saturerebbe un workflow monolitico.

**Regole di progettazione in NERO:**

1. **Decomposizione gerarchica:** `MissionWorkflow` (coordinatore leggero) avvia **Child Workflows** per ogni fase (`Plan`, `Research`, `Engineering`, `GuardianReview`, `Briefing`).
2. **Payload snelli:** nessun file grande, log di build o dump SQL entra nella history di Temporal. Si passano solo **riferimenti immutabili** (`artifact_uri` + `sha256`) verso l'Artefact Store.
3. **`continue_as_new` automatico:** i workflow a lunga durata (es. loop iterativi di debugging o agenti monitor) invocano `workflow.continue_as_new(compacted_state)` superati 2.000 eventi o 10 MB di history.
4. **Heartbeat obbligatori sulle Activity lunghe:** ogni chiamata a OpenHands o a modelli locali invia heartbeat periodici con progresso e stato GPU, consentendo cancellazione pulita e preemption.

---

## 4. Task Queue Topology (Disaccoppiamento CPU / GPU)

```mermaid
flowchart LR
    TMP["Temporal Server"]
    TMP --> Q1["Queue: cpu<br/>(Proxmox vm-control)<br/>LangGraph routing, Tool Gateway, DB, RAG"]
    TMP --> Q2["Queue: sandbox<br/>(Proxmox sandbox host)<br/>OpenHands, Playwright, pytest"]
    TMP --> Q3["Queue: gpu-general<br/>(Workstation RTX 5070 Ti)<br/>Qwen4-35B-A3B inferenza"]
    TMP --> Q4["Queue: gpu-coder<br/>(Workstation RTX 5070 Ti)<br/>Finestre batch coding / benchmark"]
```

Questa topologia garantisce che:
- i worker GPU facciano **pull** dal Control Plane (nessuna porta in ingresso sulla workstation);
- la workstation possa essere spenta in qualunque momento senza fallire i workflow in corso (le activity su `gpu-*` usano `schedule_to_start_timeout` lungo, es. 24h, e `start_to_close_timeout` breve, es. 5 min con heartbeat);
- le chiamate interattive dell'utente possano usare una queue prioritaria (`gpu-interactive`) che segnala al `nero-model-manager` di drenare le attività batch al prossimo checkpoint.

---

## 5. Integrazione con OpenHands Software Agent SDK

`nero-engineer` usa l'**OpenHands Software Agent SDK** (`openhands.sdk`, `openhands.tools`, `openhands.workspace`, `openhands.agent_server`) incapsulato dentro una Temporal Activity dedicata (`run_engineering_session`):

- **Isolamento:** l'esecuzione avviene sempre in un `DockerWorkspace` / `RemoteWorkspace` su `VLAN sandbox` (mai sull'host).
- **LLM Routing:** `openhands.sdk.LLM` punta a `nero-model-gateway` (profilo `coder`), **non** direttamente al motore di inferenza né a chiavi API esterne.
- **Event Streaming & Checkpointing:** ogni step dell'OpenHands `Conversation` emette heartbeat verso Temporal e salva gli artefatti (diff, log test) nell'Artefact Store.
- **Budget enforcement:** il wrapper impone limiti duri su `max_iterations`, `max_wall_time` e `max_tokens`.

---

## 6. Idempotenza dei Side-Effect

Poiché Temporal garantisce semantica *at-least-once* sulle Activity in caso di crash o timeout di rete, **ogni tool call mutante (`R2`, `R3`, `R4`) è protetta da idempotenza nel Tool Gateway**:

```text
idempotency_key = sha256(workflow_id || ":" || activity_id || ":" || tool_name || ":" || canonical_json(args))
```

1. Prima di eseguire un tool mutante, il Tool Gateway tenta un `INSERT ... ON CONFLICT DO NOTHING` in `security.idempotency_keys` con stato `in_progress`.
2. Se la chiave esiste già in stato `completed`, restituisce direttamente il risultato salvato senza ripetere l'azione esterna.
3. Se la chiave esiste in stato `in_progress` con lease attivo, rifiuta il duplicato concorrente (retry safe).
4. I tool esterni idempotenti per natura (es. `git checkout -B`, `CREATE OR REPLACE`) restano comunque tracciati per audit completo.

---

## 7. Budget e Kill Switch operativi

Ogni `MissionWorkflow` e ogni agente nel proprio manifest (`agent.yaml`) trasporta un oggetto `RunBudget`:

| Metrica | Default conservativo | Azione al superamento |
|---|---|---|
| `max_wall_time` | 2h (6h per engineering) | Sospensione pulita + notifica admin |
| `max_llm_tokens` | 500k (2M per engineering) | Stop immediato + checkpoint stato |
| `max_tool_calls` | 100 (400 per engineering) | Stop immediato + richiesta estensione umana |
| `max_consecutive_errors` | 5 | Circuit breaker → escalation a `nero-core` / admin |
| `global_kill_switch` | `false` | Se `true`, Tool Gateway nega istantaneamente tutto tranne `R0` |
