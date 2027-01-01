//! High-performance async GPU Resource Manager for a single NVIDIA RTX 5070 Ti (16 GB VRAM).
//!
//! Guarantees:
//! - Hard VRAM ceiling enforcement (`vram_budget_mb`, default 14,800 MiB).
//! - Exclusive large-model residency (never assumes two 30B-class models fit together).
//! - Priority arbitration (`P0 Interactive Voice` -> `P4 Arena Benchmarks`) + waiter queue.
//! - Monotonic Lease TTL + `renew_lease()` heartbeat + automatic expired-lease reaping (zero deadlock on worker crash).
//! - Prefix-cache affinity (avoids unnecessary model swaps when matching model is resident).
//! - Graceful checkpointed preemption, automatic engine failover, OOM recovery, and optional WoL.

use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use jiff::Timestamp;
use nero_contracts::{GpuLeaseState, GpuPriority, GpuTelemetry, InferenceEngine, ModelSpec};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::time::Instant;
use uuid::Uuid;

/// Default GPU lease TTL (seconds) before an unresponsive worker is automatically reaped.
pub const DEFAULT_LEASE_TTL_SECS: u64 = 120;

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
    #[serde(default)]
    pub ttl_secs: Option<u64>,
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
    pub ttl_secs: u64,
    pub granted_at: Timestamp,
}

/// Queued waiter ordered by priority, prefix-cache affinity, and arrival sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaiterEntry {
    pub waiter_id: Uuid,
    pub requester: String,
    pub model_id: String,
    pub priority: GpuPriority,
    pub prefix_key: Option<String>,
    pub enqueued_seq: u64,
}

#[derive(Debug, Clone)]
struct ActiveLease {
    lease_id: Uuid,
    priority: GpuPriority,
    expires_at: Instant,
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
    waiters: Vec<WaiterEntry>,
    next_waiter_seq: u64,
    expired_leases_reaped: u64,
    temperature_c: f32,
    power_watts: f32,
    physical_vram_used_mb: u32,
    utilization_pct: u32,
    last_physical_sample_at: Option<Instant>,
    swap_count: u64,
    prefix_cache_hits: u64,
    failover_count: u64,
    wol_requested: bool,
    preempted_checkpoints: Vec<Uuid>,
    offline_queue_depth: usize,
}

