# Runbook — Emergency Kill Switch & Incident Containment

**Objective:** Immediately halt all non-`R0` autonomous actions, revoke dynamic credentials, preserve forensic workflow state, and verify audit integrity.
**Target Containment Time:** < 60 seconds.

---

## 1. Activation Triggers

Trigger the Global Kill Switch immediately upon any of:
- runaway agent loop or abnormal tool-call spike;
- suspected indirect prompt injection or exfiltration attempt;
- audit hash-chain verification failure or unexpected OPA `deny` burst;
- unintended change against a homelab service or repository.

---

## 2. Immediate Containment Procedure (< 60s)

### Step 1 — Enable the Global Kill Switch (blocks all non-`R0` actions instantly)
```bash
# Via static Rust CLI (works even if Python control plane is impaired)
nero kill-switch --enable --reason "INC-YYYYMMDD: brief summary"

# Or via Mission Control API / UI one-click Kill Switch
curl -sS -X POST http://127.0.0.1:8000/api/v1/governance/kill-switch \
  -H "Content-Type: application/json" \
  -d '{"enabled": true, "reason": "INC-YYYYMMDD"}'
```

### Step 2 — Drain Workers (Keep Temporal Server Alive for Forensics)
```bash
ssh admin@vm-control "sudo systemctl stop nero-worker-cpu nero-worker-sandbox"
ssh admin@workstation-gpu "sudo systemctl stop nero-worker-gpu"
```

### Step 3 — Revoke All Dynamic OpenBao Leases
```bash
bao lease revoke -prefix database/creds/
bao lease revoke -prefix forgejo/creds/
```

### Step 4 — Halt Active Ephemeral Sandboxes
```bash
ssh admin@pve-host "for vmid in \$(qm list | awk '/sandbox-/{print \$1}'); do qm stop \$vmid; done"
```

---

## 3. Forensic Verification & Root Cause Analysis

1. **Verify cryptographic SHA-256 audit chain integrity:**
   ```sql
   SELECT * FROM security.verify_audit_chain();
   -- Must return: valid = true, broken_at_seq = NULL
   ```
2. **Inspect the last 100 security decisions:**
   ```sql
   SELECT seq_id, occurred_at, actor, run_id, tool_name, risk_class, tainted, decision, reason
   FROM security.audit_events
   ORDER BY seq_id DESC
   LIMIT 100;
   ```
3. **Inspect Temporal workflow history:** `temporal workflow show -w <workflow_id>`.
4. **Quarantine/review recent memory writes:**
   ```sql
   SELECT id, kind, trust, status, source_ref, left(content, 120)
   FROM memory.items
   WHERE recorded_at > now() - interval '24 hours'
   ORDER BY recorded_at DESC;
   ```

---

## 4. Controlled Recovery

1. Add the incident vector to the held-out red-team suite (`evaluation/held_out/security/`).
2. Patch policy/grants in `nero-governance` and verify `opa test policies/ -v` passes 100%.
3. Terminate the offending workflow (`temporal workflow terminate`).
4. Restart workers and re-enable normal operation only after verification.
