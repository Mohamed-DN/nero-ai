# Oracle corrupt block (ORA-01578)
engine: oracle
codes: ORA-01578, ORA-26040
source: https://docs.oracle.com/en/error-help/db/ora-01578/
---
## Meaning
A block read from disk is damaged. Statements that touch it fail; the rest of the database works. The cause is usually the storage.

## Check
1. Which blocks are known to be damaged:

```sql
SELECT file#, block#, blocks, corruption_type FROM v$database_block_corruption
```

2. What they hold. For an index nothing is lost:

```sql
SELECT c.file#, c.block#, e.owner, e.segment_name, e.segment_type FROM v$database_block_corruption c JOIN dba_extents e ON e.file_id = c.file# AND c.block# BETWEEN e.block_id AND e.block_id + e.blocks - 1
```

3. Look for disk or controller errors in the system log of the server.

## Fix
- Keep the backups you have. Stop any job that deletes old ones.
- An index: rebuild it.
- A table, with the database in ARCHIVELOG mode: recover the block from the backup with RMAN `RECOVER CORRUPTION LIST`. The database stays open.
- `NOLOGGING` data after a restore (`ORA-26040`): it was never in the redo. Load it again.
- Then check the rest with `VALIDATE DATABASE`, and replace the faulty storage.

## False alarm
No. Even one block means the storage must be checked.
