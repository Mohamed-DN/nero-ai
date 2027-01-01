//! What was measured on a database over time, for the console and for `VictoriaMetrics`.

use crate::pg_store::PgStore;
use crate::sentinel_inventory::ApiError;
use crate::NeroControlPlane;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use nero_sentinel::fleet::{DatabaseAsset, TargetState};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::sync::Arc;

/// Measures drawn over time. Each is a number of `TargetReading` under this same name.
const MEASURES: [(&str, &str); 9] = [
    ("database_bytes", "Size of all databases in bytes."),
    ("storage_used_percent", "Storage used, percent."),
    (
        "max_tablespace_percent",
        "Fullest tablespace (Oracle), percent.",
    ),
    (
        "connections_used_percent",
        "Connections used of those allowed, percent.",
    ),
    (
        "wraparound_percent",
        "Transaction ids used before a forced stop (PostgreSQL), percent.",
    ),
    ("blocked_sessions", "Sessions that wait for a lock."),
    (
        "longest_idle_in_transaction_secs",
        "Oldest open transaction that does nothing, seconds.",
    ),
    (
        "replication_lag_seconds",
        "Delay of the slowest copy, seconds.",
    ),
    (
        "tables_without_statistics",
        "Tables never analysed (PostgreSQL) or without statistics (Oracle).",
    ),
];
const POINTS: i64 = 144;
const MAX_HOURS: i64 = 30 * 24;

#[derive(Debug, Deserialize)]
pub(crate) struct TrendQuery {
    hours: Option<i64>,
}

/// Points of equal length, the oldest first. A length without checks has no point.
#[derive(Debug, Serialize)]
pub(crate) struct Trend {
    from: i64,
    until: i64,
    step_seconds: i64,
    points: Vec<serde_json::Value>,
}

pub(crate) async fn target_trend(
    State(st): State<Arc<NeroControlPlane>>,
    Path(name): Path<String>,
    Query(query): Query<TrendQuery>,
) -> Result<Json<Trend>, ApiError> {
    if st.sentinel.fleet.get(&name).is_none() {
        return Err((StatusCode::NOT_FOUND, format!("'{name}' is not registered")));
    }
    let hours = query.hours.unwrap_or(24).clamp(1, MAX_HOURS);
    st.pg
        .load_trend(&name, hours)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))
}

impl PgStore {
    /// The worst value of each length: an average would hide a short peak.
    async fn load_trend(&self, name: &str, hours: i64) -> Result<Trend, String> {
        let until = jiff::Timestamp::now().as_second();
        let from = until - hours * 3_600;
        let step_seconds = hours * 3_600 / POINTS;
        let mut points = Vec::new();
        if self.is_configured() {
            let worst: String = MEASURES
                .iter()
                .map(|(measure, _)| format!(", '{measure}', max((reading->>'{measure}')::float8)"))
                .collect();
            points = self
                .rows(
                    "read the trend",
                    &format!(
                        "SELECT jsonb_strip_nulls(jsonb_build_object( \
                           'at', $2::bigint + slot * $3::bigint, \
                           'checks', count(*), \
                           'offline', count(*) FILTER (WHERE state = 'offline'){worst})) \
                         FROM sentinel.observations \
                         CROSS JOIN LATERAL (SELECT floor((extract(epoch FROM observed_at) - $2::bigint) \
                           / $3::bigint)::bigint AS slot) AS s \
                         WHERE target_name = $1 AND observed_at >= to_timestamp($2::bigint) \
                         GROUP BY slot ORDER BY slot"
                    ),
                    &[&name, &from, &step_seconds],
                )
                .await?
                .iter()
                .map(|row| row.get(0))
                .collect();
        }
        Ok(Trend {
            from,
            until,
            step_seconds,
            points,
        })
    }
}

