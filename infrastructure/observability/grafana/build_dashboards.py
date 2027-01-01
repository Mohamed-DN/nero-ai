"""Writes the Grafana dashboards in English and Italian. Run it after a change:

    python3 infrastructure/observability/grafana/build_dashboards.py

Both languages come from one description, so they cannot differ. Each dashboard links to the other
language and keeps the time and the databases that were chosen.
"""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

OUT = Path(__file__).parent / "provisioning/dashboards/json"
LANGUAGES = ("en", "it")
SOURCE = {"type": "prometheus", "uid": "nero-vm"}
# Zero only while NERO answers. When it does not, the count is missing.
NONE = "max(nero_sentinel_targets) * 0"
CHOSEN = '{target=~"$target"}'
Words = tuple[str, str]
Panel = dict[str, Any]

# Each is nero_sentinel_<name>, measured by Sentinel on every database.
MEASURES: list[tuple[str, Words, str]] = [
    ("database_bytes", ("Size", "Dimensione"), "bytes"),
    ("connections_used_percent", ("Connections used", "Connessioni usate"), "percent"),
    ("storage_used_percent", ("Storage used", "Spazio usato"), "percent"),
    ("max_tablespace_percent", ("Fullest tablespace", "Tablespace più pieno"), "percent"),
    ("blocked_sessions", ("Blocked sessions", "Sessioni bloccate"), "short"),
    ("longest_idle_in_transaction_secs", ("Idle transaction", "Transazione ferma"), "s"),
    ("replication_lag_seconds", ("Replication delay", "Ritardo della replica"), "s"),
    ("wraparound_percent", ("Transaction ids used", "ID di transazione usati"), "percent"),
    ("tables_without_statistics", ("Tables without statistics", "Tabelle senza statistiche"), "short"),
]


def panel(kind: str, title: Words, lang: int, place: tuple[int, int, int, int], **more: Any) -> Panel:
    x, y, w, h = place
    return {
        "type": kind,
        "title": title[lang],
        "datasource": SOURCE,
        "gridPos": {"x": x, "y": y, "w": w, "h": h},
        **more,
    }


def query(expr: str, legend: str = "{{target}}", **more: Any) -> Panel:
    return {"datasource": SOURCE, "expr": expr, "legendFormat": legend, "refId": "A", **more}


def steps(*pairs: tuple[str, float | None]) -> Panel:
    return {"mode": "absolute", "steps": [{"color": color, "value": value} for color, value in pairs]}


def count(title: Words, lang: int, x: int, expr: str, thresholds: Panel) -> Panel:
    return panel(
        "stat",
        title,
        lang,
        (x, 0, 6, 4),
        targets=[query(expr, "", instant=True)],
        options={"colorMode": "value", "graphMode": "none", "reduceOptions": {"calcs": ["lastNotNull"]}},
        fieldConfig={
            "defaults": {"thresholds": thresholds, "noValue": ("Not measured", "Non misurato")[lang]},
            "overrides": [],
        },
    )


