# Disk or tablespace filling up
engine: any
codes: storage, tablespace, ORA-01653, ORA-01654, ORA-01652, ORA-01688
source: https://www.postgresql.org/docs/current/diskusage.html
source: https://docs.oracle.com/en/error-help/db/ora-01653/
---
## Meaning
When space ends, changes fail. PostgreSQL can stop if the disk of its WAL is full.

## Check
1. Growth: a slow line leaves time, a jump has one cause. Look at the history of the target.
2. PostgreSQL, the largest tables:

```sql
SELECT relname, pg_size_pretty(pg_total_relation_size(oid)) AS size FROM pg_class WHERE relkind IN ('r', 'm') ORDER BY pg_total_relation_size(oid) DESC LIMIT 20
```

3. PostgreSQL, WAL kept for a replica that no longer reads it:

```sql
SELECT slot_name, active, wal_status, pg_size_pretty(pg_wal_lsn_diff(pg_current_wal_lsn(), restart_lsn)) AS kept FROM pg_replication_slots
```

4. Oracle, how full each tablespace is, counting how far its files can grow:

```sql
SELECT tablespace_name, used_percent FROM dba_tablespace_usage_metrics ORDER BY used_percent DESC
```

## Fix
- Add space first if little is left, then look for the cause.
- PostgreSQL: remove an abandoned replication slot, or repair the archiving that keeps the WAL. Never delete files in `pg_wal` by hand.
- PostgreSQL: a plain `VACUUM` lets a table use its free space again. `VACUUM FULL` gives it back to the disk, but locks the table and needs room for a copy.
- Oracle: add a data file, or let an existing one grow up to a limit.
- Oracle temporary tablespace: find the statement that fills it before enlarging it.

## False alarm
The level is high but has not moved for weeks, or a job frees the space every night.
