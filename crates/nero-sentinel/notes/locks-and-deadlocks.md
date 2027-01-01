# PostgreSQL sessions waiting on a lock, deadlocks
engine: postgresql
codes: blocked_sessions, DEADLOCK_DETECTED
source: https://www.postgresql.org/docs/current/explicit-locking.html
source: https://www.postgresql.org/docs/current/monitoring-stats.html
---
## Meaning
Some sessions wait for another one to finish its transaction. In a deadlock two sessions waited for each other, and PostgreSQL cancelled one of them.

## Check
1. Who waits, and for whom:

```sql
SELECT a.pid, a.usename, a.state, now() - a.xact_start AS transaction_age, pg_blocking_pids(a.pid) AS blocked_by, left(a.query, 120) AS query FROM pg_stat_activity a WHERE cardinality(pg_blocking_pids(a.pid)) > 0
```

2. Look at the session at the head of the chain. `idle in transaction` means its program forgot to commit.
3. How often deadlocks happen:

```sql
SELECT datname, deadlocks, stats_reset FROM pg_stat_database WHERE deadlocks > 0
```

## Fix
- Ask the owner of the blocking session to finish. Ending it with `pg_terminate_backend` undoes its work, so it needs a yes.
- A change to a table is waiting and everybody waits behind it: cancel the change, and run it again with a short `lock_timeout`.
- Deadlocks come back: make every program take its locks in the same order, and try the cancelled transaction again.

## False alarm
The wait lasted seconds and is over. One deadlock that the program tried again is normal.
