# PostgreSQL damaged data
engine: postgresql
codes: CHECKSUM_CORRUPTION, DATA_CORRUPTION
source: https://www.postgresql.org/docs/current/checksums.html
source: https://www.postgresql.org/docs/current/amcheck.html
---
## Meaning
A page read from disk is not what PostgreSQL wrote. The storage or the memory of the server is usually at fault.

## Check
1. Read the whole line. The words also appear in harmless messages, such as a check that found nothing.
2. Failures counted for each database:

```sql
SELECT datname, checksum_failures, checksum_last_failure FROM pg_stat_database WHERE checksum_failures > 0
```

3. Look for disk errors in the system log of the server.

## Fix
- Stop any job that deletes old backups, and make a copy of the data directory with the server stopped, before any repair.
- Move to a healthy replica if there is one. A replica does not copy damaged pages.
- Only an index is damaged: rebuild it with `REINDEX`.
- A table is damaged: restore it from the backup.
- Do not use `zero_damaged_pages`: it deletes rows.

## False alarm
The line only contains the word, and the failure counter is 0.
