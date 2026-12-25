# 01 — System Overview & Trust Boundaries

## 1. Architettura a 6 piani

NERO AI separa rigidamente le responsabilità in sei piani indipendenti, con confini di fiducia (*trust boundaries*) applicati a livello di rete, identità e policy:

| Piano | Stato operativo | Responsabilità | Posizione fisica |
|---|---|---|---|
| **Interaction Plane** | On-demand | Chat Web, Mission Control, CLI, Voice Gateway, Notifiche | Proxmox (`vm-control`) + client remoti via WireGuard |
| **Control Plane** | Always-on 24/7 | API HTTP/WS, Temporal Server, Worker CPU, Orchestrazione LangGraph | Proxmox (`vm-control`) |
| **Tool & Policy Plane** | Always-on 24/7 | Tool/MCP Gateway (PEP), OPA (PDP), Approval Service, Sandbox effimere | Proxmox (`vm-control` + `VLAN sandbox`) |
| **Intelligence Plane** | On-demand / Batch | Model Gateway, GPU Lease Manager, Basalt, llama.cpp, Worker `gpu-*` | Workstation RTX 5070 Ti 16 GB (`VLAN gpu`) |
| **Data & Governance Plane** | Always-on 24/7 | PostgreSQL 18, Artefact Store, Forgejo (`nero-ai`), Governance Repo (`nero-governance`) | Proxmox (`vm-data` + `vm-sec`) |
| **Security & Observability** | Always-on 24/7 | OpenBao, Audit Hash-Chain, OpenTelemetry, Prometheus/Grafana, Langfuse (Fase 5) | Proxmox (`vm-sec` + `vm-obs`) |

---

## 2. Trust Boundaries (Confini di fiducia)

Nessun componente si fida implicitamente di un piano diverso dal proprio:

```mermaid
flowchart TB
    subgraph Z0["Zone 0: Untrusted External World"]
        INET["Internet / Web / Paper / Email / Repo Esterni"]
    end

    subgraph Z1["Zone 1: Ephemeral Sandbox (VLAN sandbox)"]
        SBX["OpenHands Container / VM<br/>Browser Playwright<br/>Skill Execution Runtime"]
        EGR["Egress Proxy (Allowlist + Logging)"]
    end

    subgraph Z2["Zone 2: Control & Tool Plane (VLAN core)"]
        API["nero-api"]
        TMP["Temporal + Workers"]
        TGW["Tool Gateway (PEP) + OPA (PDP)"]
    end

    subgraph Z3["Zone 3: Intelligence Plane (VLAN gpu)"]
        GPU["Model Gateway + Basalt / llama.cpp"]
    end

    subgraph Z4["Zone 4: Crown Jewels (VLAN mgmt & data)"]
        PG[("PostgreSQL 18 + Audit")]
        BAO["OpenBao (Secrets)"]
        GOV["nero-governance Repo (Signed)"]
    end

    INET <--> EGR
    EGR <--> SBX
    TGW -->|"comandi autorizzati + credenziali TTL breve"| SBX
    TMP -->|"richieste inferenza (no segreti)"| GPU
    TMP -->|"proposta tool call"| TGW
    TGW -->|"leggi bundle firmato"| GOV
    TGW -->|"richiedi lease dinamico"| BAO
    TGW -->|"append audit"| PG
    API --> TMP
```

### Regole inviolabili dei confini

1. **La Sandbox (`Zone 1`) non vede mai `Zone 4`**: nessuna route di rete verso PostgreSQL di produzione, OpenBao o Proxmox API. Comunica solo con il Tool Gateway o verso Internet filtrato dall'Egress Proxy.
2. **L'Intelligence Plane (`Zone 3`) è stateless e privo di segreti**: la workstation GPU riceve prompt già filtrati/sanitizzati e restituisce completamenti o proposte di tool call. Non ha accesso diretto a database, Git o infrastruttura.
3. **Il Control Plane (`Zone 2`) non esegue azioni esterne dirette**: ogni side-effect passa attraverso il Tool Gateway (`PEP`) che interroga OPA (`PDP`) e logga in `Zone 4`.
4. **Isolamento aziendale assoluto**: non esiste alcuna route, VPN, credenziale o cartella sincronizzata verso ambienti aziendali/corporate ([ADR-0010](../adr/0010-strict-personal-corporate-isolation.md)).

---

## 3. Contratti tra componenti

Tutti i confini tra piani parlano contratti tipizzati e versionati:

| Confine | Protocollo | Autenticazione | Formato |
|---|---|---|---|
| Client → `nero-api` | HTTPS / WSS su WireGuard | OIDC / JWT personale + mTLS opzionale | JSON (Pydantic v2) |
| `nero-api` / Workers ↔ Temporal | gRPC (TLS) | mTLS interno | Protobuf / Pydantic payload |
| Workers → `nero-model-gateway` | HTTP/TLS | Bearer token interno per servizio | OpenAI Chat Completions API |
| Workers → `tool-gateway` | HTTP/TLS | Token run-scoped con `run_id`, `agent_id`, `taint` | JSON-RPC / REST tipizzato |
| `tool-gateway` → MCP Servers | **MCP Streamable HTTP** | **OAuth 2.1 + RFC 8707 Resource Indicator** | JSON-RPC 2.0 + JSON Schema |
| `tool-gateway` → OpenBao | HTTPS | AppRole / JWT auth + policy per-tool | Dynamic Secret Lease |
| Servizi → Observability | OTLP (gRPC/HTTP) | Rete `VLAN core` isolata | OpenTelemetry Traces/Metrics/Logs |

---

## 4. Resilienza a guasti parziali (Failure Modes)

| Componente down | Comportamento atteso di NERO |
|---|---|
| **Workstation GPU spenta / crash** | Control Plane, memoria, UI, scheduler e notifiche restano 100% online. Le activity su queue `gpu-*` attendono in Temporal senza errori fatali; opzionale Wake-on-LAN. |
| **Crash di un worker Python** | Temporal riprende l'esecuzione dall'ultimo checkpoint registrato; il Tool Gateway blocca eventuali duplicati grazie alla `idempotency_key`. |
| **Basalt crash / bug su nuovo modello** | `nero-model-gateway` attiva automaticamente il fallback `llama.cpp` dopo 2 health-check falliti e registra un alert su Grafana. |
| **OPA irraggiungibile** | **Fail-closed (`deny`)**: nessuna tool call viene eseguita finché il PDP non torna sano. |
| **OpenBao sigillato / down** | Le azioni che richiedono segreti falliscono in sicurezza; conversazione locale e memoria già autorizzate restano fruibili. |
| **Internet assente** | Completamente operativo offline (modelli locali, memoria locale, Forgejo locale, Proxmox locale). |
