# ADR-0008: Divieto di modelli abliterated ("Unbound") per agenti privilegiati e review

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
I modelli abliterated (come le varianti comunitarie "Unbound") rimuovono le direzioni interne di rifiuto. Sebbene la difesa primaria di NERO sia deterministica (Tool Gateway + OPA), gli agenti autonomi elaborano quotidianamente input non fidati (web, issue, repo esterni).

## Decisione
- **Vietare** modelli abliterated per `nero-guardian`, `nero-researcher`, `nero-secretary` e per qualsiasi agente che disponga di tool di scrittura o accesso a dati privati.
- Un modello abliterated può essere usato solo in sessioni isolate senza tool di scrittura, senza credenziali e senza egress (es. ricerca sicurezza o brainstorming offline).
- La sicurezza resta comunque garantita in modo deterministico da OPA e dal Tool Gateway anche su modelli standard.

## Alternative scartate
- **Usare un modello "Unbound" come default per Engineer, DBA e Guardian:** aumenta inutilmente la probabilità di esecuzione di indirect prompt injection e riduce l'affidabilità del reviewer.

## Conseguenze
- **Pro:** difesa in profondità intatta, maggiore affidabilità di `nero-guardian`.
- **Contro:** nessuna perdita funzionale su coding/DBA, dove i modelli open-weight standard (es. Qwen4) non soffrono falsi rifiuti rilevanti.
