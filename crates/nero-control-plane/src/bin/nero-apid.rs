//! Runnable 100% Rust Control Plane & Mission Control Server (`nero-apid`).
//!
//! Environment variables:
//! - `NERO_API_BIND` (default: `127.0.0.1:8000`)
//! - `NERO_ADMIN_TOKEN` (constant-time admin auth; required when `NERO_ENV=production`)
//! - `NERO_VALKEY_ADDR` (live Valkey 9 address e.g. `valkey://127.0.0.1:6379/0`)
//! - `NERO_SENTINEL_INTERVAL_SECS` (seconds between checks of the registered databases, default 300)
//! - `NERO_SENTINEL_SECRET_<REF>` or the file `<REF>` in `NERO_SENTINEL_SECRETS_DIR` (password of a target)
//! - `NERO_SENTINEL_CA_FILE` (PEM file with private certificate authorities for the targets)
//! - `NERO_OPA_URL` (live OPA v1 PDP URL e.g. `http://127.0.0.1:8181/v1/data/nero/tools`)

use nero_control_plane::{build_router, NeroControlPlane, VERSION};
use nero_gpu_manager::GpuResourceManager;
use nero_model_router::ModelRouter;
use nero_tool_gateway::{opa::OpaHttpClient, valkey::ValkeyClient, ToolGateway};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr = std::env::var("NERO_API_BIND").unwrap_or_else(|_| "127.0.0.1:8000".to_string());
    let env_mode = std::env::var("NERO_ENV").unwrap_or_else(|_| "development".to_string());
    let admin_token = std::env::var("NERO_ADMIN_TOKEN").unwrap_or_default();

    // Fail closed on accidental non-loopback exposure (e.g. 0.0.0.0) unless explicitly opted in.
    let parsed_bind: std::net::SocketAddr = bind_addr
        .parse()
        .map_err(|e| format!("invalid NERO_API_BIND '{bind_addr}': {e}"))?;
    let allow_non_loopback =
        std::env::var("NERO_ALLOW_NON_LOOPBACK").is_ok_and(|v| v.trim() == "1");
    let require_operator_auth =
        std::env::var("NERO_REQUIRE_OPERATOR_AUTH").is_ok_and(|v| v.trim() == "1");
    let trusted_loopback_proxy =
        std::env::var("NERO_TRUSTED_LOOPBACK_PROXY").is_ok_and(|v| v.trim() == "1");
    if !parsed_bind.ip().is_loopback() && !allow_non_loopback {
        return Err(format!(
            "refusing to bind non-loopback address {parsed_bind} without NERO_ALLOW_NON_LOOPBACK=1"
        )
        .into());
    }
    if !parsed_bind.ip().is_loopback()
        && env_mode == "production"
        && !require_operator_auth
        && !trusted_loopback_proxy
    {
        return Err(format!(
            "refusing unauthenticated non-loopback production bind {parsed_bind}: set NERO_REQUIRE_OPERATOR_AUTH=1 or NERO_TRUSTED_LOOPBACK_PROXY=1"
        )
        .into());
    }
    if !parsed_bind.ip().is_loopback() && !require_operator_auth {
        eprintln!(
            "nero-apid: bound to non-loopback {parsed_bind} with operator_auth=false (ensure host port publishing is restricted to 127.0.0.1 or set NERO_REQUIRE_OPERATOR_AUTH=1)"
        );
    }

    if env_mode == "production"
        && (admin_token.is_empty() || admin_token == "nero-podman-admin-dev")
    {
        return Err(
            "NERO_ADMIN_TOKEN must be set to a non-default secret when NERO_ENV=production".into(),
        );
    }

    let mut gw = ToolGateway::new();
    if !admin_token.is_empty() {
        gw = gw.with_admin_token(admin_token);
    } else {
        gw = gw.with_admin_token(ToolGateway::generate_ephemeral_admin_token());
        eprintln!(
            "nero-apid: NERO_ADMIN_TOKEN unset in {env_mode}; generated fail-closed ephemeral admin token"
        );
    }
    if let Ok(valkey_addr) = std::env::var("NERO_VALKEY_ADDR") {
        if !valkey_addr.trim().is_empty() {
            gw = gw.with_valkey(ValkeyClient::new(valkey_addr));
        }
    }
    if let Ok(opa_url) = std::env::var("NERO_OPA_URL") {
        if !opa_url.trim().is_empty() {
            gw = gw.with_opa(OpaHttpClient::new(opa_url));
        }
    }

    let gpu = Arc::new(GpuResourceManager::for_rtx_5070_ti(true));
    let router = Arc::new(ModelRouter::from_env());
    let control_plane = Arc::new(NeroControlPlane::new(Arc::new(gw), gpu, router));
    let h = control_plane.hydrate_from_pg().await;
    NeroControlPlane::spawn_cron_worker(Arc::clone(&control_plane));
    NeroControlPlane::spawn_gpu_sensor_poller(Arc::clone(&control_plane));
    NeroControlPlane::spawn_sentinel_collector(Arc::clone(&control_plane));
    NeroControlPlane::spawn_sentinel_notifier(Arc::clone(&control_plane));
    NeroControlPlane::spawn_library_reader(&control_plane);

    let app = build_router(control_plane);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!(
        "nero-apid v{VERSION} (PG19 hydrated: {} memories, {} missions, {} goals, {} sessions, {} goal_runs, {} schedules, {} database targets, {} errors; cron worker: active) listening on http://{bind_addr}",
        h.memories, h.missions, h.goals, h.sessions, h.goal_runs, h.schedules, h.targets, h.errors
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
