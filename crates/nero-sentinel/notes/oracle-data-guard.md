# Oracle Data Guard standby behind or stopped
engine: oracle
codes: replication_down, replication_lag, ORA-16191, ORA-16058
source: https://docs.oracle.com/en/database/oracle/oracle-database/19/haovw/redo-transport-troubleshooting-and-tuning.html
source: https://docs.oracle.com/en/database/oracle/oracle-database/26/haovw/redo-apply-troubleshooting-and-tuning.html
source: https://docs.oracle.com/en/database/oracle/oracle-database/19/refrn/V-DATAGUARD_STATS.html
---
## Meaning
Two things can be late: the transport of redo to the standby, and its application there. A late transport means data would be lost in a failover. A late application means only that the failover takes longer.

## Check
1. On the standby, see which one is late. If `datum_time` does not move between two readings, the standby receives nothing:

```sql
SELECT name, value, time_computed, datum_time FROM v$dataguard_stats WHERE name LIKE '%lag'
```

2. On the primary, read the error of the destination:

```sql
SELECT dest_id, status, error, gap_status FROM v$archive_dest_status WHERE status <> 'INACTIVE'
```

3. On the standby, look for missing logs and for the process that applies them:

```sql
SELECT thread#, low_sequence#, high_sequence# FROM v$archive_gap
```

```sql
SELECT name, role, action, thread#, sequence# FROM v$dataguard_process
```

## Fix
- Transport late: repair the network, the listener or the password file named by the error. Look at the transport before the application.
- A log is missing: if the primary still has it, it is sent again by itself. If it was deleted, restore it from the backup, or roll the standby forward with an incremental backup.
- Application stopped: free the disk or repair the file named in the alert log of the standby, then start the application again.
- Application slow: measure it for a day before changing anything. A nightly batch explains many of these.

## False alarm
The delay follows a heavy load and shrinks by itself, or `DELAY` was set on purpose.
