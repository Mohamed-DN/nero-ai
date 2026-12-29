//! Runnable Rust HTTP daemon for the RTX 5070 Ti (16 GB) GPU Resource Manager.

use nero_gpu_manager::{build_router, probe_nvidia_smi, GpuResourceManager};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind_addr =
        std::env::var("NERO_GPU_MANAGER_BIND").unwrap_or_else(|_| "127.0.0.1:8091".to_string());
    let wol_enabled = std::env::var("NERO_GPU_WOL_ENABLED")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);

    let manager = Arc::new(GpuResourceManager::for_rtx_5070_ti(wol_enabled));
    let poller_mgr = Arc::clone(&manager);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(15));
        loop {
            ticker.tick().await;
            if let Some(sample) = probe_nvidia_smi().await {
                poller_mgr.update_physical_sample(&sample).await;
            }
        }
    });
    let app = build_router(manager);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!("nero-gpu-managerd listening on http://{bind_addr}");

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