impl InnerState {
    fn reap_expired_lease_if_needed(&mut self) -> Option<Uuid> {
        let expired_id = self
            .active_lease
            .as_ref()
            .filter(|lease| Instant::now() >= lease.expires_at)
            .map(|lease| lease.lease_id);

        if expired_id.is_some() {
            self.active_lease = None;
            self.expired_leases_reaped += 1;
        }
        expired_id
    }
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
                waiters: Vec::new(),
                next_waiter_seq: 0,
                expired_leases_reaped: 0,
                temperature_c: 0.0,
                power_watts: 0.0,
                physical_vram_used_mb: 0,
                utilization_pct: 0,
                last_physical_sample_at: None,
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
        }
    }

    /// Updates thermal and power readings (fed from NVML on real hardware).
    pub async fn update_hardware_sensors(&self, temperature_c: f32, power_watts: f32) {
        let mut guard = self.inner.lock().await;
        guard.temperature_c = temperature_c;
        guard.power_watts = power_watts;
    }

    /// Updates live physical GPU telemetry (`nvidia-smi` / WSL2 `/dev/dxg`) without mutating lease FSM VRAM estimates.
    pub async fn update_physical_sample(&self, sample: &HardwareGpuSample) {
        let mut guard = self.inner.lock().await;
        guard.device_name = sample.gpu_name.clone();
        guard.total_vram_mb = sample.memory_total_mb;
        guard.temperature_c = sample.temperature_c;
        guard.power_watts = sample.power_watts;
        guard.physical_vram_used_mb = sample.memory_used_mb;
        guard.utilization_pct = sample.utilization_pct;
        guard.last_physical_sample_at = Some(Instant::now());
    }

    /// Returns `(sample_age_secs, stale)` where `stale == true` if never sampled or older than 45s.
    pub async fn physical_sensor_freshness(&self) -> (Option<u64>, bool) {
        let guard = self.inner.lock().await;
        match guard.last_physical_sample_at {
            Some(ts) => {
                let age = ts.elapsed().as_secs();
                (Some(age), age > 45)
            }
            None => (None, true),
        }
    }

    /// Acquires a GPU lease with VRAM bounds, automatic expired-lease reaping,
    /// prefix-cache affinity, and priority preemption.
    pub async fn acquire_lease(&self, req: LeaseRequest) -> Result<LeaseGrant, GpuError> {
        let ttl = Duration::from_secs(req.ttl_secs.unwrap_or(DEFAULT_LEASE_TTL_SECS).max(1));
        self.acquire_lease_with_duration(req, ttl).await
    }

    /// Acquires a GPU lease with an explicit monotonic [`Duration`] TTL.
    pub async fn acquire_lease_with_duration(
        &self,
        req: LeaseRequest,
        ttl: Duration,
    ) -> Result<LeaseGrant, GpuError> {
        let mut guard = self.inner.lock().await;
        guard.reap_expired_lease_if_needed();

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
        let ttl_secs = ttl.as_secs().max(1);
        guard.active_prefix_key = req.prefix_key;
        guard.active_lease = Some(ActiveLease {
            lease_id,
            priority: req.priority,
            expires_at: Instant::now() + ttl,
        });
        guard.state = GpuLeaseState::Serving;

        Ok(LeaseGrant {
            lease_id,
            requester: req.requester,
            model_id: spec.model_id,
            engine,
            priority: req.priority,
            prefix_cache_hit,
            preempted_lease_id,
            ttl_secs,
            granted_at: Timestamp::now(),
        })
    }

    /// Renews an active lease heartbeat (synchronized with Temporal `activity.beat()`).
    pub async fn renew_lease(&self, lease_id: Uuid, extend_secs: u64) -> Result<(), GpuError> {
        let mut guard = self.inner.lock().await;
        guard.reap_expired_lease_if_needed();
        match &mut guard.active_lease {
            Some(active) if active.lease_id == lease_id => {
                active.expires_at = Instant::now() + Duration::from_secs(extend_secs.max(1));
                Ok(())
            }
            _ => Err(GpuError::LeaseNotFound(lease_id)),
        }
    }

    /// Enqueues a waiter into the priority + prefix-cache affinity scheduling queue.
    pub async fn enqueue_waiter(&self, req: LeaseRequest) -> WaiterEntry {
        let mut guard = self.inner.lock().await;
        guard.next_waiter_seq += 1;
        let entry = WaiterEntry {
            waiter_id: Uuid::new_v4(),
            requester: req.requester,
            model_id: req.model_id,
            priority: req.priority,
            prefix_key: req.prefix_key,
            enqueued_seq: guard.next_waiter_seq,
        };
        guard.waiters.push(entry.clone());
        entry
    }

    /// Pops the next waiter ordered by (highest priority, resident-model affinity, FIFO seq).
    pub async fn pop_next_waiter(&self) -> Option<WaiterEntry> {
        let mut guard = self.inner.lock().await;
        if guard.waiters.is_empty() {
            return None;
        }
        let resident = guard.active_model_id.clone();
        let best_idx = guard
            .waiters
            .iter()
            .enumerate()
            .min_by_key(|(_, w)| {
                let affinity_rank = u8::from(resident.as_deref() != Some(w.model_id.as_str()));
                (w.priority, affinity_rank, w.enqueued_seq)
            })
            .map(|(idx, _)| idx)?;
        Some(guard.waiters.remove(best_idx))
    }

    /// Returns current priority waiter queue depth.
    pub async fn waiter_queue_len(&self) -> usize {
        self.inner.lock().await.waiters.len()
    }

    /// Returns how many crashed/expired leases have been automatically reaped.
    pub async fn expired_leases_reaped(&self) -> u64 {
        let mut guard = self.inner.lock().await;
        guard.reap_expired_lease_if_needed();
        guard.expired_leases_reaped
    }

    /// Releases an active lease while keeping the model warm (resident) for prefix-cache reuse.
    pub async fn release_lease(&self, lease_id: Uuid) -> Result<(), GpuError> {
        let mut guard = self.inner.lock().await;
        guard.reap_expired_lease_if_needed();
        match &guard.active_lease {
            Some(active) if active.lease_id == lease_id => {
                guard.active_lease = None;
                Ok(())
            }
            _ => Err(GpuError::LeaseNotFound(lease_id)),
        }
    }

    /// Unloads the resident model on idle timeout to reclaim VRAM and save power.
    pub async fn unload_on_idle(&self) {
        let mut guard = self.inner.lock().await;
        guard.reap_expired_lease_if_needed();
        if guard.active_lease.is_none() && guard.state == GpuLeaseState::Serving {
            guard.state = GpuLeaseState::Unloading;
            guard.active_model_id = None;
            guard.active_engine = None;
            guard.active_vram_mb = 0;
            guard.active_prefix_key = None;
            guard.state = GpuLeaseState::Idle;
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

    /// Returns current GPU telemetry snapshot (reaping any expired lease first).
    pub async fn telemetry(&self) -> GpuTelemetry {
        let mut guard = self.inner.lock().await;
        guard.reap_expired_lease_if_needed();
        Self::snapshot(&guard)
    }

    /// Renders Prometheus text exposition metrics (`GET /metrics`).
    pub async fn prometheus_metrics(&self) -> String {
        let mut guard = self.inner.lock().await;
        guard.reap_expired_lease_if_needed();
        let (age_secs, stale) = match guard.last_physical_sample_at {
            Some(ts) => {
                let age = ts.elapsed().as_secs();
                (age as i64, u8::from(age > 45))
            }
            None => (-1i64, 1u8),
        };
        // Without a recent reading there is nothing to report: a gap, not a number.
        let measured = if stale == 1 {
            String::new()
        } else {
            format!(
                "# HELP nero_gpu_physical_vram_used_mb Physical GPU VRAM used measured via nvidia-smi in MiB.\n\
                 # TYPE nero_gpu_physical_vram_used_mb gauge\n\
                 nero_gpu_physical_vram_used_mb {}\n\
                 # HELP nero_gpu_temperature_celsius Physical GPU core temperature in Celsius.\n\
                 # TYPE nero_gpu_temperature_celsius gauge\n\
                 nero_gpu_temperature_celsius {:.1}\n\
                 # HELP nero_gpu_power_watts Physical GPU board power draw in Watts.\n\
                 # TYPE nero_gpu_power_watts gauge\n\
                 nero_gpu_power_watts {:.2}\n\
                 # HELP nero_gpu_utilization_pct Physical GPU compute utilization percent.\n\
                 # TYPE nero_gpu_utilization_pct gauge\n\
                 nero_gpu_utilization_pct {}\n",
                guard.physical_vram_used_mb,
                guard.temperature_c,
                guard.power_watts,
                guard.utilization_pct,
            )
        };
        format!(
            "# HELP nero_gpu_vram_used_mb Active resident VRAM estimate in MiB.\n\
             # TYPE nero_gpu_vram_used_mb gauge\n\
             nero_gpu_vram_used_mb {}\n\
             # HELP nero_gpu_vram_budget_mb Safe usable VRAM ceiling in MiB.\n\
             # TYPE nero_gpu_vram_budget_mb gauge\n\
             nero_gpu_vram_budget_mb {}\n\
             # HELP nero_gpu_swaps_total Total exclusive model swaps executed.\n\
             # TYPE nero_gpu_swaps_total counter\n\
             nero_gpu_swaps_total {}\n\
             # HELP nero_gpu_prefix_cache_hits_total Total resident prefix-cache hits.\n\
             # TYPE nero_gpu_prefix_cache_hits_total counter\n\
             nero_gpu_prefix_cache_hits_total {}\n\
             # HELP nero_gpu_expired_leases_reaped_total Crashed leases reaped by TTL.\n\
             # TYPE nero_gpu_expired_leases_reaped_total counter\n\
             nero_gpu_expired_leases_reaped_total {}\n\
             # HELP nero_gpu_waiter_queue_depth Current priority waiter queue depth.\n\
             # TYPE nero_gpu_waiter_queue_depth gauge\n\
             nero_gpu_waiter_queue_depth {}\n\
             {measured}# HELP nero_gpu_sensor_sample_age_seconds Age in seconds of last live GPU sensor sample (-1 if never sampled).\n\
             # TYPE nero_gpu_sensor_sample_age_seconds gauge\n\
             nero_gpu_sensor_sample_age_seconds {}\n\
             # HELP nero_gpu_sensor_stale 1 if live physical GPU telemetry is missing or older than 45s.\n\
             # TYPE nero_gpu_sensor_stale gauge\n\
             nero_gpu_sensor_stale {}\n",
            guard.active_vram_mb,
            guard.vram_budget_mb,
            guard.swap_count,
            guard.prefix_cache_hits,
            guard.expired_leases_reaped,
            guard.waiters.len(),
            age_secs,
            stale,
        )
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

#[derive(Debug, Deserialize)]
struct RenewPayload {
    lease_id: Uuid,
    extend_secs: u64,
}

#[derive(Debug, Deserialize)]
struct ReleasePayload {
    lease_id: Uuid,
}

#[derive(Debug, Serialize)]
struct ApiError {
    error: String,
}

/// Live hardware telemetry sample read from `nvidia-smi` when available on GPU hosts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareGpuSample {
    pub nvidia_smi_available: bool,
    pub gpu_name: String,
    pub memory_total_mb: u32,
    pub memory_used_mb: u32,
    pub memory_free_mb: u32,
    pub temperature_c: f32,
    pub power_watts: f32,
    pub utilization_pct: u32,
    pub driver_version: String,
    #[serde(default)]
    pub sample_age_secs: Option<u64>,
    #[serde(default)]
    pub stale: bool,
}

/// Parses one line of `nvidia-smi --query-gpu=name,memory.total,memory.used,memory.free,
/// temperature.gpu,power.draw,utilization.gpu,driver_version --format=csv,noheader,nounits`.
#[must_use]
pub fn parse_nvidia_smi_csv(line: &str) -> Option<HardwareGpuSample> {
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() < 8 {
        return None;
    }
    Some(HardwareGpuSample {
        nvidia_smi_available: true,
        gpu_name: parts[0].to_string(),
        memory_total_mb: parts[1].parse::<f64>().ok()? as u32,
        memory_used_mb: parts[2].parse::<f64>().ok()? as u32,
        memory_free_mb: parts[3].parse::<f64>().ok()? as u32,
        temperature_c: parts[4].parse::<f32>().ok()?,
        power_watts: parts[5].parse::<f32>().unwrap_or(0.0),
        utilization_pct: parts[6].parse::<f64>().unwrap_or(0.0) as u32,
        driver_version: parts[7].to_string(),
        sample_age_secs: Some(0),
        stale: false,
    })
}

/// Probes the local host GPU via `nvidia-smi` (or WSL2 `/usr/lib/wsl/lib/nvidia-smi`)
/// with a strict 4-second timeout and `kill_on_drop(true)` so stalled driver calls never hang.
pub async fn probe_nvidia_smi() -> Option<HardwareGpuSample> {
    let args = [
        "--query-gpu=name,memory.total,memory.used,memory.free,temperature.gpu,power.draw,utilization.gpu,driver_version",
        "--format=csv,noheader,nounits",
    ];
    for bin in ["nvidia-smi", "/usr/lib/wsl/lib/nvidia-smi"] {
        let mut cmd = tokio::process::Command::new(bin);
        cmd.args(args).kill_on_drop(true);
        if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(4), cmd.output()).await {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                if let Some(first_line) = stdout.lines().find(|l| !l.trim().is_empty()) {
                    if let Some(sample) = parse_nvidia_smi_csv(first_line) {
                        return Some(sample);
                    }
                }
            }
        }
    }
    None
}

