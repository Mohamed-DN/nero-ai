# ADR-0038: Charts from Stored Readings

- **Status:** Accepted
- **Date:** 2027-01-01
- **Changes:** [ADR-0027](0027-v6-observability-victoriametrics-phoenix-qdrant-grafana.md)
- **Builds on:** [ADR-0029](0029-sentinel-real-inventory-and-read-only-collector.md)

## Context
Sentinel keeps every check of a database for 30 days, but showed only the last one. Grafana had one dashboard in English about NERO itself, and a connection to the database of NERO that no panel used.

## Decision
1. **The console draws its own charts** from the readings in PostgreSQL, so they work without any other program. A period is divided into 144 intervals, and each shows its worst value: an average would hide a short peak.
2. **The same nine measures go to VictoriaMetrics** as `nero_sentinel_<name>{target="…"}`, with one line per active alert. They are written once, in `sentinel_history.rs`.
3. **What was not measured is a gap,** never a zero. This now also holds for the temperature, power and load of the GPU, which had a starting value before the first reading.
4. **Grafana has two dashboards, each in English and Italian,** written by `infrastructure/observability/grafana/build_dashboards.py` from one description. A test fails when a file was changed by hand, or when a measure is not drawn. The address of the earlier dashboard stays.
5. **Grafana reads measurements only.** Its connection to the database of NERO is removed.

## Alternatives
- **Grafana inside the console:** it needs a second program to be running and shows other words, colours and dates.
- **One dashboard with a choice of language:** Grafana does not translate titles by variable.

## Consequences
- The console shows 30 days, Grafana as long as VictoriaMetrics keeps (90 days as set here).
- The buttons and the dates of Grafana follow the settings of Grafana, not the language of the dashboard.
- **Rollback:** deploy the previous version. No migration is needed. Grafana takes its old files back at the next start.