/// What was measured at the last check. A value that is missing was not measured.
pub(crate) fn measure_metrics(assets: &[DatabaseAsset]) -> String {
    let readings: Vec<(&str, serde_json::Value)> = assets
        .iter()
        .filter(|asset| asset.reading.state == TargetState::Online)
        .filter_map(|asset| {
            let reading = serde_json::to_value(&asset.reading).ok()?;
            Some((asset.config.name.as_str(), reading))
        })
        .collect();
    let mut out = String::new();
    for (measure, help) in MEASURES {
        let _ = writeln!(
            out,
            "# HELP nero_sentinel_{measure} {help}\n# TYPE nero_sentinel_{measure} gauge"
        );
        for (target, reading) in &readings {
            if let Some(value) = reading[measure].as_f64() {
                // Target names are limited to characters that need no escaping in a label.
                let _ = writeln!(
                    out,
                    "nero_sentinel_{measure}{{target=\"{target}\"}} {value}"
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuResourceManager, ModelRouter, ToolGateway};
    use nero_sentinel::fleet::{TargetConfig, TargetReading};
    use std::time::Duration;

    fn asset(name: &str, reading: TargetReading) -> DatabaseAsset {
        let config: TargetConfig = serde_json::from_value(serde_json::json!({
            "name": name, "engine": "postgresql", "host": "192.0.2.10", "port": 5432,
            "environment": "lab", "username": "monitor"
        }))
        .expect("config");
        DatabaseAsset { config, reading }
    }

    #[test]
    fn a_value_that_was_not_measured_has_no_metric() {
        let online = TargetReading {
            state: TargetState::Online,
            connections_used_percent: Some(12.5),
            blocked_sessions: Some(0),
            ..TargetReading::default()
        };
        let offline = TargetReading {
            state: TargetState::Offline,
            ..online.clone()
        };
        let metrics = measure_metrics(&[asset("orders", online), asset("old", offline)]);
        assert!(metrics.contains("nero_sentinel_connections_used_percent{target=\"orders\"} 12.5"));
        assert!(metrics.contains("nero_sentinel_blocked_sessions{target=\"orders\"} 0"));
        assert!(!metrics.contains("nero_sentinel_replication_lag_seconds{"));
        assert!(!metrics.contains("old"));
    }

    #[test]
    fn every_measure_is_a_number_of_a_reading() {
        let all = serde_json::json!({
            "state": "online", "checked_at": null, "error": null, "problems": [],
            "database_bytes": 1, "storage_used_percent": 1.0, "max_tablespace_percent": 1.0,
            "connections_used_percent": 1.0, "wraparound_percent": 1.0, "blocked_sessions": 1,
            "longest_idle_in_transaction_secs": 1, "replication_lag_seconds": 1,
            "tables_without_statistics": 1
        });
        let reading: TargetReading = serde_json::from_value(all).expect("reading");
        let metrics = measure_metrics(&[asset("a", reading)]);
        assert_eq!(metrics.matches("{target=\"a\"}").count(), MEASURES.len());
    }

    /// `NERO_DATABASE_URL=... cargo test -p nero-control-plane trend -- --ignored`
    #[tokio::test]
    #[ignore = "needs PostgreSQL with the migrations applied"]
    async fn a_trend_keeps_the_worst_value_and_shows_gaps() {
        let st = NeroControlPlane::new(
            Arc::new(ToolGateway::new()),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(ModelRouter::new(3, Duration::from_secs(5))),
        );
        let name = format!("trend-{}", uuid::Uuid::new_v4());
        let config = asset(&name, TargetReading::default()).config;
        st.pg.upsert_sentinel_target(&config).await.expect("target");
        let now = jiff::Timestamp::now().as_second();
        for (ago, used) in [
            (5 * 3_600, Some(10.0)),
            (5 * 3_600 - 1, Some(90.0)),
            (60, None),
        ] {
            let reading = TargetReading {
                state: used.map_or(TargetState::Offline, |_| TargetState::Online),
                checked_at: jiff::Timestamp::from_second(now - ago).ok(),
                connections_used_percent: used,
                ..TargetReading::default()
            };
            let saved = st.pg.insert_sentinel_observation(&name, &reading).await;
            saved.expect("reading");
        }
        let trend = st.pg.load_trend(&name, 24).await.expect("trend");
        st.pg.delete_sentinel_target(&name).await.expect("clean");
        assert_eq!(trend.step_seconds, 600);
        let worst = trend
            .points
            .iter()
            .filter_map(|p| p["connections_used_percent"].as_f64());
        assert_eq!(worst.fold(0.0, f64::max), 90.0);
        let last = trend.points.last().expect("last");
        assert_eq!((&last["offline"], &last["checks"]), (&1.into(), &1.into()));
        assert!(last.get("connections_used_percent").is_none());
    }
}
