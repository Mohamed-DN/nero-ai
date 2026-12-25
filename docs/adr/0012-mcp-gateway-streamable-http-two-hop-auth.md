# ADR-0012: MCP Gateway centralizzato su Streamable HTTP con sicurezza Two-Hop OAuth 2.1

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
Lo standard Model Context Protocol (MCP) è evoluto da `stdio` locale a **Streamable HTTP** per server remoti. Esporre server MCP direttamente agli agenti introduce rischi di token passthrough, DNS rebinding, credenziali troppo ampie e impossibilità di applicare policy uniformi o idempotenza.

## Decisione
- Nessun agente si connette direttamente a un server MCP: tutto il traffico passa attraverso `apps/tool-gateway` (MCP Gateway / PEP).
- I server MCP remoti usano **Streamable HTTP** con validazione stretta dell'header `Origin`, payload size limits e autenticazione **OAuth 2.1** conforme a **RFC 9728** (Protected Resource Metadata) e **RFC 8707** (Resource Indicators per impedire il token passthrough).
- I server MCP locali sensibili girano isolati in container/sandbox e ricevono credenziali a breve TTL solo dal Tool Gateway tramite **OpenBao**.

## Alternative scartate
- **Connessione diretta agente → MCP server con API key statiche:** viola il principio del privilegio minimo, aggira OPA e impedisce il taint tracking centralizzato.

## Conseguenze
- **Pro:** un unico punto per OPA, audit hash-chain, idempotenza, kill switch e metriche.
- **Contro:** il Tool Gateway diventa un componente critico (mitigato da architettura stateless + health check + fail-closed).