/// Builds the Axum 0.8 HTTP/UDS control router for `nero-gpu-managerd`.
pub fn build_router(manager: Arc<GpuResourceManager>) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/metrics", get(metrics_handler))
        .route("/v1/telemetry", get(telemetry_handler))
        .route("/v1/hardware", get(hardware_handler))
        .route("/v1/models", post(register_model_handler))
        .route("/v1/leases/acquire", post(acquire_lease_handler))
        .route("/v1/leases/renew", post(renew_lease_handler))
        .route("/v1/leases/release", post(release_lease_handler))
        .route("/v1/waiters", post(enqueue_waiter_handler))
        .route("/v1/waiters/pop", post(pop_waiter_handler))
        .with_state(manager)
}

async fn hardware_handler(State(mgr): State<Arc<GpuResourceManager>>) -> Json<HardwareGpuSample> {
    if let Some(sample) = probe_nvidia_smi().await {
        mgr.update_physical_sample(&sample).await;
        return Json(sample);
    }
    let tel = mgr.telemetry().await;
    let (sample_age_secs, stale) = mgr.physical_sensor_freshness().await;
    Json(HardwareGpuSample {
        nvidia_smi_available: false,
        gpu_name: tel.device_name,
        memory_total_mb: tel.total_vram_mb,
        memory_used_mb: tel.vram_used_mb,
        memory_free_mb: tel.total_vram_mb.saturating_sub(tel.vram_used_mb),
        temperature_c: tel.temperature_c,
        power_watts: tel.power_watts,
        utilization_pct: 0,
        driver_version: "container-virtual".to_string(),
        sample_age_secs,
        stale,
    })
}

