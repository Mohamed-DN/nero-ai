# OPA Governance Policies (Reference Blueprint)

> [!CAUTION]
> **Separazione obbligatoria in produzione ([ADR-0005](../docs/adr/0005-separate-governance-repository.md)):**
> Questi file sono inclusi in `nero-ai` come riferimento architetturale. In produzione **devono** essere spostati in un repository separato (`nero-governance`) su cui nessun token di NERO possiede permessi di scrittura, e distribuiti ad OPA come **bundle firmati**.

## Contenuto

- [tools.rego](tools.rego) — Policy principale del **Tool Gateway (PEP)** (`package nero.tools`, sintassi OPA v1):
  - Default `deny` (*fail-closed*);
  - Blocco globale tramite `input.system.kill_switch` (consente solo `R0`);
  - Blocco assoluto `R5` (governance/policy/segreti) per qualunque agente;
  - Blocco della **Lethal Trifecta** (`read_private_data && tainted && action.egress`);
  - Controllo budget esauriti (`budget_exceeded`);
  - Divieto di modelli abliterated su `guardian` e azioni `R2+`;
  - Matrice `R0–R4` × `L0–L4` × `tainted` × `target.environment`.
- [tools_test.rego](tools_test.rego) — Suite di unit test OPA che verifica ogni invariante di sicurezza.

## Esecuzione dei test

```bash
opa test policies/ -v
```
