# Runbook — Emergency Kill Switch & Incident Containment

**Scopo:** fermare istantaneamente qualsiasi agente fuori controllo, revocare i lease attivi e preservare prove forensi integre.
**Tempo target di contenimento:** < 60 secondi.

---

## 1. Quando attivarlo

Attiva immediatamente il Kill Switch in uno qualsiasi di questi casi:
- comportamento anomalo o loop di tool call su un agente;
- sospetta prompt injection riuscita o tentativo di esfiltrazione;
- alert di violazione hash-chain audit o picco anomalo di `deny` OPA;
- modifica imprevista su un repository o servizio homelab.

---

## 2. Procedura immediata (< 60 secondi)

### Step 1 — Attiva il Global Kill Switch sul Tool Gateway
Blocca istantaneamente **tutte le tool call tranne `R0`** (anche per workflow già in esecuzione):

```bash
# Via CLI admin (autenticata con chiave admin)
nero-admin kill-switch enable --reason "INC-YYYYMMDD: descrizione breve"

# Alternativa diretta su vm-control (fallback se API irraggiungibile)
ssh admin@vm-control "curl -sS -X POST https://127.0.0.1:8443/admin/kill-switch -H 'X-Admin-Token: ...' -d '{\"enabled\":true}'"
```

### Step 2 — Congela i Worker Temporal (preserva lo stato per l'analisi!)
Non uccidere il server Temporal: ferma solo i worker così lo stato esatto resta ispezionabile nella event history:

```bash
ssh admin@vm-control "sudo systemctl stop nero-worker-cpu nero-worker-sandbox"
ssh admin@workstation-gpu "sudo systemctl stop nero-worker-gpu"
```

### Step 3 — Revoca tutti i lease dinamici su OpenBao
Invalida immediatamente qualsiasi credenziale DB/Git temporanea emessa negli ultimi 5 minuti:

```bash
bao lease revoke -prefix database/creds/
bao lease revoke -prefix forgejo/creds/
```

### Step 4 — Isola eventuali Sandbox attive
```bash
# Taglia egress proxy o ferma container/VM sandbox
ssh admin@pve-host "for vmid in \$(qm list | awk '/sandbox-/{print \$1}'); do qm stop \$vmid; done"
```

---

## 3. Verifica forense & Root Cause Analysis

1. **Verifica integrità audit log:**
   ```sql
   SELECT * FROM security.verify_audit_chain();
   ```
   Deve restituire `valid = true` e `broken_at_seq IS NULL`.
2. **Ispeziona le ultime 100 azioni:**
   ```sql
   SELECT seq_id, occurred_at, agent_name, run_id, tool_name, risk_class, tainted, decision, reason
   FROM security.audit_events
   ORDER BY seq_id DESC
   LIMIT 100;
   ```
3. **Analizza la Temporal Event History** del `run_id` incriminato tramite Temporal UI / `temporal workflow show -w <workflow_id>` per individuare il dato/prompt che ha innescato il comportamento.
4. **Controlla la memoria scritta di recente:**
   ```sql
   SELECT id, kind, trust, status, source_ref, left(content, 120)
   FROM memory.items
   WHERE recorded_at > now() - interval '24 hours'
   ORDER BY recorded_at DESC;
   ```
   Metti in quarantena o elimina eventuali memorie contaminate.

---

## 4. Ripristino controllato

1. Aggiungi il caso d'attacco/errore alla suite `evaluation/security/` (red-team regression).
2. Aggiorna la policy OPA in `nero-governance` (con test in `tools_test.rego`).
3. Termina i workflow incriminati in Temporal (`temporal workflow terminate`).
4. Riavvia i worker e disattiva il Kill Switch solo dopo verifica:
   ```bash
   nero-admin kill-switch disable --reason "Root cause risolta e test aggiunti"
   ```
