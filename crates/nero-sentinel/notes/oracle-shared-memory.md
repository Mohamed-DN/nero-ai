# Oracle out of shared memory (ORA-04031)
engine: oracle
codes: ORA-04031
source: https://docs.oracle.com/en/error-help/db/ora-04031/
source: https://docs.oracle.com/en/database/oracle/oracle-database/19/refrn/V-SHARED_POOL_RESERVED.html
---
## Meaning
A pool of the SGA had no free piece of the requested size. The message names the pool: shared pool, large pool or Streams pool. The size asked for matters: a small request that fails means the pool is full, a large one that it is fragmented.

## Check
1. Read the pool and the size in the message, then see what is free:

```sql
SELECT pool, name, bytes FROM v$sgastat WHERE name = 'free memory' ORDER BY pool
```

2. Requests that failed, and their size:

```sql
SELECT request_misses, request_failures, last_failure_size, free_space, max_free_size FROM v$shared_pool_reserved
```

3. Statements that differ only in their literals fill the pool:

```sql
SELECT force_matching_signature, COUNT(*) AS copies, SUM(sharable_mem) AS bytes FROM v$sql WHERE force_matching_signature > 0 GROUP BY force_matching_signature HAVING COUNT(*) > 50 ORDER BY bytes DESC FETCH FIRST 10 ROWS ONLY
```

## Fix
- Many copies of one statement: use bind variables in the application. More memory only delays the error.
- SGA is sized automatically: raise `SGA_TARGET`. Otherwise raise the pool named in the message, such as `SHARED_POOL_SIZE` or `LARGE_POOL_SIZE`.
- Flushing the shared pool gives minutes, not a solution, and every statement is parsed again.

## False alarm
Rare. A single failure of a very large request, with no failures after it, can wait for working hours.
