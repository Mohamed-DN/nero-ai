//! Runnable Rust OpenAI-Compatible Model Router Daemon (`nero-model-routerd`).

use nero_model_router::{build_router, ModelRouter};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr =
        std::env::var("NERO_MODEL_ROUTER_BIND").unwrap_or_else(|_| "127.0.0.1:8090".to_string());

    let router = Arc::new(ModelRouter::with_default_nero_profiles());
    let app = build_router(router);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!("nero-model-routerd v0.4.0 listening on http://{bind_addr}");

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