async fn health_handler(State(mgr): State<Arc<GpuResourceManager>>) -> Json<GpuTelemetry> {
    Json(mgr.telemetry().await)
}

async fn metrics_handler(State(mgr): State<Arc<GpuResourceManager>>) -> String {
    mgr.prometheus_metrics().await
}

async fn enqueue_waiter_handler(
    State(mgr): State<Arc<GpuResourceManager>>,
    Json(req): Json<LeaseRequest>,
) -> Json<WaiterEntry> {
    Json(mgr.enqueue_waiter(req).await)
}

async fn pop_waiter_handler(
    State(mgr): State<Arc<GpuResourceManager>>,
) -> Json<Option<WaiterEntry>> {
    Json(mgr.pop_next_waiter().await)
}

async fn telemetry_handler(State(mgr): State<Arc<GpuResourceManager>>) -> Json<GpuTelemetry> {
    Json(mgr.telemetry().await)
}

async fn register_model_handler(
    State(mgr): State<Arc<GpuResourceManager>>,
    Json(spec): Json<ModelSpec>,
) -> Result<Json<ModelSpec>, (StatusCode, Json<ApiError>)> {
    mgr.register_model(spec.clone()).await.map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
    })?;
    Ok(Json(spec))
}

async fn acquire_lease_handler(
    State(mgr): State<Arc<GpuResourceManager>>,
    Json(req): Json<LeaseRequest>,
) -> Result<Json<LeaseGrant>, (StatusCode, Json<ApiError>)> {
    mgr.acquire_lease(req).await.map(Json).map_err(|e| {
        let code = match e {
            GpuError::PreemptionDenied { .. } | GpuError::WorkstationOffline { .. } => {
                StatusCode::CONFLICT
            }
            _ => StatusCode::BAD_REQUEST,
        };
        (
            code,
            Json(ApiError {
                error: e.to_string(),
            }),
        )
    })
}

