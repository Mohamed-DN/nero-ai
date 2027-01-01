//! Other monitoring systems: registering them, reading them on a schedule, and their problems.

use crate::sentinel_inventory::{require_admin, ApiError};
use crate::NeroControlPlane;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use nero_sentinel::monitors::{self, Failure, MetricRows, Monitor, MonitorConfig};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub(crate) struct MetricParams {
    target: String,
    group: String,
}

fn not_found(name: &str) -> ApiError {
    (
        StatusCode::NOT_FOUND,
        format!("monitoring system '{name}' is not registered"),
    )
}

impl NeroControlPlane {
    fn contact_allowed(&self) -> Result<(), ApiError> {
        if self.gateway.kill_switch_enabled() {
            return Err((
                StatusCode::CONFLICT,
                "the kill switch is on: no system is contacted".to_string(),
            ));
        }
        Ok(())
    }

    pub(crate) async fn read_monitor(&self, config: MonitorConfig) {
        let reading = monitors::collect(&config).await;
        // Like a database check, a late reading must not bring back a removed system.
        let _changes = self.inventory_lock.lock().await;
        if self
            .sentinel
            .monitors
            .apply_reading(&config, reading.clone())
        {
            self.sentinel
                .alerts
                .reconcile_monitor(&config.name, &reading);
        }
    }
}

pub(crate) async fn list_monitors(State(st): State<Arc<NeroControlPlane>>) -> Json<Vec<Monitor>> {
    Json(st.sentinel.monitors.list())
}

pub(crate) async fn register_monitor(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Json(config): Json<MonitorConfig>,
) -> Result<(StatusCode, Json<Monitor>), ApiError> {
    require_admin(&st, &headers)?;
    let refused = |e: String| (StatusCode::UNPROCESSABLE_ENTITY, e);
    config.validate().map_err(|e| refused(e.to_string()))?;
    let _changes = st.inventory_lock.lock().await;
    // Alerts are kept by name, so a name belongs to one thing only.
    if st.sentinel.fleet.get(&config.name).is_some() {
        return Err((
            StatusCode::CONFLICT,
            format!("'{}' is the name of a database", config.name),
        ));
    }
    st.pg
        .record_write(
            "sentinel.upsert_monitor",
            st.pg.upsert_sentinel_monitor(&config).await,
        )
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    let name = config.name.clone();
    st.sentinel
        .monitors
        .register(config)
        .map_err(|e| refused(e.to_string()))?;
    let monitor = st
        .sentinel
        .monitors
        .get(&name)
        .ok_or_else(|| not_found(&name))?;
    Ok((StatusCode::CREATED, Json(monitor)))
}

