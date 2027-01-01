# PostgreSQL transaction left open
engine: postgresql
codes: idle_in_transaction
source: https://www.postgresql.org/docs/current/runtime-config-client.html
source: https://www.postgresql.org/docs/current/routine-vacuuming.html
---
## Meaning
A program opened a transaction and is doing nothing. Its locks stay, and vacuum cannot remove the rows deleted since then, so tables grow.

## Check
```sql
SELECT pid, usename, application_name, client_addr, now() - xact_start AS transaction_age, now() - state_change AS idle_for, left(query, 120) AS last_query FROM pg_stat_activity WHERE state LIKE 'idle in transaction%' ORDER BY xact_start
```

`application_name` and the last query usually tell which program it is.

## Fix
- Correct the program: commit or roll back before waiting for a user or for another service.
- End that one session with `pg_terminate_backend`. Its changes are undone, so it needs a yes.
- Set `idle_in_transaction_session_timeout` for the role of that program, so that it cannot happen again.

## False alarm
A person has a query tool open, or a dump is running between two tables.
