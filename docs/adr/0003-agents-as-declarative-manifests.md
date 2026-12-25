# ADR-0003: Agenti definiti come manifest dichiarativi versionati (Agents as Data)

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
Implementare 11 agenti come 11 pacchetti Python indipendenti dal giorno 1 moltiplica codice duplicato, superfici di bug, prompt non versionati e difficoltà nel governare permessi e budget.

## Decisione
- Un agente è definito da un manifest dichiarativo (`agents/<name>/agent.yaml`) validato da JSON Schema (`agents/schema/agent.schema.json`), contenente: ruolo, profilo modello (mai nome modello hardcoded), prompt, elenco tool consentiti, scope memoria read/write, livello di autonomia, budget e suite eval.
- Un unico runtime condiviso (`packages/nero_agents`) istanzia qualunque agente a partire dal suo manifest.
- Si parte con **4 archetipi core** (`core`, `ops`, `engineer`, `guardian`), espandendo il roster progressivamente tramite nuovi manifest.
- `Voice` è modellato come canale I/O verso `nero-core`, non come agente.

## Alternative scartate
- **Una classe Python custom per ciascuno degli 11 agenti:** alto debito tecnico iniziale e permessi sparsi nel codice.

## Conseguenze
- **Pro:** diff Git leggibili, governance centralizzata, facilità di aggiunta/deprecazione agenti, test automatici sullo schema.
- **Contro:** comportamenti molto specializzati (es. OpenHands in `nero-engineer`) richiedono tool/activity dedicati richiamati dal manifest.
