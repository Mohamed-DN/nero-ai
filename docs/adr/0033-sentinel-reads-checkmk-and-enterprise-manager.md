# ADR-0033: Sentinel Reads Checkmk and Enterprise Manager

- **Status:** Accepted
- **Date:** 2027-01-01
- **Builds on:** [ADR-0030](0030-sentinel-alerts-telegram-and-daily-report.md)

## Context
Many databases are already watched by Checkmk or Oracle Enterprise Manager. Their problems belong in the same list as Sentinel's own, without copying a second monitoring system into this one.

## Decision
1. **Only current problems are read.** History, graphs and configuration stay in the other system. Nothing here can acknowledge, silence or change anything over there.
2. **One Checkmk reader, and the address decides the way:**

   | Address | Way | Use |
   |---|---|---|
   | `https://host/site` | REST API | Checkmk 2.0 or later |
   | `livestatus://host/site` | Livestatus with TLS | Large or older sites |
   | `livestatus-plain://host` | Livestatus without TLS | Networks that are already encrypted |
   | `agent://host` | The agent of one machine | No Checkmk server |

   All end in the same list. The web API of Checkmk 1.x is not used, because Livestatus covers those versions.
3. **Enterprise Manager is read through its REST API** (13.5 or later): open incidents, targets that are down, and one metric group on request.
4. **Problems become alerts** with the lifecycle of ADR-0030. Only confirmed states count. What is acknowledged, suppressed or in a planned downtime over there opens nothing and acknowledges the alert it already has. If the system stops answering, its alerts stay and one more says so.
5. **At most 200 problems per system,** the worst first. A shortened list never closes an alert.
6. **Telegram gets the host and the check only.** The text of the other system stays in the console.
7. **Secrets follow [ADR-0029](0029-sentinel-real-inventory-and-read-only-collector.md):** only their name is stored. Redirects are refused, so a password never follows one to another machine.

## Alternatives
- **Notifications pushed by the other system** arrive sooner, but need changes in it and a door open towards this server.
- **Reading the Enterprise Manager repository with SQL** works with older versions, but depends on internal tables.

## Consequences
- The agent is read only when it answers in plain text. An agent registered with a Checkmk server answers only to that server.
- Agent output is judged with fixed limits: file systems 80 and 90 %, memory 90 and 95 %, and the state of local checks.
- Livestatus has no accounts: whoever reaches its port can read, and the site decides which addresses may connect.
- Checkmk was tried on a live 2.4 site. **Enterprise Manager was tried only against a stand-in written from Oracle's reference,** never against a real one.
- **Rollback:** deploy the previous version. It ignores table `sentinel.monitors` (migration 010). Alerts of these systems should be deleted first, because the older version skips their rows: `DELETE FROM sentinel.alerts WHERE alert->>'source' = 'monitor'`.
