# Oracle sessions waiting on a lock, deadlocks (ORA-00060)
engine: oracle
codes: blocked_sessions, idle_in_transaction, ORA-00060, ORA-00054
source: https://docs.oracle.com/en/error-help/db/ora-00060/
---
## Meaning
Some sessions wait for another one to commit or roll back. In a deadlock Oracle undid one statement and left the transaction open: its program must roll back.

## Check
1. Who waits, and the session at the head of the chain:

```sql
SELECT sid, serial#, username, event, seconds_in_wait, blocking_session, final_blocking_session FROM v$session WHERE blocking_session IS NOT NULL
```

2. Open transactions and how long their session has done nothing:

```sql
SELECT s.sid, s.serial#, s.username, s.program, s.status, s.last_call_et, t.start_date FROM v$transaction t JOIN v$session s ON s.taddr = t.addr ORDER BY t.start_date
```

3. For a deadlock read the trace named in the alert log. It shows both statements.

## Fix
- Ask the owner of the blocking session to finish. Ending it undoes its work, so it needs a yes.
- Foreign keys without an index lock the whole child table: create the index.
- Deadlocks come back: make every program change the rows in the same order.

## False alarm
The wait is over, or a nightly job was known to hold the lock.
