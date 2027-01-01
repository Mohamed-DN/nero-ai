# ADR-0034: Sentinel Diagnosis, Repair Notes and Approvals

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0030](0030-sentinel-alerts-telegram-and-daily-report.md)

## Context
An alert says what was measured. The operator also wants to know whether it is real, why it happened and what to do. A language model helps with that, but it can be wrong, it can be led by text in a log, and it must not touch a database.

## Decision
1. **Facts first.** Before the model is asked, the check is repeated and the program lists numbered facts: the alert, the new result, the last reading, the course of the value and earlier alerts of the same kind.
2. **A measurement wins over the model.** If the repeated check still fails, the alert is real. If it passes, it is over. The model may explain it, not overrule it. Only an alert that cannot be measured again, such as a log line, can be judged by the model, and only when it names the facts it rests on.
3. **Nothing happens by itself.** A diagnosis closes, silences and runs nothing. Each proposed statement is marked as reading or changing by the SQL guard, and as copied from a note or written by the model.
4. **It works without a model.** Then it holds the repeated check, the facts and the matching note.
5. **Repair notes are written for this project** from the public PostgreSQL and Oracle documentation, each with its sources. They ship with the program. The operator adds their own, which are kept in `knowledge.documents`.
6. **Search goes by error code first,** then joins words and vectors by reciprocal rank fusion. Vectors come from the configured embedding model and live in PostgreSQL. Without that model, search goes by words only, and the page says so.
7. **Chat reads, and asks before it changes.** `databases_list`, `alerts_list`, `notes_search`, `alert_read` and `database_read` read. `change_propose` files a request with one typed change out of five: acknowledge or resolve an alert, check or remove a database, save a note. It runs once, after an approval with the admin token, within 24 hours and never with the kill switch on.
8. **Text from outside is marked.** Log lines and messages of databases taint the conversation, and a request made after reading them says so. Hosts, accounts and secret names never reach the model.

## Alternatives
- **Repairs or SQL run by the model:** one wrong line or one planted log message would be enough to lose data.
- **Approval of a free text:** what runs could then differ from what was read.
- **A separate vector database as the source:** two stores that can disagree, for a few hundred notes.

## Consequences
- A small model gives poor texts, but cannot turn a failing check into a false alarm.
- Search always returns the nearest notes, also for a question that has nothing to do with them.
- A diagnosis takes as long as the model. One runs at a time.
- PostgreSQL statements of the notes run in CI against PostgreSQL 19, Oracle ones against Oracle Free. Data Guard, RAC and ASM were not available to try.
- **Rollback:** deploy the previous version. It ignores what migration 011 added; the migration file holds the statements that remove it.
