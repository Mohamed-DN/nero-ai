use criterion::{criterion_group, criterion_main, Criterion};
use nero_contracts::{AlignmentVariant, GpuPriority, InferenceEngine, ModelSpec};
use nero_gpu_manager::{GpuResourceManager, LeaseRequest};

fn bench_resident_lease_acquisition(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let mgr = GpuResourceManager::for_rtx_5070_ti(false);
    rt.block_on(async {
        mgr.register_model(ModelSpec {
            model_id: "qwen4-35b-a3b-uncensored-stq-16gb".to_string(),
            profile: "general".to_string(),
            alignment_variant: AlignmentVariant::Uncensored,
            primary_engine: InferenceEngine::Basalt,
            fallback_engine: InferenceEngine::LlamaCpp,
            quantization: "STQ-Trellis-3.00bpw".to_string(),
            estimated_vram_mb: 13_200,
            context_length: 32_768,
            speculative_mode: Some("dflash".to_string()),
        })
        .await
        .expect("register model");
    });

    c.bench_function("gpu_manager_resident_lease_roundtrip", |b| {
        b.to_async(&rt).iter(|| async {
            let grant = mgr
                .acquire_lease(LeaseRequest {
                    requester: "nero-core".to_string(),
                    model_id: "qwen4-35b-a3b-uncensored-stq-16gb".to_string(),
                    priority: GpuPriority::P1InteractiveChat,
                    prefix_key: Some("core-prefix".to_string()),
                    ttl_secs: Some(60),
                })
                .await
                .expect("lease");
            mgr.release_lease(grant.lease_id).await.expect("release");
        });
    });
}

criterion_group!(benches, bench_resident_lease_acquisition);
criterion_main!(benches);
