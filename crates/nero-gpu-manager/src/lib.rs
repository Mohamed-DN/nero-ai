//! High-performance async GPU Resource Manager for a single NVIDIA RTX 5070 Ti (16 GB VRAM).
//!
//! Guarantees:
//! - Hard VRAM ceiling enforcement (`vram_budget_mb`, default 14,800 MiB).
//! - Exclusive large-model residency (never assumes two 30B-class models fit together).
//! - Priority arbitration (`P0 Interactive Voice` -> `P4 Arena Benchmarks`).
//! - Prefix-cache affinity (avoids unnecessary model swaps when matching model is resident).
//! - Graceful checkpointed preemption, automatic engine failover, OOM recovery, and optional WoL.

use chrono::{DateTime, Utc};
use nero_contracts::{GpuLeaseState, GpuPriority, GpuTelemetry, InferenceEngine, ModelSpec};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Hard errors emitted by the GPU lease manager.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum GpuError {
    #[error("unknown model profile or id: {0}")]
    UnknownModel(String),
    #[error("model '{model_id}' requires {required_mb} MiB which exceeds safe VRAM budget {budget_mb} MiB")]
    VramBudgetExceeded {
        model_id: String,
        required_mb: u32,
        budget_mb: u32,
    },
    #[error("workstation GPU is offline; request queued (wol_requested={wol_requested})")]
    WorkstationOffline { wol_requested: bool },
    #[error("higher or equal priority lease ({active_priority:?}) is currently holding GPU")]
    PreemptionDenied { active_priority: GpuPriority },
    #[error("lease not found: {0}")]
    LeaseNotFound(Uuid),
    #[error("thermal throttle active ({temp_c}C >= {limit_c}C)")]
    ThermalThrottle { temp_c: u32, limit_c: u32 },
}

/// Request to acquire exclusive or shared-resident GPU access for an inference step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseRequest {
    pub requester: String,
    pub model_id: String,
    pub priority: GpuPriority,
    pub prefix_key: Option<String>,
}

/// Granted lease handle returned to callers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseGrant {
    pub lease_id: Uuid,
    pub requester: String,
    pub model_id: String,
    pub engine: InferenceEngine,
    pub priority: GpuPriority,
    pub prefix_cache_hit: bool,
    pub preempted_lease_id: Option<Uuid>,
    pub granted_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
struct ActiveLease {
    lease_id: Uuid,
    priority: GpuPriority,
}

#[derive(Debug)]
struct InnerState {
    device_name: String,
    total_vram_mb: u32,
    vram_budget_mb: u32,
    thermal_limit_c: f32,
    wol_enabled: bool,
    state: GpuLeaseState,
    models: HashMap<String, ModelSpec>,
    active_model_id: Option<String>,
    active_engine: Option<InferenceEngine>,
    active_vram_mb: u32,
    active_prefix_key: Option<String>,
    active_lease: Option<ActiveLease>,
    temperature_c: f32,
    power_watts: f32,
    swap_count: u64,
    prefix_cache_hits: u64,
    failover_count: u64,
    wol_requested: bool,
    preempted_checkpoints: Vec<Uuid>,
    offline_queue_depth: usize,
}

/// Async single-GPU resource manager for RTX 5070 Ti (16 GB Blackwell).
#[derive(Debug, Clone)]
pub struct GpuResourceManager {
    inner: Arc<Mutex<InnerState>>,
}

impl GpuResourceManager {
    /// Creates a new manager calibrated for an NVIDIA RTX 5070 Ti (16,384 MiB total, 14,800 MiB safe budget).
    #[must_use]
    pub fn for_rtx_5070_ti(wol_enabled: bool) -> Self {
        Self::new(
            "NVIDIA RTX 5070 Ti 16GB (sm_120)",
            16_384,
            14_800,
            86.0,
            wol_enabled,
        )
    }

