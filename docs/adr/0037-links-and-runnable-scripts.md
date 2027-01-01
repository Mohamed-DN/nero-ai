# ADR-0037: Links Between Documents and Scripts That Can Run

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0034](0034-sentinel-diagnosis-notes-and-approvals.md), [ADR-0035](0035-library-of-scripts-and-procedures.md), [ADR-0036](0036-work-and-personal-memory.md)

## Context
The library finds the operator's notes and scripts, but each one stands alone. The operator wants folders and a cloud of linked documents, as in Obsidian, and a register of scripts that NERO can run. An earlier project kept such scripts in MongoDB.

## Decision
1. **PostgreSQL stays the only source.** No MongoDB, as in ADR-0025. The register is the library itself: what a script asks for and whether it only reads is worked out from its text.
2. **Links are read from the texts:** `[[note]]`, Markdown links, `-- Runbook: path`, `@script` and `\i script`. A name leads to a file in the same folder, then to one of the library folder, then to a unique name in the same area. A name that fits two files leads nowhere.
3. **A link cannot cross areas.** Both ends carry the area in their foreign key, and row security covers the table. A work note that names a personal file shows only the name that it holds itself.
4. **Search adds linked documents:** up to two parts of documents linked to the first two results, the closest to the question.
5. **Values travel apart from the text.** `&owner`, `:owner` and `:'owner'` become bound values. A script that asks for the name of a table or column cannot be bound, so NERO does not run it.
6. **A script that only reads runs at once,** from the Knowledge page with the admin token or from a chat. The SQL guard looks at each statement again before it runs. PostgreSQL gets a read-only transaction for each one, Oracle a read-only transaction in its own process. Limits: 15 seconds for a statement, 60 for the script, 200 rows.
7. **A script that changes something waits for the operator's yes.** The request holds the exact statements and values, so a file changed later changes nothing. It runs with a second account of that database, which the operator adds. Without it NERO changes nothing. It stops at the first error.
8. **The chat cannot write its own statements.** It can only name a script of the library. Only work scripts run, because the databases are work.
9. **Scripts for the Diagnostics or Tuning Pack** run only from the page, after the operator confirms the licence.
10. **Runs are noted** with script, database and outcome, without values or answers.

## Measured
- 55 questions on 477 documents, 8,000 characters of context: the right document was there 49 times, and 51 with linked documents. The set is small and the weights were tuned on it.
- Two public folders of 1,706 documents gave 4,265 links.

## Limits
- A script that calls other files runs only if those files just shape the output. `DBMS_*` packages other than `DBMS_XPLAN` count as a change.
- A function written by someone else can hide an action behind a `SELECT`. In PostgreSQL the read-only transaction stops its writes. In Oracle the rights of the reading account are the limit, so it must have no others.
- What a statement of a changing script already committed stays when a later one fails.

## Rollback
Run the statements at the top of migration 014 and deploy the previous version. Only the list of past runs is lost. Remove `change_username` and `change_credential_ref` from the registered databases first: the previous version does not know them.
