//! Runnable 100% Rust Control Plane & Mission Control Server (`nero-apid`).
//!
//! Environment variables:
//! - `NERO_API_BIND` (default: `127.0.0.1:8000`)
//! - `NERO_ADMIN_TOKEN` (constant-time admin auth; required when `NERO_ENV=production`)
//! - `NERO_VALKEY_ADDR` (live Valkey 9 address e.g. `valkey://127.0.0.1:6379/0`)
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

    if env_mode == "production" && admin_token.is_empty() {
        return Err("NERO_ADMIN_TOKEN is mandatory when NERO_ENV=production".into());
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

    let app = build_router(control_plane);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!(
        "nero-apid v{VERSION} (PG19 hydrated: {} memories, {} missions, {} goals, {} sessions, {} goal_runs, {} schedules; cron worker: active) listening on http://{bind_addr}",
        h.memories, h.missions, h.goals, h.sessions, h.goal_runs, h.schedules
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
