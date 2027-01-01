# Oracle backup with RMAN failed
engine: oracle
codes: RMAN-00569, RMAN-03002, RMAN-03009, RMAN-06059, ORA-19511, ORA-19502, ORA-19505, ORA-27037
source: https://docs.oracle.com/en/database/oracle/oracle-database/18/bradv/troubleshooting-rman-operations.html
---
## Meaning
A backup, a restore or a maintenance command of RMAN stopped. The database keeps working, but it may have no recent backup.

## Check
1. Read the error stack from the bottom up: the last one or two errors say the most. `RMAN-03002` or `RMAN-03009` near the top names the command that failed.
2. Which jobs failed, and when the last good one ended:

```sql
SELECT start_time, end_time, operation, status, object_type FROM v$rman_status WHERE operation <> 'RMAN' ORDER BY start_time DESC FETCH FIRST 20 ROWS ONLY
```

3. A job that seems to hang may be waiting for the backup software:

```sql
SELECT sid, event, seconds_in_wait, state FROM v$session_wait WHERE event LIKE '%MML%'
```

## Fix
- `ORA-19511` comes from the backup software, not from Oracle: read its log, `sbtio.log`.
- `RMAN-06059`, an archived log is missing: run `CROSSCHECK ARCHIVELOG ALL`, then take a full backup, because restores cannot pass the missing log.
- Destination full: free space there, or correct the retention policy and run `DELETE OBSOLETE`.
- After the repair run the backup again and check it with `RESTORE DATABASE VALIDATE`. It reads the backup and changes nothing.

## False alarm
The same job ran again later and completed. Check its end time, not only its status.
