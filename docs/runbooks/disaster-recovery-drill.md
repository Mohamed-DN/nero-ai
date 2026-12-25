# Runbook — Disaster Recovery Drill (Target RTO < 4h, RPO < 5m)

**Frequenza:** mensile (automatizzato su VM Proxmox effimera di test).
**Principio:** un backup mai testato con un restore reale su ambiente pulito non è considerato valido.

---

## 1. Perimetro del ripristino

Per ricostruire completamente NERO AI su hardware pulito servono esattamente **4 sorgenti**:
1. **pgBackRest repository** (full/diff + archivio WAL continuo di PostgreSQL 18: `nero`, `temporal`, `forgejo`).
2. **Restic repository cifrato** (`nero-governance`, Artefact Store, snapshot OpenBao cifrato, configurazioni Ansible/Compose).
3. **Chiavi di sblocco off-line** (password manager / backup cartaceo cifrato: unseal keys OpenBao, passphrase Restic, chiave privata firma skill).
4. **Immagini/pesi LLM** (non è necessario includerli nel backup: riscaricabili da Hugging Face / mirror locale tramite hash nel `models.registry`).

---

## 2. Procedura del Drill Mensile

### Step 1 — Provisioning VM pulita di test (00:00 – 00:30)
Avvia una VM isolata su Proxmox (`vm-dr-test`, senza accesso alla rete `core` di produzione) tramite playbook Ansible base.

### Step 2 — Restore PostgreSQL 18 con Point-In-Time Recovery (00:30 – 01:30)
```bash
# Arresta PostgreSQL sulla VM di test e ripristina l'ultimo stato consistente
sudo systemctl stop postgresql
sudo -u postgres pgbackrest --stanza=nero-prod --delta restore
sudo systemctl start postgresql
```

Verifiche post-restore DB:
```sql
-- 1. Controllo integrità schemi e conteggi
SELECT count(*) AS memory_items FROM memory.items WHERE deleted_at IS NULL;
SELECT count(*) AS active_skills FROM skills.registry WHERE status = 'active';

-- 2. Verifica integrità catena crittografica di audit
SELECT * FROM security.verify_audit_chain();

-- 3. Verifica funzionalità ricerca ibrida RRF (pgvector + FTS)
EXPLAIN ANALYZE
SELECT * FROM memory.items
WHERE status = 'active' AND valid_to IS NULL
LIMIT 10;
```

### Step 3 — Restore Restic (Artefact Store, Forgejo, Governance) (01:30 – 02:15)
```bash
export RESTIC_REPOSITORY="s3:..."
restic snapshots --latest 5
restic restore latest --target /srv/nero-dr-restore
```
Verifica integrità:
- `opa test /srv/nero-dr-restore/nero-governance/policies/` → **100% pass**.
- Controllo SHA-256 di 20 artefatti campionati tra `memory`/`execution` e `/srv/nero-dr-restore/artifacts/`.

### Step 4 — Smoke Test Funzionale (02:15 – 03:00)
1. Avvia `Temporal Server` e `nero-api` contro il DB ripristinato in isolamento.
2. Verifica che le ultime missioni concluse risultino leggibili in `execution.runs`.
3. Verifica che la signature verification delle skill attive passi contro la chiave pubblica in `nero-governance`.

### Step 5 — Report & Cleanup (03:00 – 03:15)
- Registra tempo totale (`RTO misurato`), timestamp ultimo WAL (`RPO misurato`) ed eventuali problemi in `docs/dr-reports/YYYY-MM.md`.
- Distruggi `vm-dr-test`.

---

## 3. Criteri di successo del Drill

- [ ] `RTO misurato < 4 ore`
- [ ] `RPO misurato < 5 minuti` (ultimo WAL applicato)
- [ ] `security.verify_audit_chain()` restituisce `valid = true`
- [ ] `opa test` supera il 100% dei test dopo il restore
- [ ] Zero credenziali o segreti in chiaro trovati nei log del drill
