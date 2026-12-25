//! Runnable Rust HTTP daemon for the NERO AI v3.1 Zero-Trust Tool & MCP Gateway.

use nero_tool_gateway::{build_router, ToolGateway};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr =
        std::env::var("NERO_TOOL_GATEWAY_BIND").unwrap_or_else(|_| "127.0.0.1:8092".to_string());

    let gateway = Arc::new(ToolGateway::new());
    let app = build_router(gateway);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!("nero-tool-gatewayd listening on http://{bind_addr}");

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
