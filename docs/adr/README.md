# Architecture Decision Records (ADR)

Ogni decisione strutturale rilevante di **NERO AI** è registrata qui con contesto, decisione, alternative scartate e conseguenze.

| ID | Titolo | Stato |
|---|---|---|
| [ADR-0001](0001-temporal-single-source-of-truth.md) | Temporal come Single Source of Truth dell'esecuzione (CQRS su PostgreSQL) | Accepted |
| [ADR-0002](0002-langgraph-inside-temporal.md) | Esecuzione di LangGraph dentro Temporal senza checkpointer separato | Accepted |
| [ADR-0003](0003-agents-as-declarative-manifests.md) | Agenti definiti come manifest dichiarativi versionati (Agents as Data) | Accepted |
| [ADR-0004](0004-action-risk-authorization-opa.md) | Autorizzazione per azione × classe di rischio × taint valutata da OPA | Accepted |
| [ADR-0005](0005-separate-governance-repository.md) | Separazione fisica del repository `nero-governance` | Accepted |
| [ADR-0006](0006-single-resident-gpu-model-and-batch-swap.md) | Modello primario residente su 16 GB VRAM + swap solo in finestre batch | Accepted |
| [ADR-0007](0007-unified-bitemporal-memory-engine.md) | Motore di memoria unificato bitemporale con quarantena, `halfvec` e RLS | Accepted |
| [ADR-0008](0008-no-abliterated-models-for-privileged-agents.md) | Divieto di modelli abliterated ("Unbound") per agenti privilegiati e review | Accepted |
| [ADR-0009](0009-progressive-stack-promotion-triggers.md) | Stack progressivo a 3 tier con promotion trigger quantitativi | Accepted |
| [ADR-0010](0010-strict-personal-corporate-isolation.md) | Isolamento tecnico assoluto tra piattaforma personale e ambienti aziendali | Accepted |
| [ADR-0011](0011-evals-before-autonomy-and-evolution.md) | Eval-First: nessuna autonomia o self-evolution senza regression gate | Accepted |
| [ADR-0012](0012-mcp-gateway-streamable-http-two-hop-auth.md) | MCP Gateway centralizzato su Streamable HTTP con sicurezza Two-Hop OAuth 2.1 | Accepted |
