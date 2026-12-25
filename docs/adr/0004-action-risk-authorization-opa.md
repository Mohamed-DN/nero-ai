# ADR-0004: Autorizzazione per azione × classe di rischio × taint valutata da OPA

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
Assegnare permessi statici per agente (es. "NERO Engineer ha livello L2") non protegge da prompt injection indiretta, abuso di parametri o esfiltrazione di dati privati (*Lethal Trifecta*).

## Decisione
- Ogni invocazione tool transita attraverso il **Tool Gateway (PEP)** che interroga **Open Policy Agent (PDP)** in modalità *fail-closed* (`default decision := "deny"`).
- La decisione (`allow`, `deny`, `require_approval`) è funzione di: `global_kill_switch`, `risk_class (R0–R5)`, `agent.autonomy (L0–L4)`, `target.environment`, `run.tainted`, `run.read_private_data`, `action.egress` e stato dei budget.
- `R5` (governance, policy, segreti) è permanentemente `deny` per ogni agente.
- La combinazione `run.read_private_data && run.tainted && action.egress` (*Lethal Trifecta*) produce sempre `deny`.

## Alternative scartate
- **Guardrail nel system prompt dell'LLM:** facilmente aggirabili via prompt injection.
- **Check `if/else` sparsi in Python:** non auditabili, difficili da testare isolatamente e vulnerabili a modifiche del codice applicativo.

## Conseguenze
- **Pro:** sicurezza deterministica, policy testabili con `opa test`, audit uniforme.
- **Contro:** ogni nuovo tool deve dichiarare esplicitamente la propria `risk_class`, `egress` e JSON Schema prima di essere utilizzabile.
