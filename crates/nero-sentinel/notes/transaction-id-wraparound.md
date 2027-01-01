# PostgreSQL transaction IDs running out
engine: postgresql
codes: wraparound
source: https://www.postgresql.org/docs/current/routine-vacuuming.html
---
## Meaning
Vacuum must mark old rows before the transaction counter goes around. If it cannot, PostgreSQL stops accepting changes to protect the data.

## Check
1. The databases and tables that are furthest behind:

```sql
SELECT datname, age(datfrozenxid) AS age FROM pg_database ORDER BY age DESC
```

```sql
SELECT c.oid::regclass AS table_name, age(c.relfrozenxid) AS age FROM pg_class c WHERE c.relkind IN ('r', 'm', 't') ORDER BY age DESC LIMIT 20
```

2. What holds vacuum back: an old transaction, a prepared one, or a replication slot.

```sql
SELECT pid, usename, state, age(backend_xmin) AS age FROM pg_stat_activity WHERE backend_xmin IS NOT NULL ORDER BY age DESC LIMIT 10
```

```sql
SELECT gid, prepared, owner, age(transaction) AS age FROM pg_prepared_xacts ORDER BY age DESC
```

```sql
SELECT slot_name, active, age(xmin) AS age, age(catalog_xmin) AS catalog_age FROM pg_replication_slots
```

## Fix
- Remove what holds it back first. Vacuum cannot do anything before that.
- Then run `VACUUM` on the oldest tables. Plain `VACUUM`, not `FULL`, not `FREEZE`, and not in single-user mode.
- Autovacuum too slow for the load: give it more workers or a higher cost limit.

## False alarm
No, but there is time below about 50%. Autovacuum starts by itself at 200 million transactions.
