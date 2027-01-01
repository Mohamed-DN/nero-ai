# Connections running out
engine: any
codes: connections, SESSION_OVERFLOW, ORA-00018, ORA-00020, ORA-12516, ORA-12519
source: https://www.postgresql.org/docs/current/runtime-config-connection.html
source: https://docs.oracle.com/en/error-help/db/ora-00020/
---
## Meaning
The server is close to the number of connections it allows. Beyond it, new ones are refused, also those of the administrators.

## Check
1. PostgreSQL, who holds them and how many do nothing:

```sql
SELECT usename, application_name, state, COUNT(*) AS connections FROM pg_stat_activity WHERE backend_type = 'client backend' GROUP BY usename, application_name, state ORDER BY connections DESC
```

2. Oracle, the limits and the highest use since the start:

```sql
SELECT resource_name, current_utilization, max_utilization, limit_value FROM v$resource_limit WHERE resource_name IN ('processes', 'sessions')
```

```sql
SELECT username, program, status, COUNT(*) AS connections FROM v$session WHERE type = 'USER' GROUP BY username, program, status ORDER BY connections DESC
```

## Fix
- Many idle ones from one program: lower the size of its pool, or correct the connections it does not close.
- Many small programs: put a pooler in front, such as PgBouncer.
- Many active ones: they are waiting. Look for the lock or the slow query behind them.
- Raising the limit needs a restart and more memory. It is the last step.

## False alarm
A short peak at the start of a deployment that went away.
