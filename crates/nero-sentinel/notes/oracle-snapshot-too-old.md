# Oracle snapshot too old (ORA-01555)
engine: oracle
codes: ORA-01555, ORA-30036
source: https://docs.oracle.com/en/error-help/db/ora-01555/
source: https://docs.oracle.com/en/database/oracle/oracle-database/19/admin/managing-undo.html
---
## Meaning
A long query needed old versions of rows, and newer transactions had already overwritten them. The database is healthy; that query failed.

## Check
1. Compare the longest query with the time undo is really kept:

```sql
SELECT begin_time, maxquerylen, tuned_undoretention, ssolderrcnt, nospaceerrcnt, unxpstealcnt FROM v$undostat ORDER BY begin_time DESC FETCH FIRST 24 ROWS ONLY
```

2. `unxpstealcnt` above 0 means undo that was still wanted was overwritten because space ran out.
3. See whether the undo tablespace can grow:

```sql
SELECT f.tablespace_name, f.bytes, f.autoextensible, f.maxbytes FROM dba_data_files f JOIN dba_tablespaces t ON t.tablespace_name = f.tablespace_name WHERE t.contents = 'UNDO'
```

## Fix
- Undo space runs out: enlarge the undo tablespace, or let it grow up to a limit.
- The query runs longer than undo is kept: raise `UNDO_RETENTION`. It is ignored when the undo tablespace has a fixed size.
- The failing statement reads a LOB: automatic tuning does not cover LOBs, `UNDO_RETENTION` does.
- The query is slow for its own reasons: make it faster, or move it away from the busy hours.
- `RETENTION GUARANTEE` is the last choice. With it, changes to data fail when undo is full.

## False alarm
One report failed once and worked when it was started again.
