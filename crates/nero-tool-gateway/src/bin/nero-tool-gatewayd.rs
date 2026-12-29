//! Runnable Rust HTTP daemon for the NERO AI v4.0 Zero-Trust Tool & MCP 2026-07-28 Gateway.
//!
//! Environment variables:
//! - `NERO_TOOL_GATEWAY_BIND` (default: `127.0.0.1:8092`)
//! - `NERO_ADMIN_TOKEN` (enables constant-time admin auth; required when `NERO_ENV=production`)
//! - `NERO_VALKEY_ADDR` (optional live Valkey 9 `host:port` or `valkey://host:port/0`)
//! - `NERO_OPA_URL` (optional live OPA v1 PDP URL e.g. `http://127.0.0.1:8181/v1/data/nero/tools`)
//! - `NERO_ALLOWED_ORIGINS` (comma-separated allowed MCP `Origin` headers)

use nero_tool_gateway::{build_router, opa::OpaHttpClient, valkey::ValkeyClient, ToolGateway};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr =
        std::env::var("NERO_TOOL_GATEWAY_BIND").unwrap_or_else(|_| "127.0.0.1:8092".to_string());
    let env_mode = std::env::var("NERO_ENV").unwrap_or_else(|_| "development".to_string());
    let admin_token = std::env::var("NERO_ADMIN_TOKEN").unwrap_or_default();

    let parsed_bind: std::net::SocketAddr = bind_addr
        .parse()
        .map_err(|e| format!("invalid NERO_TOOL_GATEWAY_BIND '{bind_addr}': {e}"))?;
    let allow_non_loopback =
        std::env::var("NERO_ALLOW_NON_LOOPBACK").is_ok_and(|v| v.trim() == "1");
    let trusted_loopback_proxy =
        std::env::var("NERO_TRUSTED_LOOPBACK_PROXY").is_ok_and(|v| v.trim() == "1");
    if !parsed_bind.ip().is_loopback() && !allow_non_loopback {
        return Err(format!(
            "refusing to bind non-loopback address {parsed_bind} without NERO_ALLOW_NON_LOOPBACK=1"
        )
        .into());
    }
    if !parsed_bind.ip().is_loopback() && env_mode == "production" && !trusted_loopback_proxy {
        return Err(format!(
            "refusing non-loopback production bind {parsed_bind} without NERO_TRUSTED_LOOPBACK_PROXY=1"
        )
        .into());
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
            "nero-tool-gatewayd: NERO_ADMIN_TOKEN unset in {env_mode}; generated fail-closed ephemeral admin token"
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
    if let Ok(origins_csv) = std::env::var("NERO_ALLOWED_ORIGINS") {
        let origins: Vec<String> = origins_csv
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        gw = gw.with_allowed_origins(origins);
    }

    let gateway = Arc::new(gw);
    let app = build_router(gateway);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!("nero-tool-gatewayd v0.4.0 listening on http://{bind_addr}");

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
