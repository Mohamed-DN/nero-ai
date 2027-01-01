# The system ended a process for lack of memory
engine: any
codes: OOM_KILLER
source: https://www.postgresql.org/docs/current/kernel-resources.html
---
## Meaning
Linux ran out of memory and ended a process, or a program was refused memory. If it was a PostgreSQL process, the server restarts all of them and every session is cut.

## Check
1. Which process was ended, in the system log. It may not be the database.
2. PostgreSQL, the memory settings:

```sql
SELECT name, setting, unit FROM pg_settings WHERE name IN ('shared_buffers', 'work_mem', 'hash_mem_multiplier', 'maintenance_work_mem', 'max_connections')
```

3. `work_mem` counts for each sort and each hash of each query, not once.

## Fix
- Lower `work_mem`, or raise it only for the role that needs it.
- Lower the number of connections with a pooler.
- Set `vm.overcommit_memory` to 2 on a machine that only runs PostgreSQL.
- Move other programs away from the machine, or give it more memory.

## False alarm
Another program was ended and the database never stopped.
