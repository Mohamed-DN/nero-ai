# ADR-0032: Sentinel Oracle Collector in Its Own Process

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0029](0029-sentinel-real-inventory-and-read-only-collector.md)

## Context
Oracle needs its own protocol. Until now the choice was a C library from Oracle inside the image, or a community driver. Oracle now publishes `oracledb`, a driver in Rust that needs no client library, as a beta.

## Decision
1. **Use Oracle's `oracledb` driver,** pinned to one exact version because it is a beta.
2. **Run it in its own program,** `nero-oracle-collector`, started for each check and ended after 20 seconds. The driver waits without limit for a server that accepts a connection and then stays silent; in a thread that wait could not be stopped.
3. **The password reaches the program through a pipe,** with an empty environment, so it is not visible in the process list.
4. **Read only, three times:** every statement passes the SQL guard, the transaction is `READ ONLY`, and the account needs only `CREATE SESSION` and `SELECT_CATALOG_ROLE`.
5. **No view of the Diagnostics or Tuning Pack,** because reading one can require a licence. A test checks the statements. The AWR pack in `sql_packs` stays marked as licensed and nothing runs it.
6. **A partial view is reported as partial.** An account in the root that cannot see the other containers gets a problem instead of a healthy reading.

## Alternatives
- **Oracle Instant Client** is mature, but adds a large closed library to the image.
- **`sqlplus`** has the same weight and returns text to parse.
- **An exporter for Prometheus** would be one more service, with its own copy of the password.

## Consequences
- Inside a pluggable database the connection limit is not visible, so it stays not measured. Register the root to see it.
- The lag of a standby is known only to the standby. A physical standby that is not open accepts only administrative accounts, so this collector cannot read it.
- Data Guard, RAC and ASM statements follow Oracle's reference but were not run against such systems.
- For Oracle, `NERO_SENTINEL_CA_FILE` must be a file named `ewallet.pem`, the only name the driver reads.
- Oracle Net encryption without TLS is not seen: the connection counts as not encrypted.
- **Rollback:** deploy the previous version. There is no migration.