def databases(lang: int) -> Panel:
    severity = {
        "critical": {"text": ("Critical", "Critico")[lang], "color": "red", "index": 0},
        "warning": {"text": ("Warning", "Avviso")[lang], "color": "orange", "index": 1},
    }
    reachable = {
        "1": {"text": ("Reachable", "Raggiungibile")[lang], "color": "green", "index": 0},
        "0": {"text": ("Not reachable", "Non raggiungibile")[lang], "color": "red", "index": 1},
    }
    bad = steps(("green", None), ("red", 1))
    up = f"nero_sentinel_target_up{CHOSEN}"
    panels = [
        count(("Databases", "Database"), lang, 0, f"count({up}) or {NONE}", steps(("text", None))),
        count(("Not reachable", "Non raggiungibili"), lang, 6, f"count({up} == 0) or {NONE}", bad),
        count(
            ("Critical alerts", "Avvisi critici"),
            lang,
            12,
            'count(nero_sentinel_alert{target=~"$target",severity="critical"}) or ' + NONE,
            bad,
        ),
        count(
            ("Warnings", "Avvisi da guardare"),
            lang,
            18,
            'count(nero_sentinel_alert{target=~"$target",severity="warning"}) or ' + NONE,
            steps(("green", None), ("orange", 1)),
        ),
        panel(
            "state-timeline",
            ("Reachable over time", "Raggiungibili nel tempo"),
            lang,
            (0, 4, 12, 8),
            targets=[query(up)],
            options={"mergeValues": True, "showValue": "never", "rowHeight": 0.8},
            fieldConfig={
                "defaults": {"mappings": [{"type": "value", "options": reachable}]},
                "overrides": [],
            },
        ),
        panel(
            "table",
            ("Active alerts", "Avvisi attivi"),
            lang,
            (12, 4, 12, 8),
            targets=[query(f"nero_sentinel_alert{CHOSEN} * 1000", instant=True, format="table")],
            transformations=[
                {
                    "id": "organize",
                    "options": {
                        "excludeByName": {
                            "Time": True,
                            "__name__": True,
                            "instance": True,
                            "job": True,
                            "service": True,
                            "tier": True,
                        },
                        "indexByName": {"severity": 0, "target": 1, "code": 2, "Value": 3},
                        "renameByName": {
                            "severity": ("Severity", "Gravità")[lang],
                            "target": "Database",
                            "code": ("Alert", "Avviso")[lang],
                            "Value": ("Since", "Dal")[lang],
                        },
                    },
                }
            ],
            fieldConfig={
                "defaults": {"noValue": ("No alerts", "Nessun avviso")[lang]},
                "overrides": [
                    {
                        "matcher": {"id": "byName", "options": ("Severity", "Gravità")[lang]},
                        "properties": [
                            {"id": "mappings", "value": [{"type": "value", "options": severity}]},
                            {"id": "custom.cellOptions", "value": {"type": "color-text"}},
                        ],
                    },
                    {
                        "matcher": {"id": "byName", "options": ("Since", "Dal")[lang]},
                        "properties": [{"id": "unit", "value": "dateTimeAsLocal"}],
                    },
                ],
            },
        ),
    ]
    for i, (name, title, unit) in enumerate(MEASURES):
        place = (i % 3 * 8, 12 + i // 3 * 7, 8, 7)
        panels.append(series(title, lang, place, unit, [query(f"nero_sentinel_{name}{CHOSEN}")]))
    return {
        "title": ("Databases", "Database (italiano)")[lang],
        "tags": ["nero", "sentinel"],
        "refresh": "1m",
        "time": {"from": "now-24h", "to": "now"},
        "templating": {
            "list": [
                {
                    "name": "target",
                    "label": "Database",
                    "type": "query",
                    "datasource": SOURCE,
                    "query": "label_values(nero_sentinel_target_up, target)",
                    "refresh": 2,
                    "multi": True,
                    "includeAll": True,
                    "allValue": ".*",
                    "current": {"text": ("All", "Tutti")[lang], "value": "$__all"},
                }
            ]
        },
        "panels": panels,
    }


ONE: Words = ("", "")
# Title, unit, width, and what is drawn with its legend.
SYSTEM: list[tuple[Words, str, int, list[tuple[str, Words]]]] = [
    (("Writing speed", "Velocità di scrittura"), "suffix: tok/s", 12, [("nero_ai_chat_tps_last", ONE)]),
    (("Time of an answer", "Tempo di una risposta"), "ms", 12, [("nero_ai_chat_latency_ms_last", ONE)]),
    (
        ("Tokens per minute", "Token al minuto"),
        "short",
        12,
        [("rate(nero_ai_chat_tokens_total[5m]) * 60", ONE)],
    ),
    (
        ("Requests per minute", "Richieste al minuto"),
        "short",
        12,
        [("rate(nero_api_requests_total[5m]) * 60", ONE)],
    ),
    (
        ("GPU memory", "Memoria della GPU"),
        "mbytes",
        12,
        [
            ("max(nero_gpu_physical_vram_used_mb)", ("Used", "Usata")),
            ("max(nero_gpu_vram_budget_mb)", ("Allowed", "Consentita")),
        ],
    ),
    (("GPU load", "Carico della GPU"), "percent", 12, [("max(nero_gpu_utilization_pct)", ONE)]),
    (
        ("GPU temperature", "Temperatura della GPU"),
        "celsius",
        12,
        [("max(nero_gpu_temperature_celsius)", ONE)],
    ),
    (("GPU power", "Potenza della GPU"), "watt", 12, [("max(nero_gpu_power_watts)", ONE)]),
    (
        ("Safety checks per hour", "Controlli di sicurezza all'ora"),
        "short",
        12,
        [
            ("increase(nero_harness_hooks_fired_total[1h])", ("Done", "Fatti")),
            ("increase(nero_harness_hooks_blocked_total[1h])", ("Blocked", "Bloccati")),
            (
                "increase(nero_gateway_mcp_rug_pulls_blocked_total[1h])",
                ("Changed tools refused", "Strumenti cambiati rifiutati"),
            ),
            ("nero_sentinel_forensic_incidents", ("Incidents", "Incidenti")),
        ],
    ),
    (
        ("Models that do not answer", "Modelli che non rispondono"),
        "short",
        12,
        [
            ("nero_router_open_circuits", ("Set aside now", "Messi da parte ora")),
            ("increase(nero_router_failovers_total[1h])", ("Switches per hour", "Cambi all'ora")),
        ],
    ),
    (
        ("Traces sent per hour", "Tracce inviate all'ora"),
        "short",
        8,
        [("increase(nero_otlp_spans_exported_total[1h])", ONE)],
    ),
    (
        ("Qdrant requests per minute", "Richieste a Qdrant al minuto"),
        "short",
        8,
        [("sum(rate(rest_responses_total[5m])) * 60", ONE)],
    ),
    (("Stored measurements", "Misure conservate"), "short", 8, [('sum(vm_rows{type=~"storage/.*"})', ONE)]),
]


def series(
    title: Words, lang: int, place: tuple[int, int, int, int], unit: str, targets: list[Panel]
) -> Panel:
    limits = {"min": 0, "max": 100} if unit == "percent" else {"min": 0}
    return panel(
        "timeseries",
        title,
        lang,
        place,
        targets=[{**target, "refId": chr(ord("A") + i)} for i, target in enumerate(targets)],
        options={
            "tooltip": {"mode": "multi", "sort": "desc"},
            "legend": {"displayMode": "list", "showLegend": targets[0]["legendFormat"] != ""},
        },
        fieldConfig={
            "defaults": {
                "unit": unit,
                "noValue": ("Not measured", "Non misurato")[lang],
                "decimals": 0 if unit == "short" else 1,
                **limits,
                "custom": {"lineWidth": 2, "fillOpacity": 8, "spanNulls": False},
            },
            "overrides": [],
        },
    )


def system(lang: int) -> Panel:
    panels, x, y = [], 0, 0
    for title, unit, width, drawn in SYSTEM:
        targets = [query(expr, legend[lang]) for expr, legend in drawn]
        panels.append(series(title, lang, (x, y, width, 7), unit, targets))
        x += width
        if x == 24:
            x, y = 0, y + 7
    return {
        "title": ("NERO system", "Sistema NERO (italiano)")[lang],
        "tags": ["nero"],
        "refresh": "10s",
        "time": {"from": "now-1h", "to": "now"},
        "panels": panels,
    }


# The addresses stand in the console and in the documents.
DASHBOARDS = {"nero-databases": databases, "nero-ai-v6-obs": system}


def build() -> dict[str, str]:
    files = {}
    for uid, describe in DASHBOARDS.items():
        for lang, code in enumerate(LANGUAGES):
            other = LANGUAGES[1 - lang]
            page = describe(lang)
            for number, item in enumerate(page["panels"], start=1):
                item["id"] = number
            page |= {
                "uid": uid if code == "en" else f"{uid}-it",
                "schemaVersion": 39,
                "timezone": "browser",
                "links": [
                    {
                        "type": "link",
                        "title": {"en": "English", "it": "Italiano"}[other],
                        "url": f"/d/{uid if other == 'en' else f'{uid}-it'}",
                        "keepTime": True,
                        "includeVars": True,
                    }
                ],
            }
            files[f"{page['uid']}.json"] = json.dumps(page, indent=1, ensure_ascii=False) + "\n"
    return files


if __name__ == "__main__":
    for name, text in build().items():
        (OUT / name).write_text(text, encoding="utf-8")
