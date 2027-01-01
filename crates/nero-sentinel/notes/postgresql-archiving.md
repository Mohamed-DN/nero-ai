# PostgreSQL WAL archiving failing
engine: postgresql
codes: archiving_failing
source: https://www.postgresql.org/docs/current/continuous-archiving.html
source: https://www.postgresql.org/docs/current/monitoring-stats.html
---
## Meaning
WAL files are not reaching the archive. Point-in-time recovery stops at the last one that did, and the files pile up in `pg_wal` until the disk is full.

## Check
1. The last success, the last failure and the file:

```sql
SELECT archived_count, last_archived_wal, last_archived_time, failed_count, last_failed_wal, last_failed_time FROM pg_stat_archiver
```

2. The command in use. Its error is in the log of the server:

```sql
SELECT name, setting FROM pg_settings WHERE name IN ('archive_mode', 'archive_library', 'archive_timeout')
```

## Fix
- Free or reconnect the destination. PostgreSQL tries again by itself and loses nothing.
- The file already exists there with other content: two servers write to the same place. Separate them.
- Never delete files from `pg_wal`, and do not set the command to one that always succeeds: the recovery chain would break in silence.
- When it works again, take a new base backup if any WAL file was lost.

## False alarm
The last success is newer than the last failure.