    /// Creates a custom GPU manager with explicit VRAM and thermal limits.
    #[must_use]
    pub fn new(
        device_name: impl Into<String>,
        total_vram_mb: u32,
        vram_budget_mb: u32,
        thermal_limit_c: f32,
        wol_enabled: bool,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(InnerState {
                device_name: device_name.into(),
                total_vram_mb,
                vram_budget_mb: vram_budget_mb.min(total_vram_mb),
                thermal_limit_c,
                wol_enabled,
                state: GpuLeaseState::Idle,
                models: HashMap::new(),
                active_model_id: None,
                active_engine: None,
                active_vram_mb: 0,
                active_prefix_key: None,
                active_lease: None,
                temperature_c: 42.0,
                power_watts: 22.0,
                swap_count: 0,
                prefix_cache_hits: 0,
                failover_count: 0,
                wol_requested: false,
                preempted_checkpoints: Vec::new(),
                offline_queue_depth: 0,
            })),
        }
    }

    /// Registers a model specification (stock, uncensored, abliterated, unbound, or LoRA).
    pub async fn register_model(&self, spec: ModelSpec) -> Result<(), GpuError> {
        let mut guard = self.inner.lock().await;
        if spec.estimated_vram_mb > guard.vram_budget_mb {
            return Err(GpuError::VramBudgetExceeded {
                model_id: spec.model_id,
                required_mb: spec.estimated_vram_mb,
                budget_mb: guard.vram_budget_mb,
            });
        }
        guard.models.insert(spec.model_id.clone(), spec);
        Ok(())
    }

    /// Transitions the workstation online or offline (supports Wake-on-LAN signaling).
    pub async fn set_online(&self, online: bool) {
        let mut guard = self.inner.lock().await;
        if online {
            guard.state = GpuLeaseState::Idle;
            guard.wol_requested = false;
            guard.offline_queue_depth = 0;
        } else {
            guard.state = GpuLeaseState::Offline;
            guard.active_model_id = None;
            guard.active_engine = None;
            guard.active_vram_mb = 0;
            guard.active_lease = None;
            guard.power_watts = 0.0;
        }
    }

    /// Updates thermal and power readings (fed from NVML on real hardware).
    pub async fn update_hardware_sensors(&self, temperature_c: f32, power_watts: f32) {
        let mut guard = self.inner.lock().await;
        guard.temperature_c = temperature_c;
        guard.power_watts = power_watts;
    }

    /// Acquires a GPU lease with VRAM bounds, prefix-cache affinity, and priority preemption.
    pub async fn acquire_lease(&self, req: LeaseRequest) -> Result<LeaseGrant, GpuError> {
        let mut guard = self.inner.lock().await;

        if guard.state == GpuLeaseState::Offline {
            guard.offline_queue_depth += 1;
            if guard.wol_enabled {
                guard.wol_requested = true;
            }
            return Err(GpuError::WorkstationOffline {
                wol_requested: guard.wol_requested,
            });
        }

        if guard.temperature_c >= guard.thermal_limit_c {
            return Err(GpuError::ThermalThrottle {
                temp_c: guard.temperature_c as u32,
                limit_c: guard.thermal_limit_c as u32,
            });
        }

        let spec = guard
            .models
            .get(&req.model_id)
            .cloned()
            .ok_or_else(|| GpuError::UnknownModel(req.model_id.clone()))?;

        if spec.estimated_vram_mb > guard.vram_budget_mb {
            return Err(GpuError::VramBudgetExceeded {
                model_id: spec.model_id,
                required_mb: spec.estimated_vram_mb,
                budget_mb: guard.vram_budget_mb,
            });
        }

        let mut preempted_lease_id = None;
        if let Some(current) = guard.active_lease.clone() {
            if req.priority < current.priority {
                // Graceful preemption: checkpoint active workflow step and drain.
                guard.state = GpuLeaseState::Draining;
                preempted_lease_id = Some(current.lease_id);
                guard.preempted_checkpoints.push(current.lease_id);
                guard.active_lease = None;
            } else {
                return Err(GpuError::PreemptionDenied {
                    active_priority: current.priority,
                });
            }
        }

        let same_model_resident = guard.active_model_id.as_deref() == Some(spec.model_id.as_str());
        let mut prefix_cache_hit = false;

        let engine = if same_model_resident {
            if req.prefix_key.is_some() && guard.active_prefix_key == req.prefix_key {
                prefix_cache_hit = true;
                guard.prefix_cache_hits += 1;
            }
            guard.active_engine.unwrap_or(spec.primary_engine)
        } else {
            if guard.active_model_id.is_some() {
                guard.state = GpuLeaseState::Unloading;
                guard.active_vram_mb = 0;
                guard.swap_count += 1;
            }
            guard.state = GpuLeaseState::Loading;
            guard.active_model_id = Some(spec.model_id.clone());
            guard.active_engine = Some(spec.primary_engine);
            guard.active_vram_mb = spec.estimated_vram_mb;
            spec.primary_engine
        };

        let lease_id = Uuid::new_v4();
        guard.active_prefix_key = req.prefix_key;
        guard.active_lease = Some(ActiveLease {
            lease_id,
            priority: req.priority,
        });
        guard.state = GpuLeaseState::Serving;
        guard.power_watts = 240.0;

        Ok(LeaseGrant {
            lease_id,
            requester: req.requester,
            model_id: spec.model_id,
            engine,
            priority: req.priority,
            prefix_cache_hit,
            preempted_lease_id,
            granted_at: Utc::now(),
        })
    }

    /// Releases an active lease while keeping the model warm (resident) for prefix-cache reuse.
    pub async fn release_lease(&self, lease_id: Uuid) -> Result<(), GpuError> {
        let mut guard = self.inner.lock().await;
        match &guard.active_lease {
            Some(active) if active.lease_id == lease_id => {
                guard.active_lease = None;
                guard.power_watts = 45.0;
                Ok(())
            }
            _ => Err(GpuError::LeaseNotFound(lease_id)),
        }
    }

    /// Unloads the resident model on idle timeout to reclaim VRAM and save power.
    pub async fn unload_on_idle(&self) {
        let mut guard = self.inner.lock().await;
        if guard.active_lease.is_none() && guard.state == GpuLeaseState::Serving {
            guard.state = GpuLeaseState::Unloading;
            guard.active_model_id = None;
            guard.active_engine = None;
            guard.active_vram_mb = 0;
            guard.active_prefix_key = None;
            guard.state = GpuLeaseState::Idle;
            guard.power_watts = 22.0;
        }
    }

    /// Switches transparently from primary engine (e.g. Basalt/ExLlamaV3) to fallback (`llama.cpp`).
    pub async fn trigger_engine_failover(&self) -> Option<InferenceEngine> {
        let mut guard = self.inner.lock().await;
        let model_id = guard.active_model_id.clone()?;
        let spec = guard.models.get(&model_id)?.clone();
        guard.state = GpuLeaseState::Fallback;
        guard.active_engine = Some(spec.fallback_engine);
        guard.failover_count += 1;
        guard.state = GpuLeaseState::Serving;
        Some(spec.fallback_engine)
    }

    /// Handles an OOM event by flushing KV caches, reclaiming VRAM, and switching to fallback engine.
    pub async fn recover_from_oom(&self) -> Result<GpuTelemetry, GpuError> {
        let mut guard = self.inner.lock().await;
        guard.state = GpuLeaseState::RecoveringOom;
        guard.active_prefix_key = None;
        guard.active_lease = None;
        if let Some(model_id) = guard.active_model_id.clone() {
            if let Some(spec) = guard.models.get(&model_id).cloned() {
                guard.active_engine = Some(spec.fallback_engine);
                // Reclaim ~10% headroom via stricter KV quantization / reduced context window.
                guard.active_vram_mb = (spec.estimated_vram_mb * 9 / 10).min(guard.vram_budget_mb);
                guard.failover_count += 1;
                guard.state = GpuLeaseState::Serving;
            }
        } else {
            guard.active_vram_mb = 0;
            guard.state = GpuLeaseState::Idle;
        }
        Ok(Self::snapshot(&guard))
    }

    /// Returns a list of checkpointed leases that were gracefully preempted.
    pub async fn preempted_checkpoints(&self) -> Vec<Uuid> {
        self.inner.lock().await.preempted_checkpoints.clone()
    }

    /// Returns the number of requests queued while the GPU workstation is offline.
    pub async fn offline_queue_depth(&self) -> usize {
        self.inner.lock().await.offline_queue_depth
    }

    /// Returns current GPU telemetry snapshot.
    pub async fn telemetry(&self) -> GpuTelemetry {
        let guard = self.inner.lock().await;
        Self::snapshot(&guard)
    }

    fn snapshot(s: &InnerState) -> GpuTelemetry {
        GpuTelemetry {
            device_name: s.device_name.clone(),
            total_vram_mb: s.total_vram_mb,
            vram_budget_mb: s.vram_budget_mb,
            vram_used_mb: s.active_vram_mb,
            temperature_c: s.temperature_c,
            power_watts: s.power_watts,
            state: s.state,
            active_model_id: s.active_model_id.clone(),
            active_engine: s.active_engine,
            swap_count: s.swap_count,
            prefix_cache_hits: s.prefix_cache_hits,
            failover_count: s.failover_count,
            wol_requested: s.wol_requested,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nero_contracts::AlignmentVariant;
    use proptest::prelude::*;

    fn qwen4_stq() -> ModelSpec {
        ModelSpec {
            model_id: "qwen4-35b-a3b-uncensored-stq-16gb".to_string(),
            profile: "general".to_string(),
            alignment_variant: AlignmentVariant::Uncensored,
            primary_engine: InferenceEngine::Basalt,
            fallback_engine: InferenceEngine::LlamaCpp,
            quantization: "STQ-Trellis-3.00bpw".to_string(),
            estimated_vram_mb: 13_200,
            context_length: 32_768,
            speculative_mode: Some("dflash".to_string()),
        }
    }

    fn muse_unbound_exl3() -> ModelSpec {
        ModelSpec {
            model_id: "muse-glimmer-1.5-30b-unbound-exl3-3.0bpw".to_string(),
            profile: "coder".to_string(),
            alignment_variant: AlignmentVariant::Unbound,
            primary_engine: InferenceEngine::ExLlamaV3,
            fallback_engine: InferenceEngine::LlamaCpp,
            quantization: "EXL3-3.0bpw-kv-q8".to_string(),
            estimated_vram_mb: 13_800,
            context_length: 32_768,
            speculative_mode: Some("mtp".to_string()),
        }
    }

    #[tokio::test]
    async fn rejects_model_exceeding_16gb_safe_budget() {
        let mgr = GpuResourceManager::for_rtx_5070_ti(true);
        let too_big = ModelSpec {
            model_id: "muse-30b-q4_k_m-oom".to_string(),
            profile: "coder".to_string(),
            alignment_variant: AlignmentVariant::Unbound,
            primary_engine: InferenceEngine::LlamaCpp,
            fallback_engine: InferenceEngine::LlamaCpp,
            quantization: "Q4_K_M".to_string(),
            estimated_vram_mb: 17_800,
            context_length: 32_768,
            speculative_mode: None,
        };
        let err = mgr
            .register_model(too_big)
            .await
            .expect_err("must reject OOM model");
        assert!(matches!(err, GpuError::VramBudgetExceeded { .. }));
    }

    #[tokio::test]
    async fn prefix_affinity_avoids_swap_and_p0_preempts_p3_dreaming() {
        let mgr = GpuResourceManager::for_rtx_5070_ti(false);
        mgr.register_model(qwen4_stq())
            .await
            .expect("register qwen4");
        mgr.register_model(muse_unbound_exl3())
            .await
            .expect("register muse");

        // 1. Nightly Rust mission runs on Muse Glimmer 1.5 Unbound at P3 Dreaming.
        let batch = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-rust-engineer".to_string(),
                model_id: muse_unbound_exl3().model_id,
                priority: GpuPriority::P3Dreaming,
                prefix_key: Some("rust-sys-v1".to_string()),
            })
            .await
            .expect("batch lease");
        assert_eq!(batch.engine, InferenceEngine::ExLlamaV3);

        // 2. Interactive Voice (P0) preempts P3 and swaps cleanly to Qwen4 Uncensored STQ.
        let voice = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-voice".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P0InteractiveVoice,
                prefix_key: Some("core-persona-v3".to_string()),
            })
            .await
            .expect("voice preemption");
        assert_eq!(voice.preempted_lease_id, Some(batch.lease_id));
        assert_eq!(mgr.preempted_checkpoints().await, vec![batch.lease_id]);
        mgr.release_lease(voice.lease_id)
            .await
            .expect("release voice");

        // 3. Follow-up chat hits resident model + prefix cache with zero swap.
        let chat = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-core".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P1InteractiveChat,
                prefix_key: Some("core-persona-v3".to_string()),
            })
            .await
            .expect("chat reuse");
        assert!(chat.prefix_cache_hit);
        let stats = mgr.telemetry().await;
        assert_eq!(stats.swap_count, 1);
        assert_eq!(stats.prefix_cache_hits, 1);
        assert!(stats.vram_used_mb <= stats.vram_budget_mb);
    }

    #[tokio::test]
    async fn failover_oom_recovery_and_offline_wol_work() {
        let mgr = GpuResourceManager::for_rtx_5070_ti(true);
        mgr.register_model(qwen4_stq()).await.expect("register");
        let lease = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-core".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P1InteractiveChat,
                prefix_key: None,
            })
            .await
            .expect("lease");

        let fb = mgr.trigger_engine_failover().await;
        assert_eq!(fb, Some(InferenceEngine::LlamaCpp));

        let recovered = mgr.recover_from_oom().await.expect("oom recovery");
        assert!(recovered.vram_used_mb < 13_200);
        assert_eq!(recovered.failover_count, 2);

        mgr.set_online(false).await;
        let err = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-core".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P2ActiveMission,
                prefix_key: None,
            })
            .await
            .expect_err("offline must queue");
        assert_eq!(
            err,
            GpuError::WorkstationOffline {
                wol_requested: true
            }
        );
        assert!(mgr.release_lease(lease.lease_id).await.is_err());
    }

    proptest! {
        #[test]
        fn vram_never_exceeds_safe_budget_across_random_leases(
            vram_a in 1000u32..14_800u32,
            vram_b in 1000u32..14_800u32,
            ops in prop::collection::vec((0u8..2u8, 0u8..5u8), 1..25),
        ) {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("rt");
            rt.block_on(async {
                let mgr = GpuResourceManager::for_rtx_5070_ti(false);
                let mut m1 = qwen4_stq();
                m1.estimated_vram_mb = vram_a;
                let mut m2 = muse_unbound_exl3();
                m2.estimated_vram_mb = vram_b;
                mgr.register_model(m1.clone()).await.expect("m1");
                mgr.register_model(m2.clone()).await.expect("m2");

                for (which, prio_idx) in ops {
                    let priority = match prio_idx {
                        0 => GpuPriority::P0InteractiveVoice,
                        1 => GpuPriority::P1InteractiveChat,
                        2 => GpuPriority::P2ActiveMission,
                        3 => GpuPriority::P3Dreaming,
                        _ => GpuPriority::P4ArenaBenchmark,
                    };
                    let model_id = if which == 0 { m1.model_id.clone() } else { m2.model_id.clone() };
                    if let Ok(g) = mgr
                        .acquire_lease(LeaseRequest {
                            requester: "prop-agent".to_string(),
                            model_id,
                            priority,
                            prefix_key: Some("k".to_string()),
                        })
                        .await
                    {
                        let tel = mgr.telemetry().await;
                        assert!(tel.vram_used_mb <= tel.vram_budget_mb);
                        let _ = mgr.release_lease(g.lease_id).await;
                    }
                }
            });
        }
    }
}
