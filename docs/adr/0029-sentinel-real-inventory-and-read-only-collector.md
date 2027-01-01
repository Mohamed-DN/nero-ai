# ADR-0029: Sentinel Inventory of Registered Databases & Read-Only Collector

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0025](0025-v5-sentinel-engine-wasm-sandbox-and-ast-sql-guard.md)

## Context
Sentinel could judge a database but never looked at one. The fleet registry was filled at start with three invented databases marked online, so the console and the 5-pillar audit reported on servers that do not exist.

## Decision
1. **The registry starts empty.** Targets are registered with the admin token (`POST /api/v1/sentinel/targets`), stored in `sentinel.targets` (migration 008) and loaded at start.
2. **Secrets stay on the server.** A target names a secret (`credential_ref`). The value comes from `NERO_SENTINEL_SECRET_<REF>` or a file in `NERO_SENTINEL_SECRETS_DIR`. The reference accepts only `A-Z`, `0-9` and `_`, so it cannot name another variable or file. Unknown fields, such as `password`, are refused.
3. **Three barriers keep a check read-only:** the SQL guard on each statement, a read-only session with a 5 s statement and a 1 s lock timeout, and an account that needs only `pg_monitor`. The audit flags a superuser account.
4. **Not measured is a result.** Values are optional and the audit has an `unknown` status. SQL cannot see how full a PostgreSQL disk is, so that value stays empty. Without `pg_monitor`, PostgreSQL returns partial rows that look healthy, so those checks are skipped and the reading says why.
5. **TLS with certificate and host name verification is the default.** Plain text must be chosen per target, and the audit flags it outside loopback.
6. **Checks run every 300 s** (`NERO_SENTINEL_INTERVAL_SECS`), eight at a time, 20 s at most each, and stop with the kill switch. History is kept for 30 days.

## Alternatives
- **pgwatch or Percona PMM** collect more PostgreSQL metrics but bring their own storage and console, and neither covers Oracle. They remain a good choice for teams that need only PostgreSQL metrics.
- ***ring* for TLS** is already in the build through `reqwest`, but rustls deprecated it for lacking post-quantum key exchange. The collector uses `aws-lc-rs`, which offers X25519MLKEM768. Like *ring*, it contains C and assembly.

## Consequences
- Oracle and Valkey targets can be registered, and show as not checked until they have a collector.
- Table checks cover only the database named in the target.
- A stored reading is history, not current state: after a restart a target is unknown until its first check.
- **Rollback:** deploy the previous version. It ignores the new schema, which `DROP SCHEMA sentinel CASCADE` removes together with the history.
