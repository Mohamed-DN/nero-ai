# PostgreSQL replica behind or stopped
engine: postgresql
codes: replication_down, replication_lag, REPLICATION_SLOT_WARNING
source: https://www.postgresql.org/docs/current/warm-standby.html
source: https://www.postgresql.org/docs/current/runtime-config-replication.html
---
## Meaning
The replica receives or applies the changes late, or not at all. A replica that stopped with a slot makes the primary keep WAL until its disk is full.

## Check
1. On the primary, one row for each connected replica:

```sql
SELECT application_name, state, sync_state, write_lag, flush_lag, replay_lag FROM pg_stat_replication
```

2. On the primary, the slots and what they keep:

```sql
SELECT slot_name, active, wal_status, safe_wal_size FROM pg_replication_slots
```

3. On the replica, whether it receives and how old the last applied change is:

```sql
SELECT status, latest_end_time FROM pg_stat_wal_receiver
```

```sql
SELECT pg_is_in_recovery() AS replica, now() - pg_last_xact_replay_timestamp() AS behind
```

## Fix
- No row on the primary: read the log of the replica. Network, password or a WAL file already removed.
- `wal_status` is `lost`: the replica cannot catch up. Build it again with `pg_basebackup`.
- It receives but applies late: a long query on the replica holds it, or its disk is slower than the primary.
- A replica that will not come back: drop its slot, which needs a yes. Set `max_slot_wal_keep_size` so that a slot cannot fill the disk.

## False alarm
Nothing was written on the primary: the last change is old, and the replica has everything.
