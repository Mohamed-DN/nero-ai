# Runbook — Monthly Disaster Recovery Drill (Target RTO < 4h, RPO < 5m)

**Cadence:** Monthly automated drill onto a clean ephemeral Proxmox VM.
**Rule:** An untested backup does not exist.

---

## 1. Recovery Inputs

Full bare-metal reconstruction of NERO AI v3 requires exactly **4 sources**:
1. **pgBackRest repository** (PostgreSQL 18 full/diff + continuous WAL archive covering `nero`, `temporal`, `temporal_visibility`, `forgejo`).
2. **Client-encrypted Restic repository** (`nero-governance`, Artefact Store, encrypted OpenBao snapshots, Ansible/Compose configs).
3. **Offline recovery keys** (password manager / encrypted physical backup: OpenBao unseal keys, Restic passphrase, admin skill-signing key).
4. **LLM weights** (excluded from backups; re-verified via SHA-256 in `models.registry`).

---

## 2. Monthly Drill Steps

### Step 1 — Provision Isolated Test VM (`00:00 – 00:30`)
Spin up `vm-dr-test` on an isolated Proxmox bridge (zero route to live `VLAN core`) using base Ansible playbooks.

### Step 2 — PostgreSQL 18 PITR Restore (`00:30 – 01:30`)
```bash
sudo systemctl stop postgresql
sudo -u postgres pgbackrest --stanza=nero-prod --delta restore
sudo systemctl start postgresql
```
Verify as non-superuser `nero_runtime`:
```sql
SELECT * FROM security.verify_audit_chain();
SELECT count(*) AS active_memories FROM memory.items WHERE status = 'active';
SELECT count(*) AS active_skills FROM skills.registry WHERE status = 'active';
```

### Step 3 — Restic Restore & Policy Verification (`01:30 – 02:15`)
```bash
restic restore latest --target /srv/nero-dr-restore
opa test /srv/nero-dr-restore/nero-governance/policies/ -v
```

### Step 4 — Smoke Test & Cleanup (`02:15 – 03:00`)
- Boot `nero-tool-gateway`, `Temporal`, and `nero-api` against the restored database in isolation.
- Verify `/api/v1/audit/verify` returns `valid: true` and `/api/v1/overview` loads cleanly.
- Record measured RTO/RPO in `docs/dr-reports/YYYY-MM.md` and destroy `vm-dr-test`.

---

## 3. Drill Acceptance Criteria

- [ ] Measured **RTO < 4 hours** and **RPO < 5 minutes**
- [ ] `security.verify_audit_chain()` returns `valid = true`
- [ ] Non-superuser `nero_runtime` enforces `FORCE ROW LEVEL SECURITY` on `memory.items`
- [ ] `opa test` passes 100% after restore
- [ ] Zero plaintext secrets in drill logs
