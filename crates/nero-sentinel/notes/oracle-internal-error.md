# Oracle internal error (ORA-00600, ORA-07445)
engine: oracle
codes: ORA-00600, ORA-07445
source: https://docs.oracle.com/en/error-help/db/ora-00600/
source: https://docs.oracle.com/en/database/oracle/oracle-database/26/admin/diagnosing-and-resolving-problems.html
---
## Meaning
A process of Oracle met a condition it did not expect. The first argument in brackets and the exact version of the database identify the cause. The same number with another first argument is another problem.

## Check
1. Note the first argument, the version and what was running: a change, a new statement, a restart.
2. Read the errors that came before it in the alert log. This error is often a consequence.
3. See whether it repeats and when it came (needs a DBA account):

```sql
SELECT problem_key, firstinc_time, lastinc_time FROM v$diag_problem ORDER BY lastinc_time DESC
```

```sql
SELECT version_full FROM v$instance
```

4. If the first argument or the trace names a block or a file, look for known corrupt blocks:

```sql
SELECT file#, block#, blocks, corruption_type FROM v$database_block_corruption
```

## Fix
- Look up the first argument in the ORA-00600 tool of My Oracle Support (note 600.1), then apply the patch or the workaround it gives for your version.
- For a service request, let ADRCI or the Support Workbench package the incident. It collects the right traces by itself.
- Do not change hidden parameters and do not repair segments by guess: both can lose data.

## False alarm
One incident, never repeated, in a session that ended, with no corrupt block: record it and plan the patch. It is not urgent.
