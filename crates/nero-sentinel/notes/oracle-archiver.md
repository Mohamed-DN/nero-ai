# Oracle archiver stuck or recovery area full (ORA-00257, ORA-19809)
engine: oracle
codes: archiving_failing, ORA-00257, ORA-19809, ORA-19804, ORA-19815, ORA-16038
source: https://docs.oracle.com/en/error-help/db/ora-00257/
source: https://docs.oracle.com/en/error-help/db/ora-19809/
---
## Meaning
Redo cannot be archived, most often because the destination is full. When every online log waits for the archiver, the database stops accepting changes. Act soon.

## Check
1. The destination and its error:

```sql
SELECT dest_id, dest_name, status, destination, error FROM v$archive_dest WHERE status NOT IN ('INACTIVE', 'VALID')
```

2. How full the recovery area is, and with what:

```sql
SELECT name, space_limit, space_used, space_reclaimable FROM v$recovery_file_dest
```

```sql
SELECT file_type, percent_space_used, percent_space_reclaimable, number_of_files FROM v$recovery_area_usage ORDER BY percent_space_used DESC
```

## Fix
- There is disk space: raise `DB_RECOVERY_FILE_DEST_SIZE`. It takes effect at once.
- There is none: back up the archived logs with RMAN and let RMAN delete the ones that were backed up. Never delete them by hand: RMAN would still count them, and a restore could miss them.
- It fills again and again: correct the retention policy and the deletion policy, or back up more often.
- A guaranteed restore point that nobody needs any more keeps old logs: drop it.
- After repairing a failed destination, archive a log to confirm that it works.

## False alarm
Almost never. Only an optional destination that was switched off on purpose.
