# ADR-0002: Esecuzione di LangGraph dentro Temporal senza checkpointer separato

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
LangGraph fornisce un modello espressivo per il ragionamento agentico (`StateGraph`, routing condizionale, loop *plan-act-observe*), ma da solo non garantisce durabilità di classe enterprise né scheduling distribuito CPU/GPU. Dal 30 ottobre 2026 l'integrazione ufficiale Python `temporalio-langgraph` è in General Availability.

## Decisione
- Eseguire i grafi LangGraph direttamente dentro Temporal tramite `temporalio-langgraph`.
- Mappare tutti i nodi non deterministici (LLM, tool call, retrieval, sandbox) come **Temporal Activities** con retry policy e heartbeat propri.
- **Non** configurare `PostgresSaver` o altri checkpointer LangGraph in produzione: la durabilità è affidata esclusivamente a Temporal.

## Alternative scartate
- **LangGraph standalone con `PostgresSaver`:** gestione fragile dei worker crash, nessun routing nativo tra queue CPU e GPU, nessun Signal distribuito.
- **Temporal puro senza LangGraph:** codice di orchestrazione troppo verboso per cicli agentici iterativi e routing dinamico.

## Conseguenze
- **Pro:** un solo meccanismo di persistenza e replay; debugging unificato nella Temporal UI.
- **Contro:** vincolo a mantenere la logica inline del workflow strettamente deterministica (niente `datetime.now()` o I/O diretto nei nodi inline).