async fn renew_lease_handler(
    State(mgr): State<Arc<GpuResourceManager>>,
    Json(payload): Json<RenewPayload>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    mgr.renew_lease(payload.lease_id, payload.extend_secs)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|e| {
            (
                StatusCode::NOT_FOUND,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })
}

async fn release_lease_handler(
    State(mgr): State<Arc<GpuResourceManager>>,
    Json(payload): Json<ReleasePayload>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    mgr.release_lease(payload.lease_id)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|e| {
            (
                StatusCode::NOT_FOUND,
                Json(ApiError {
                    error: e.to_string(),
                }),
            )
        })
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
            speculative_mode: Some("dflash2".to_string()),
        }
    }

    fn muse_unbound_exl3() -> ModelSpec {
        ModelSpec {
            model_id: "muse-glimmer-1.5-30b-unbound-exl3-3.0bpw".to_string(),
            profile: "coder".to_string(),
            alignment_variant: AlignmentVariant::Unbound,
            primary_engine: InferenceEngine::ExLlamaV3,
            fallback_engine: InferenceEngine::LlamaCpp,
            quantization: "EXL3-3.0bpw-kv-fp8".to_string(),
            estimated_vram_mb: 13_800,
            context_length: 32_768,
            speculative_mode: Some("mtp".to_string()),
        }
    }

    #[tokio::test]
    async fn a_gpu_that_was_never_read_reports_no_temperature() {
        let mgr = GpuResourceManager::for_rtx_5070_ti(true);
        let metrics = mgr.prometheus_metrics().await;
        assert!(metrics.contains("nero_gpu_sensor_stale 1"));
        assert!(!metrics.contains("nero_gpu_temperature_celsius"));
        mgr.update_physical_sample(&HardwareGpuSample {
            nvidia_smi_available: true,
            gpu_name: "GPU".to_string(),
            memory_total_mb: 16_000,
            memory_used_mb: 4_000,
            memory_free_mb: 12_000,
            temperature_c: 51.0,
            power_watts: 80.0,
            utilization_pct: 30,
            driver_version: "1".to_string(),
            sample_age_secs: None,
            stale: false,
        })
        .await;
        let metrics = mgr.prometheus_metrics().await;
        assert!(metrics.contains("nero_gpu_temperature_celsius 51.0"));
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

        let batch = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-rust-engineer".to_string(),
                model_id: muse_unbound_exl3().model_id,
                priority: GpuPriority::P3Dreaming,
                prefix_key: Some("rust-workspace".to_string()),
                ttl_secs: Some(60),
            })
            .await
            .expect("batch lease");
        assert_eq!(batch.engine, InferenceEngine::ExLlamaV3);

        let voice = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-voice".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P0InteractiveVoice,
                prefix_key: Some("core-persona-v3".to_string()),
                ttl_secs: Some(60),
            })
            .await
            .expect("voice preemption");
        assert_eq!(voice.preempted_lease_id, Some(batch.lease_id));
        assert_eq!(mgr.preempted_checkpoints().await, vec![batch.lease_id]);
        mgr.release_lease(voice.lease_id)
            .await
            .expect("release voice");

        let chat = mgr
            .acquire_lease(LeaseRequest {
                requester: "nero-core".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P1InteractiveChat,
                prefix_key: Some("core-persona-v3".to_string()),
                ttl_secs: Some(60),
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
    async fn expired_lease_reaps_automatically_preventing_gpu_deadlock() {
        let mgr = GpuResourceManager::for_rtx_5070_ti(false);
        mgr.register_model(qwen4_stq()).await.expect("register");

        let crashed = mgr
            .acquire_lease_with_duration(
                LeaseRequest {
                    requester: "crashed-worker".to_string(),
                    model_id: qwen4_stq().model_id,
                    priority: GpuPriority::P1InteractiveChat,
                    prefix_key: None,
                    ttl_secs: Some(1),
                },
                Duration::from_millis(25),
            )
            .await
            .expect("initial lease");

        // Renewing before expiry succeeds; waiting past TTL reaps the crashed holder cleanly.
        mgr.renew_lease(crashed.lease_id, 1).await.expect("renew");
        let short = mgr
            .acquire_lease_with_duration(
                LeaseRequest {
                    requester: "p0-burst".to_string(),
                    model_id: qwen4_stq().model_id,
                    priority: GpuPriority::P0InteractiveVoice,
                    prefix_key: None,
                    ttl_secs: Some(1),
                },
                Duration::from_millis(25),
            )
            .await
            .expect("p0 preempt");
        assert_eq!(short.preempted_lease_id, Some(crashed.lease_id));

        tokio::time::sleep(Duration::from_millis(45)).await;

        let next = mgr
            .acquire_lease(LeaseRequest {
                requester: "healthy-worker".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P2ActiveMission,
                prefix_key: None,
                ttl_secs: Some(30),
            })
            .await
            .expect("must acquire after expired lease reaped");
        assert_eq!(next.preempted_lease_id, None);
        assert_eq!(mgr.expired_leases_reaped().await, 1);
    }

    #[tokio::test]
    async fn waiter_queue_orders_by_priority_then_resident_model_affinity() {
        let mgr = GpuResourceManager::for_rtx_5070_ti(false);
        mgr.register_model(qwen4_stq()).await.expect("qwen4");
        mgr.register_model(muse_unbound_exl3()).await.expect("muse");

        // Load qwen4 as active resident model
        let g = mgr
            .acquire_lease(LeaseRequest {
                requester: "holder".to_string(),
                model_id: qwen4_stq().model_id,
                priority: GpuPriority::P1InteractiveChat,
                prefix_key: None,
                ttl_secs: Some(60),
            })
            .await
            .expect("holder");

        mgr.enqueue_waiter(LeaseRequest {
            requester: "p2-muse-swap".to_string(),
            model_id: muse_unbound_exl3().model_id,
            priority: GpuPriority::P2ActiveMission,
            prefix_key: None,
            ttl_secs: Some(60),
        })
        .await;
        mgr.enqueue_waiter(LeaseRequest {
            requester: "p2-qwen-affinity".to_string(),
            model_id: qwen4_stq().model_id,
            priority: GpuPriority::P2ActiveMission,
            prefix_key: None,
            ttl_secs: Some(60),
        })
        .await;
        mgr.enqueue_waiter(LeaseRequest {
            requester: "p0-voice".to_string(),
            model_id: muse_unbound_exl3().model_id,
            priority: GpuPriority::P0InteractiveVoice,
            prefix_key: None,
            ttl_secs: Some(60),
        })
        .await;
        assert_eq!(mgr.waiter_queue_len().await, 3);

        // P0 wins first, then P2 with resident-model affinity beats P2 requiring a swap!
        let first = mgr.pop_next_waiter().await.expect("first");
        let second = mgr.pop_next_waiter().await.expect("second");
        let third = mgr.pop_next_waiter().await.expect("third");
        assert_eq!(first.requester, "p0-voice");
        assert_eq!(second.requester, "p2-qwen-affinity");
        assert_eq!(third.requester, "p2-muse-swap");
        mgr.release_lease(g.lease_id).await.expect("release");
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
                ttl_secs: Some(60),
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
                ttl_secs: Some(60),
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
                    let model_id = if which == 0 {
                        m1.model_id.clone()
                    } else {
                        m2.model_id.clone()
                    };
                    if let Ok(g) = mgr
                        .acquire_lease(LeaseRequest {
                            requester: "prop-agent".to_string(),
                            model_id,
                            priority,
                            prefix_key: Some("k".to_string()),
                            ttl_secs: Some(60),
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

    #[test]
    fn parses_real_rtx_5070_ti_nvidia_smi_csv() {
        let csv = "NVIDIA GeForce RTX 5070 Ti, 16303, 3033, 13270, 36, 48.00, 4, 610.88";
        let sample = parse_nvidia_smi_csv(csv).expect("valid nvidia-smi row");
        assert!(sample.nvidia_smi_available);
        assert_eq!(sample.gpu_name, "NVIDIA GeForce RTX 5070 Ti");
        assert_eq!(sample.memory_total_mb, 16_303);
        assert_eq!(sample.memory_used_mb, 3_033);
        assert_eq!(sample.memory_free_mb, 13_270);
        assert_eq!(sample.driver_version, "610.88");
    }
}
