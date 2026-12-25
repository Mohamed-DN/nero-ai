# ADR-0010: Isolamento tecnico assoluto tra piattaforma personale e ambienti aziendali

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
Una piattaforma AI autonoma self-hosted accumula memoria permanente, log di esecuzione, artefatti e backup cifrati su infrastruttura privata. L'ingresso anche accidentale di credenziali, schemi DB o documentazione riservata aziendale creerebbe gravi rischi di sicurezza, conformità e responsabilità contrattuale.

## Decisione
- Imporre un **air-gap tecnico e organizzativo**:
  1. nessuna connessione VPN, route di rete o proxy tra Proxmox/Workstation NERO e reti aziendali;
  2. nessuna credenziale, certificato, dump SQL o documento aziendale importato in memoria, Forgejo o OpenBao;
  3. filtro/classificatore in ingestion che blocca contenuti con marker riservati o domini aziendali.
- NERO opera esclusivamente su progetti personali, laboratori self-hosted (PostgreSQL/Oracle homelab) e materiale pubblico/studio.

## Alternative scartate
- **Separazione solo logica tramite tag `scope: work`:** insufficiente di fronte a bug di configurazione, backup condivisi o prompt injection.

## Conseguenze
- **Pro:** zero rischio di data leak aziendale, libertà totale di sperimentazione nel homelab.
- **Contro:** nessuno per l'obiettivo della piattaforma personale.
