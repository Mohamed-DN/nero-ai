# ADR-0030: Sentinel Alerts, Telegram Messages & Daily Report

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0029](0029-sentinel-real-inventory-and-read-only-collector.md)

## Context
The audit says what is wrong now, but nobody is told, and log incidents were kept in memory only. A fault has to become one thing to handle: seen once, taken in charge, and closed when it ends.

## Decision
1. **One alert per target and finding.** Repeated checks raise its count. A partial unique index enforces it in `sentinel.alerts` (migration 009).
2. **Alerts from checks close on their own,** and only when the same value was measured again and is fine. An unreachable server, or a value that could not be read, closes nothing. Alerts from a log close by hand, because silence in a log proves nothing.
3. **Only performance, capacity and replication open alerts.** Census and best practices are advice and stay in the audit.
4. **Critical alerts go to Telegram at once, grouped in one message. Warnings wait for the daily report.** An alert that gets worse is announced again even if it was acknowledged. The end is announced only if the opening was.
5. **Delivery is at least once.** A message stays in the alert until Telegram accepts it, with pauses from 30 s to 15 min between tries, and survives a restart. A crash between sending and saving can repeat one.
6. **Little leaves the server:** target, finding, value and owner. Hosts and log lines stay in the console. Log lines are cut at the first word that introduces a secret before they are stored.
7. **The daily report** (`NERO_SENTINEL_REPORT_AT`, such as `08:00 Europe/Rome`) is sent once a day, late if the server was off at that hour.
8. **`POST /api/v1/sentinel/watch-log` now needs the admin token,** because a match can reach the operator's phone.

## Alternatives
- **Prometheus Alertmanager** groups, silences and sends to Telegram well. It needs its own service and configuration, knows nothing of a value that was not measured, and has no acknowledgement. The metrics `nero_sentinel_alerts_active` and `nero_sentinel_notices_waiting` let an existing one watch NERO itself.
- **E-mail** needs a mail server or an account password. Not added.

## Consequences
- Without a bot token NERO contacts nobody, and the console says so.
- Messages wait while the kill switch is on.
- A blocked session counts only after 30 s of waiting for a lock, so short waits open nothing.
- Resolved alerts are kept for 90 days. Removing a target removes its alerts.
- **Rollback:** deploy the previous version, then `DROP TABLE sentinel.alerts, sentinel.daily_reports`.