pub(crate) async fn remove_monitor(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    require_admin(&st, &headers)?;
    let _changes = st.inventory_lock.lock().await;
    if st.sentinel.monitors.get(&name).is_none() {
        return Err(not_found(&name));
    }
    st.pg
        .record_write(
            "sentinel.delete_monitor",
            st.pg.delete_sentinel_monitor(&name).await,
        )
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    st.sentinel.monitors.remove(&name);
    st.sentinel.alerts.forget_target(&name);
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn check_monitor(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Monitor>, ApiError> {
    require_admin(&st, &headers)?;
    st.contact_allowed()?;
    let monitor = st
        .sentinel
        .monitors
        .get(&name)
        .ok_or_else(|| not_found(&name))?;
    st.read_monitor(monitor.config).await;
    st.sentinel
        .monitors
        .get(&name)
        .map(Json)
        .ok_or_else(|| not_found(&name))
}

/// The latest values of a metric group in Enterprise Manager.
pub(crate) async fn monitor_metrics(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Query(params): Query<MetricParams>,
) -> Result<Json<MetricRows>, ApiError> {
    require_admin(&st, &headers)?;
    st.contact_allowed()?;
    let monitor = st
        .sentinel
        .monitors
        .get(&name)
        .ok_or_else(|| not_found(&name))?;
    monitors::latest_metrics(&monitor.config, &params.target, &params.group)
        .await
        .map(Json)
        .map_err(|failure| {
            let status = match failure {
                Failure::NotRead(_) => StatusCode::UNPROCESSABLE_ENTITY,
                Failure::Unreachable(_) => StatusCode::BAD_GATEWAY,
            };
            (status, failure.into_text())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuResourceManager, ModelRouter, ToolGateway};
    use axum::{extract::RawQuery, response::IntoResponse, routing::get, Router};
    use nero_sentinel::alerts::AlertSeverity;
    use nero_sentinel::fleet::TargetState;
    use serde_json::json;

    /// Answers as the reference of Enterprise Manager 24.1 describes.
    async fn enterprise_manager() -> u16 {
        async fn incidents(
            headers: HeaderMap,
            RawQuery(query): RawQuery,
        ) -> axum::response::Response {
            // em_reader:secret
            if headers.get("authorization").map(|v| v.as_bytes())
                != Some(b"Basic ZW1fcmVhZGVyOnNlY3JldA==")
            {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let incident = |id: i64, severity: &str, target: &str, suppressed: bool| {
                json!({
                    "id": format!("{id:032X}"), "displayId": id, "isOpen": true, "status": "new",
                    "severity": severity, "message": format!("message of {id}"),
                    "timeCreated": "2026-12-31T12:17:56.000Z",
                    "timeUpdated": "2026-12-31T12:17:56.000Z",
                    "targets": [{"name": target, "typeName": "oracle_database"}],
                    "suppressionStatus": {"isSuppressed": suppressed}
                })
            };
            let second = query.is_some_and(|q| q.contains("page="));
            let (items, links) = if second {
                (
                    vec![
                        incident(3, "FATAL", "crm", true),
                        incident(4, "CLEAR", "crm", false),
                    ],
                    json!({"self": {"href": "/em/api/incidents?page=Mg%3D%3D"}}),
                )
            } else {
                (
                    vec![
                        incident(1, "CRITICAL", "orders", false),
                        incident(2, "WARNING", "crm", false),
                    ],
                    json!({"next": {"href": "/em/api/incidents?page=Mg%3D%3D&limit=200"}}),
                )
            };
            Json(json!({"count": items.len(), "items": items, "links": links})).into_response()
        }
        async fn targets() -> Json<serde_json::Value> {
            let target = |name: &str, status: &str| {
                json!({"id": "AB12", "name": name, "typeName": "oracle_database",
                       "displayName": name, "typeDisplayName": "Database", "owner": "SYSMAN",
                       "status": status})
            };
            let items = [
                target("orders", "DOWN"),
                target("crm", "DOWN"),
                target("hr", "UP"),
            ];
            Json(json!({"count": 3, "items": items, "links": {}}))
        }
        async fn latest() -> Json<serde_json::Value> {
            Json(json!({
                "targetName": "orders", "targetTypeName": "oracle_database", "targetId": "AB12",
                "metricGroupName": "problemTbsp", "timeCollected": "2026-12-31T21:35:55.000Z",
                "count": 1, "items": [{"name": "USERS", "pctUsed": "91.5"}], "links": {}
            }))
        }
        let app = Router::new()
            .route("/em/api/incidents", get(incidents))
            .route("/em/api/targets", get(targets))
            .route(
                "/em/api/targets/AB12/metricGroups/problemTbsp/latestData",
                get(latest),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move { axum::serve(listener, app).await });
        port
    }

    #[tokio::test]
    async fn enterprise_manager_is_read_and_its_problems_become_alerts() {
        std::env::set_var("NERO_SENTINEL_SECRET_TEST_EM", "secret");
        let port = enterprise_manager().await;
        let st = Arc::new(NeroControlPlane::new(
            Arc::new(ToolGateway::new().with_admin_token("admin")),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(ModelRouter::from_env()),
        ));
        let config: MonitorConfig = serde_json::from_value(json!({
            "name": "em", "kind": "enterprise_manager",
            "address": format!("http://127.0.0.1:{port}/em"),
            "username": "em_reader", "credential_ref": "TEST_EM"
        }))
        .expect("config");
        let mut headers = HeaderMap::new();
        let refused = register_monitor(
            State(Arc::clone(&st)),
            headers.clone(),
            Json(config.clone()),
        );
        assert_eq!(
            refused.await.expect_err("no token").0,
            StatusCode::UNAUTHORIZED
        );
        headers.insert("x-nero-admin-token", "admin".parse().expect("header"));
        let registered =
            register_monitor(State(Arc::clone(&st)), headers.clone(), Json(config)).await;
        assert_eq!(registered.expect("registered").0, StatusCode::CREATED);

        let read = check_monitor(State(Arc::clone(&st)), headers.clone(), Path("em".into()))
            .await
            .expect("read")
            .0
            .reading;
        assert_eq!(read.state, TargetState::Online, "{:?}", read.error);
        assert_eq!((read.objects, read.objects_down), (Some(3), Some(2)));
        let found: Vec<_> = read
            .problems
            .iter()
            .map(|p| (p.object.as_str(), p.check.as_str(), p.severity, p.handled))
            .collect();
        // "orders" is down and has a critical incident, so it is listed once.
        assert_eq!(
            found,
            [
                ("orders", "#1", AlertSeverity::Critical, false),
                ("crm", "#2", AlertSeverity::Warning, false),
                ("crm", "#3", AlertSeverity::Critical, true),
            ]
        );
        assert_eq!(st.sentinel.alerts.active().len(), 2);

        let params = |group: &str| {
            Query(MetricParams {
                target: "orders".into(),
                group: group.into(),
            })
        };
        let rows = monitor_metrics(
            State(Arc::clone(&st)),
            headers.clone(),
            Path("em".into()),
            params("problemTbsp"),
        )
        .await
        .expect("metrics")
        .0;
        assert_eq!(rows.items[0]["pctUsed"].as_deref(), Some("91.5"));
        let escaped = monitor_metrics(
            State(Arc::clone(&st)),
            headers.clone(),
            Path("em".into()),
            params("../../../incidents"),
        );
        assert_eq!(
            escaped.await.expect_err("other path").0,
            StatusCode::BAD_GATEWAY
        );

        remove_monitor(State(Arc::clone(&st)), headers, Path("em".into()))
            .await
            .expect("removed");
        assert!(st.sentinel.alerts.active().is_empty());
    }
}
