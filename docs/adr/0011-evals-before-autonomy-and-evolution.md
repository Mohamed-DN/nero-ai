# ADR-0011: Eval-First — nessuna autonomia o self-evolution senza regression gate

- **Stato:** Accepted
- **Data:** 2026-12-25

## Contesto
Senza una suite di valutazione riproducibile, è impossibile sapere se un nuovo modello LLM, una modifica ai prompt di un agente o una skill generata da `nero-evolution` migliorino realmente il sistema o introducano regressioni silenti su tool calling, accuratezza SQL e sicurezza.

## Decisione
- Introdurre la **Fase 0 (Eval-First)** prima di costruire l'orchestrazione autonoma, creando una golden suite iniziale di almeno 50 task reali (tool calling, DBA/ops, coding, red-team injection).
- Bloccare qualsiasi PR di `nero-evolution`, cambio prompt, promozione skill o cambio profilo modello che produca:
  - qualsiasi regressione sui test di sicurezza/injection (tolleranza 0%);
  - calo > 1% sulla golden suite di dominio.
- Supportare **Shadow Mode** per confrontare nuovi modelli/prompt sul traffico reale prima della promozione.

## Alternative scartate
- **"Vibe-based evaluation" manuale:** non scala, non intercetta regressioni sui casi limite e rende pericolosa l'auto-evoluzione.

## Conseguenze
- **Pro:** decisioni guidate da dati misurati, cambio modello sicuro ogni 6 mesi, self-evolution affidabile.
- **Contro:** investimento iniziale di 1–2 settimane nella curatela del dataset golden (che si ripaga enormemente nel tempo).
