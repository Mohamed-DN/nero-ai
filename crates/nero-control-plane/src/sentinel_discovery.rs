//! Searching for databases on the allowed addresses, when the operator asks for it.

use crate::sentinel_inventory::{require_admin, ApiError};
use crate::NeroControlPlane;
use axum::{extract::State, http::HeaderMap, http::StatusCode, Json};
use jiff::Timestamp;
use nero_sentinel::discovery::{DiscoveryError, DiscoveryProblem, DiscoveryScope, FoundDatabase};
use serde::Serialize;
use std::net::IpAddr;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Search {
    finished_at: Timestamp,
    addresses: usize,
    /// The kill switch was turned on before the end.
    interrupted: bool,
    found: Vec<Found>,
    problems: Vec<DiscoveryProblem>,
}

#[derive(Debug, Clone, Serialize)]
struct Found {
    #[serde(flatten)]
    database: FoundDatabase,
    /// Name of the registered target with this address and port.
    registered_as: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct DiscoveryStatus {
    addresses: usize,
    ssh: bool,
    running: bool,
    /// Why no search can start.
    error: Option<String>,
    last: Option<Search>,
}

pub(crate) async fn discovery_status(
    State(st): State<Arc<NeroControlPlane>>,
) -> Json<DiscoveryStatus> {
    let scope = DiscoveryScope::from_env();
    let (running, last) = match st.discovery.try_lock() {
        Ok(last) => (false, last.clone()),
        Err(_) => (true, None),
    };
    Json(DiscoveryStatus {
        addresses: scope.as_ref().map_or(0, DiscoveryScope::address_count),
        ssh: scope.as_ref().is_ok_and(DiscoveryScope::uses_ssh),
        running,
        error: scope.err().map(|e| e.to_string()),
        last: last.map(|search| st.mark_registered(search)),
    })
}

/// Takes no address from the caller: the scope is set on the server.
pub(crate) async fn run_discovery(
    State(st): State<Arc<NeroControlPlane>>,
    headers: HeaderMap,
) -> Result<Json<Search>, ApiError> {
    require_admin(&st, &headers)?;
    let scope = DiscoveryScope::from_env().map_err(|e| {
        let status = match e {
            DiscoveryError::Off => StatusCode::CONFLICT,
            _ => StatusCode::UNPROCESSABLE_ENTITY,
        };
        (status, e.to_string())
    })?;
    st.search_databases(&scope).await.map(Json)
}

impl NeroControlPlane {
    async fn search_databases(&self, scope: &DiscoveryScope) -> Result<Search, ApiError> {
        if self.gateway.kill_switch_enabled() {
            return Err((
                StatusCode::CONFLICT,
                "the kill switch is on: no address is contacted".to_string(),
            ));
        }
        let mut last = self.discovery.try_lock().map_err(|_| {
            (
                StatusCode::CONFLICT,
                "a search is already running".to_string(),
            )
        })?;
        let gateway = Arc::clone(&self.gateway);
        let report = scope.run(move || gateway.kill_switch_enabled()).await;
        let search = self.mark_registered(Search {
            finished_at: Timestamp::now(),
            addresses: report.addresses,
            interrupted: self.gateway.kill_switch_enabled(),
            found: report
                .found
                .into_iter()
                .map(|database| Found {
                    database,
                    registered_as: None,
                })
                .collect(),
            problems: report.problems,
        });
        *last = Some(search.clone());
        Ok(search)
    }

    fn mark_registered(&self, mut search: Search) -> Search {
        let assets = self.sentinel.fleet.list();
        for found in &mut search.found {
            found.registered_as = assets
                .iter()
                .find(|asset| {
                    asset.config.port == found.database.port
                        && asset.config.host.parse::<IpAddr>() == Ok(found.database.address)
                })
                .map(|asset| asset.config.name.clone());
        }
        search
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GpuResourceManager, ModelRouter, ToolGateway};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn a_search_needs_the_token_and_marks_registered_databases() {
        let st = Arc::new(NeroControlPlane::new(
            Arc::new(ToolGateway::new().with_admin_token("secret")),
            Arc::new(GpuResourceManager::for_rtx_5070_ti(true)),
            Arc::new(ModelRouter::from_env()),
        ));
        let refused = run_discovery(State(Arc::clone(&st)), HeaderMap::new()).await;
        assert_eq!(refused.expect_err("no token").0, StatusCode::UNAUTHORIZED);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut question = [0; 8];
                if stream.read_exact(&mut question).await.is_ok() {
                    let _ = stream.write_all(b"S").await;
                }
            }
        });
        let config = serde_json::json!({
            "name": "orders", "engine": "postgresql", "host": "127.0.0.1", "port": port,
            "environment": "lab", "username": "m"
        });
        st.sentinel
            .fleet
            .register(serde_json::from_value(config).expect("target"))
            .expect("valid");
        let scope = DiscoveryScope::parse("127.0.0.1", &port.to_string(), [""; 3]).expect("scope");
        let search = st.search_databases(&scope).await.expect("search");
        assert_eq!(search.found[0].registered_as.as_deref(), Some("orders"));

        st.sentinel.fleet.remove("orders");
        let status = discovery_status(State(Arc::clone(&st))).await.0;
        let last = status.last.expect("kept");
        assert_eq!(last.found[0].registered_as, None);

        let _running = st.discovery.lock().await;
        let second = st.search_databases(&scope).await;
        assert_eq!(second.expect_err("running").0, StatusCode::CONFLICT);
    }
}
