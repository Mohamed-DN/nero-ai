# ADR-0005: Separazione fisica del repository `nero-governance`

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
NERO include un agente di auto-miglioramento (`nero-evolution`) e un agente di coding (`nero-engineer`) capaci di creare branch e PR sul codice della piattaforma. Se policy OPA, permessi e chiavi pubbliche vivessero nello stesso repository, un errore umano in review o un bug CI potrebbe consentire all'agente di alterare le proprie restrizioni.

## Decisione
- In produzione, tutte le policy OPA, la matrice di autonomia e le chiavi pubbliche di firma skill vivono in un repository separato (`nero-governance`) sotto una diversa organizzazione Forgejo (`nero-admin`).
- Nessun token di servizio NERO possiede permessi di scrittura (neppure apertura PR) su `nero-governance`.
- OPA carica esclusivamente **bundle firmati** pubblicati da `nero-governance`.

## Alternative scartate
- **CODEOWNERS sullo stesso repo `nero-ai`:** protezione più debole e dipendente da configurazioni di piattaforma facilmente aggirabili da token con scope ampio.

## Conseguenze
- **Pro:** separazione dei poteri fisica e verificabile.
- **Contro:** gestire due repository durante modifiche che toccano sia un nuovo tool sia la relativa policy.
