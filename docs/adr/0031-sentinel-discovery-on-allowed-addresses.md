# ADR-0031: Sentinel Discovery on Allowed Addresses

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0029](0029-sentinel-real-inventory-and-read-only-collector.md)

## Context
Registering databases by hand leaves out the forgotten ones. A search can find them, but a search that tries passwords or reaches networks nobody agreed to is an attack.

## Decision
1. **The scope is set on the server only** (`NERO_SENTINEL_DISCOVERY_ALLOW`, addresses and networks, 1024 addresses at most). Empty means off. The API takes no address, so the console or an agent cannot widen it. Names are refused, because what they point to can change.
2. **A server is recognised before any sign-in:** PostgreSQL by its answer to `SSLRequest`, Oracle by the `tnsping` packet, Valkey and Redis by `PING`. No user name or password is sent.
3. **A search runs when the operator asks,** one at a time, and stops with the kill switch. Nothing is registered automatically.
4. **SSH is optional and uses OpenSSH** with the operator's own known hosts file and key. An unknown or changed host key ends the connection. The only command reads `/proc/net/tcp` and `/proc/net/tcp6`, so the key can be limited to it. It finds servers on unusual ports and servers that answer only on their own machine.

## Alternatives
- **nmap** recognises far more services. It is a large tool with a licence of its own, for three protocols that need one packet each.
- **The `russh` crate** keeps SSH in Rust but adds about fifty crates, and the version that fits our Rust version has an open advisory (RUSTSEC-2026-0495). OpenSSH checks host keys as administrators expect.
- **The Docker socket** gives control of the whole machine to whoever reads it. Published container ports are found like any other port.

## Consequences
- A Valkey server that accepts only TLS is not recognised.
- A port that answers only locally is shown with a question mark, because only its number was seen.
- The runtime image now contains `openssh-client`.
- The result is kept in memory until the next search or restart.
- **Rollback:** deploy the previous version. There is no migration.
