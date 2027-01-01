//! Sentinel inventory: registering targets, checking them on a schedule, and their history.

use crate::NeroControlPlane;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nero_sentinel::monitors::MonitorConfig;
use nero_sentinel::{
    collector,
    fleet::{audit_database_5_pillars, DatabaseAsset, TargetConfig, TargetReading, TargetState},
};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;

const DEFAULT_INTERVAL_SECS: u64 = 300;
const MIN_INTERVAL_SECS: u64 = 15;
const MAX_PARALLEL_CHECKS: usize = 8;
const PRUNE_EVERY: Duration = Duration::from_secs(3600);
const MAX_HISTORY: i64 = 500;

pub(crate) type ApiError = (StatusCode, String);

#[derive(Debug, Serialize)]
pub(crate) struct RegisteredTarget {
    target: DatabaseAsset,
    /// False when no PostgreSQL is configured, so the target is forgotten at the next restart.
    persisted: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct HistoryParams {
    limit: Option<i64>,
}

pub(crate) fn require_admin(st: &NeroControlPlane, headers: &HeaderMap) -> Result<(), ApiError> {
    if st.gateway.verify_admin_headers(headers) {
        Ok(())
    } else {
        Err((StatusCode::UNAUTHORIZED, "admin token required".to_string()))
    }
}

fn not_found(name: &str) -> ApiError {
    (
        StatusCode::NOT_FOUND,
        format!("target '{name}' is not registered"),
    )
}

pub(crate) async fn register_target(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(config): Json<TargetConfig>,
) -> Result<(StatusCode, Json<RegisteredTarget>), ApiError> {
    require_admin(&st, &headers)?;
    config
        .validate()
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;

    let _changes = st.inventory_lock.lock().await;
    if st.sentinel.monitors.get(&config.name).is_some() {
        return Err((
            StatusCode::CONFLICT,
            format!("'{}' is the name of a monitoring system", config.name),
        ));
    }
    st.pg
        .record_write(
            "sentinel.upsert_target",
            st.pg.upsert_sentinel_target(&config).await,
        )
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    let name = config.name.clone();
    st.sentinel
        .fleet
        .register(config)
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
    let target = st
        .sentinel
        .fleet
        .get(&name)
        .ok_or_else(|| not_found(&name))?;
    Ok((
        StatusCode::CREATED,
        Json(RegisteredTarget {
            target,
            persisted: st.pg.is_configured(),
        }),
    ))
}

pub(crate) async fn remove_target(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&st, &headers)?;
    st.remove_database(&name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn check_target(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<DatabaseAsset>, ApiError> {
    require_admin(&st, &headers)?;
    st.check_database(&name).await.map(Json)
}

pub(crate) async fn target_history(
    State(st): State<Arc<NeroControlPlane>>,
    Path(name): Path<String>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Vec<TargetReading>>, ApiError> {
    if st.sentinel.fleet.get(&name).is_none() {
        return Err(not_found(&name));
    }
    let limit = params.limit.unwrap_or(100).clamp(1, MAX_HISTORY);
    st.pg
        .load_sentinel_observations(&name, limit)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))
}

enum Check {
    Database(TargetConfig),
    Monitor(MonitorConfig),
}

impl NeroControlPlane {
    /// Removes a target with its history and its alerts.
    pub(crate) async fn remove_database(&self, name: &str) -> Result<(), ApiError> {
        let _changes = self.inventory_lock.lock().await;
        if self.sentinel.fleet.get(name).is_none() {
            return Err(not_found(name));
        }
        self.pg
            .record_write(
                "sentinel.delete_target",
                self.pg.delete_sentinel_target(name).await,
            )
            .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
        self.sentinel.fleet.remove(name);
        self.sentinel.alerts.forget_target(name);
        Ok(())
    }

    pub(crate) async fn check_database(&self, name: &str) -> Result<DatabaseAsset, ApiError> {
        if self.gateway.kill_switch_enabled() {
            return Err((
                StatusCode::CONFLICT,
                "the kill switch is on: no database is contacted".to_string(),
            ));
        }
        let find = || self.sentinel.fleet.get(name).ok_or_else(|| not_found(name));
        self.check_and_record(find()?.config).await;
        find()
    }

    pub(crate) async fn check_and_record(&self, config: TargetConfig) {
        let reading = collector::collect(&config).await;
        // A target changed or removed in the meantime must not get this reading, in memory or
        // in its history.
        let _changes = self.inventory_lock.lock().await;
        if self.sentinel.fleet.apply_reading(&config, reading.clone()) {
            let saved = self
                .pg
                .insert_sentinel_observation(&config.name, &reading)
                .await;
            let _ = self.pg.record_write("sentinel.insert_observation", saved);
            if let Some(asset) = self.sentinel.fleet.get(&config.name) {
                self.sentinel
                    .alerts
                    .reconcile(&audit_database_5_pillars(&asset), asset.reading.state);
            }
        }
    }

    /// Checks every registered target and reads every other monitoring system once, a few at a
    /// time. Does nothing while the kill switch is on.
    pub async fn check_all_targets(self: &Arc<Self>) -> usize {
        let databases = self.sentinel.fleet.list().into_iter();
        let monitors = self.sentinel.monitors.list().into_iter();
        let mut pending = databases
            .map(|asset| Check::Database(asset.config))
            .chain(monitors.map(|monitor| Check::Monitor(monitor.config)));
        let mut running = JoinSet::new();
        let mut checked = 0;
        loop {
            while running.len() < MAX_PARALLEL_CHECKS && !self.gateway.kill_switch_enabled() {
                let Some(check) = pending.next() else { break };
                let cp = Arc::clone(self);
                running.spawn(async move {
                    match check {
                        Check::Database(config) => cp.check_and_record(config).await,
                        Check::Monitor(config) => cp.read_monitor(config).await,
                    }
                });
            }
            match running.join_next().await {
                Some(Ok(())) => checked += 1,
                Some(Err(e)) => eprintln!("[sentinel] check stopped: {e}"),
                None => return checked,
            }
        }
    }

    /// Starts the periodic check (`NERO_SENTINEL_INTERVAL_SECS`, default 300, at least 15).
    pub fn spawn_sentinel_collector(cp: Arc<Self>) {
        let secs = std::env::var("NERO_SENTINEL_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_INTERVAL_SECS)
            .max(MIN_INTERVAL_SECS);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(secs));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut last_prune: Option<std::time::Instant> = None;
            loop {
                ticker.tick().await;
                cp.check_all_targets().await;
                let indexed = cp.index_notes().await;
                let _ = cp.pg.record_write("notes.index", indexed);
                if last_prune.is_none_or(|t| t.elapsed() >= PRUNE_EVERY) {
                    let pruned = cp.pg.prune_sentinel_history().await;
                    let _ = cp.pg.record_write("sentinel.prune_history", pruned);
                    last_prune = Some(std::time::Instant::now());
                }
            }
        });
    }

    pub(crate) fn sentinel_target_metrics(&self) -> String {
        let assets = self.sentinel.fleet.list();
        let mut out = format!(
            "# HELP nero_sentinel_targets Registered database targets.\n\
             # TYPE nero_sentinel_targets gauge\n\
             nero_sentinel_targets {}\n\
             # HELP nero_sentinel_target_up Last check of a target: 1 reachable, 0 not. Absent until checked.\n\
             # TYPE nero_sentinel_target_up gauge\n",
            assets.len()
        );
        for asset in &assets {
            let up = match asset.reading.state {
                TargetState::Online => 1,
                TargetState::Offline => 0,
                TargetState::Unknown => continue,
            };
            // Target names are limited to characters that need no escaping in a label.
            let _ = writeln!(
                out,
                "nero_sentinel_target_up{{target=\"{}\"}} {up}",
                asset.config.name
            );
        }
        out.push_str(&crate::sentinel_history::measure_metrics(&assets));
        out
    }
}
