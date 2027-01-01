//! Rust OpenAI-Compatible Model Router with Per-Backend Circuit Breakers,
//! Automatic Failover (Basalt / ExLlamaV3 -> ik_llama.cpp / llama.cpp),
//! Deterministic Cache, and Prometheus Telemetry (ADR-0024).

use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use dashmap::DashMap;
use nero_contracts::{AlignmentVariant, InferenceEngine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::time::Instant;

/// Circuit breaker states per inference backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

/// Configured upstream inference backend endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendTarget {
    pub backend_id: String,
    pub model_id: String,
    pub engine: InferenceEngine,
    pub alignment_variant: AlignmentVariant,
    pub base_url: String,
    pub requires_gpu: bool,
}

/// Profile route pairing a primary inference backend with an ordered fallback backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRoute {
    pub profile: String,
    pub primary: BackendTarget,
    pub fallback: Option<BackendTarget>,
}

/// Public circuit status snapshot for Mission Control & `/v1/circuits`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CircuitSnapshot {
    pub backend_id: String,
    pub state: CircuitState,
    pub consecutive_failures: u32,
}

#[derive(Debug, Clone)]
struct CircuitEntry {
    state: CircuitState,
    consecutive_failures: u32,
    opened_at: Option<Instant>,
}

impl Default for CircuitEntry {
    fn default() -> Self {
        Self {
            state: CircuitState::Closed,
            consecutive_failures: 0,
            opened_at: None,
        }
    }
}

/// OpenAI-compatible chat completions request subset (with native function/tool calling).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatCompletionRequest {
    pub model: String,
    pub messages: Vec<serde_json::Value>,
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<serde_json::Value>,
    /// DeepSeek / Hermes reasoning depth control (`"none"`, `"low"`, `"medium"`, `"high"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    /// When `true` (used by `SecretReadOnly` / `Detached` sessions), bypasses router cache completely.
    #[serde(default, skip_serializing)]
    pub no_cache: bool,
}

/// OpenAI-compatible embeddings request subset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingsRequest {
    pub model: String,
    pub input: serde_json::Value,
}

/// High-throughput OpenAI-compatible Rust LLM Router with circuit breakers and exact caching.
#[derive(Debug)]
pub struct ModelRouter {
    failure_threshold: u32,
    cooldown: Duration,
    routes: DashMap<String, ProfileRoute>,
    circuits: DashMap<String, CircuitEntry>,
    cache: DashMap<String, serde_json::Value>,
    embed_backend: DashMap<String, BackendTarget>,
    http: reqwest::Client,
    requests_total: AtomicU64,
    cache_hits_total: AtomicU64,
    failovers_total: AtomicU64,
}

impl ModelRouter {
    /// Builds a router from environment variables:
    /// - `NERO_BASALT_BASE_URL`: Primary Blackwell `sm_120` Basalt v0.12.0 multi-model server
    ///   (`coder` = Muse Glimmer 1.5 30B Unbound STQ, `general` = Qwen4 35B-A3B Uncensored STQ)
    /// - `NERO_LLM_BASE_URL`: Ollama / llama.cpp OpenAI endpoint (automatic Circuit-Breaker
    ///   failover when Basalt is configured, or primary when Basalt is unset; also serves
    ///   `reflex` and `bge-m3` embeddings)
    #[must_use]
    pub fn from_env() -> Self {
        let timeout_secs = std::env::var("NERO_LLM_TIMEOUT_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(180)
            .clamp(5, 600);

        let basalt_url = std::env::var("NERO_BASALT_BASE_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let ollama_url = std::env::var("NERO_LLM_BASE_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if basalt_url.is_none() && ollama_url.is_none() {
            return Self::with_default_nero_profiles();
        }

        let general_model = std::env::var("NERO_LLM_GENERAL_MODEL")
            .unwrap_or_else(|_| "huihui_ai/qwen3-abliterated:14b".to_string());
        let coder_model = std::env::var("NERO_LLM_CODER_MODEL")
            .unwrap_or_else(|_| "qwen2.5-coder:14b".to_string());
        let reflex_model =
            std::env::var("NERO_LLM_REFLEX_MODEL").unwrap_or_else(|_| "qwen3:4b".to_string());
        let embed_model =
            std::env::var("NERO_LLM_EMBED_MODEL").unwrap_or_else(|_| "bge-m3".to_string());
        let basalt_general_alias =
            std::env::var("NERO_BASALT_GENERAL_ALIAS").unwrap_or_else(|_| "general".to_string());
        let basalt_coder_alias =
            std::env::var("NERO_BASALT_CODER_ALIAS").unwrap_or_else(|_| "coder".to_string());

        let router = Self::new_with_timeout(
            3,
            Duration::from_secs(30),
            Duration::from_secs(timeout_secs),
        );

        // 1. General (NERO Core): Basalt Qwen4 35B-A3B Uncensored STQ -> Ollama failover
        match (&basalt_url, &ollama_url) {
            (Some(b_url), Some(o_url)) => {
                router.register_route(ProfileRoute {
                    profile: "general".to_string(),
                    primary: BackendTarget {
                        backend_id: "basalt-qwen4-stq".to_string(),
                        model_id: basalt_general_alias,
                        engine: InferenceEngine::Basalt,
                        alignment_variant: AlignmentVariant::Uncensored,
                        base_url: b_url.clone(),
                        requires_gpu: true,
                    },
                    fallback: Some(BackendTarget {
                        backend_id: "ollama-general-fallback".to_string(),
                        model_id: general_model.clone(),
                        engine: InferenceEngine::LlamaCpp,
                        alignment_variant: AlignmentVariant::Abliterated,
                        base_url: o_url.clone(),
                        requires_gpu: true,
                    }),
                });
                router.register_route(ProfileRoute {
                    profile: "coder".to_string(),
                    primary: BackendTarget {
                        backend_id: "basalt-muse-unbound".to_string(),
                        model_id: basalt_coder_alias,
                        engine: InferenceEngine::Basalt,
                        alignment_variant: AlignmentVariant::Unbound,
                        base_url: b_url.clone(),
                        requires_gpu: true,
                    },
                    fallback: Some(BackendTarget {
                        backend_id: "ollama-coder-fallback".to_string(),
                        model_id: coder_model.clone(),
                        engine: InferenceEngine::LlamaCpp,
                        alignment_variant: AlignmentVariant::Stock,
                        base_url: o_url.clone(),
                        requires_gpu: true,
                    }),
                });
            }
            (Some(b_url), None) => {
                router.register_route(ProfileRoute {
                    profile: "general".to_string(),
                    primary: BackendTarget {
                        backend_id: "basalt-qwen4-stq".to_string(),
                        model_id: basalt_general_alias,
                        engine: InferenceEngine::Basalt,
                        alignment_variant: AlignmentVariant::Uncensored,
                        base_url: b_url.clone(),
                        requires_gpu: true,
                    },
                    fallback: None,
                });
                router.register_route(ProfileRoute {
                    profile: "coder".to_string(),
                    primary: BackendTarget {
                        backend_id: "basalt-muse-unbound".to_string(),
                        model_id: basalt_coder_alias,
                        engine: InferenceEngine::Basalt,
                        alignment_variant: AlignmentVariant::Unbound,
                        base_url: b_url.clone(),
                        requires_gpu: true,
                    },
                    fallback: None,
                });
            }
            (None, Some(o_url)) => {
                router.register_route(ProfileRoute {
                    profile: "general".to_string(),
                    primary: BackendTarget {
                        backend_id: "rtx5070ti-general".to_string(),
                        model_id: general_model.clone(),
                        engine: InferenceEngine::LlamaCpp,
                        alignment_variant: AlignmentVariant::Abliterated,
                        base_url: o_url.clone(),
                        requires_gpu: true,
                    },
                    fallback: Some(BackendTarget {
                        backend_id: "rtx5070ti-reflex-fallback".to_string(),
                        model_id: reflex_model.clone(),
                        engine: InferenceEngine::LlamaCpp,
                        alignment_variant: AlignmentVariant::Stock,
                        base_url: o_url.clone(),
                        requires_gpu: true,
                    }),
                });
                router.register_route(ProfileRoute {
                    profile: "coder".to_string(),
                    primary: BackendTarget {
                        backend_id: "rtx5070ti-coder".to_string(),
                        model_id: coder_model.clone(),
                        engine: InferenceEngine::LlamaCpp,
                        alignment_variant: AlignmentVariant::Stock,
                        base_url: o_url.clone(),
                        requires_gpu: true,
                    },
                    fallback: Some(BackendTarget {
                        backend_id: "rtx5070ti-general-fallback".to_string(),
                        model_id: general_model,
                        engine: InferenceEngine::LlamaCpp,
                        alignment_variant: AlignmentVariant::Abliterated,
                        base_url: o_url.clone(),
                        requires_gpu: true,
                    }),
                });
            }
            (None, None) => unreachable!(),
        }

        if let Some(o_url) = ollama_url {
            router.register_route(ProfileRoute {
                profile: "reflex".to_string(),
                primary: BackendTarget {
                    backend_id: "rtx5070ti-reflex".to_string(),
                    model_id: reflex_model,
                    engine: InferenceEngine::LlamaCpp,
                    alignment_variant: AlignmentVariant::Stock,
                    base_url: o_url.clone(),
                    requires_gpu: false,
                },
                fallback: None,
            });
            router.register_embedding_backend(BackendTarget {
                backend_id: "rtx5070ti-embed".to_string(),
                model_id: embed_model,
                engine: InferenceEngine::LlamaCpp,
                alignment_variant: AlignmentVariant::Stock,
                base_url: o_url,
                requires_gpu: false,
            });
        }

        router
    }
    /// Creates a router pre-configured with NERO AI v4 default profiles (uncensored/unbound ready).
    #[must_use]
    pub fn with_default_nero_profiles() -> Self {
        let router = Self::new(3, Duration::from_secs(30));

        router.register_route(ProfileRoute {
            profile: "general".to_string(),
            primary: BackendTarget {
                backend_id: "basalt-qwen4".to_string(),
                model_id: "qwen4-35b-a3b-uncensored-stq-16gb".to_string(),
                engine: InferenceEngine::Basalt,
                alignment_variant: AlignmentVariant::Uncensored,
                base_url: "http://127.0.0.1:8080/v1".to_string(),
                requires_gpu: true,
            },
            fallback: Some(BackendTarget {
                backend_id: "llamacpp-qwen4".to_string(),
                model_id: "qwen4-35b-a3b-uncensored-q3_k_xl".to_string(),
                engine: InferenceEngine::LlamaCpp,
                alignment_variant: AlignmentVariant::Uncensored,
                base_url: "http://127.0.0.1:8081/v1".to_string(),
                requires_gpu: true,
            }),
        });

        router.register_route(ProfileRoute {
            profile: "coder".to_string(),
            primary: BackendTarget {
                backend_id: "exl3-muse-unbound".to_string(),
                model_id: "muse-glimmer-1.5-30b-unbound-exl3-3.0bpw".to_string(),
                engine: InferenceEngine::ExLlamaV3,
                alignment_variant: AlignmentVariant::Unbound,
                base_url: "http://127.0.0.1:8082/v1".to_string(),
                requires_gpu: true,
            },
            fallback: Some(BackendTarget {
                backend_id: "basalt-qwen4".to_string(),
                model_id: "qwen4-35b-a3b-uncensored-stq-16gb".to_string(),
                engine: InferenceEngine::Basalt,
                alignment_variant: AlignmentVariant::Uncensored,
                base_url: "http://127.0.0.1:8080/v1".to_string(),
                requires_gpu: true,
            }),
        });

        router.register_route(ProfileRoute {
            profile: "reflex".to_string(),
            primary: BackendTarget {
                backend_id: "cpu-qwen35-4b".to_string(),
                model_id: "qwen3.5-4b-q4_k_m".to_string(),
                engine: InferenceEngine::LlamaCpp,
                alignment_variant: AlignmentVariant::Stock,
                base_url: "http://127.0.0.1:8083/v1".to_string(),
                requires_gpu: false,
            },
            fallback: None,
        });

        router
    }

    /// Creates a custom model router with explicit circuit-breaker threshold and cooldown.
    #[must_use]
    pub fn new(failure_threshold: u32, cooldown: Duration) -> Self {
        Self::new_with_timeout(failure_threshold, cooldown, Duration::from_secs(180))
    }

    /// Creates a custom model router with explicit upstream HTTP timeout.
    #[must_use]
    pub fn new_with_timeout(failure_threshold: u32, cooldown: Duration, timeout: Duration) -> Self {
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            failure_threshold: failure_threshold.max(1),
            cooldown,
            routes: DashMap::new(),
            circuits: DashMap::new(),
            cache: DashMap::new(),
            embed_backend: DashMap::new(),
            http,
            requests_total: AtomicU64::new(0),
            cache_hits_total: AtomicU64::new(0),
            failovers_total: AtomicU64::new(0),
        }
    }

    /// Registers an OpenAI-compatible embeddings backend (e.g. `bge-m3`).
    pub fn register_embedding_backend(&self, target: BackendTarget) {
        self.embed_backend.insert("default".to_string(), target);
    }

    /// Model behind the embeddings backend, if there is one.
    #[must_use]
    pub fn embedding_model(&self) -> Option<String> {
        self.embed_backend
            .get("default")
            .map(|target| target.model_id.clone())
    }

    /// Registers or updates a routing profile.
    pub fn register_route(&self, route: ProfileRoute) {
        self.circuits
            .entry(route.primary.backend_id.clone())
            .or_default();
        if let Some(ref fb) = route.fallback {
            self.circuits.entry(fb.backend_id.clone()).or_default();
        }
        self.routes.insert(route.profile.clone(), route);
    }

    /// Resolves the best healthy backend for a requested profile or model ID,
    /// returning `(target, used_fallback)`.
    #[must_use]
    pub fn select_backend(&self, profile_or_model: &str) -> Option<(BackendTarget, bool)> {
        let route = self
            .routes
            .get(profile_or_model)
            .map(|r| r.value().clone())
            .or_else(|| {
                self.routes
                    .iter()
                    .find(|e| e.value().primary.model_id == profile_or_model)
                    .map(|e| e.value().clone())
            })?;

        if self.is_backend_callable(&route.primary.backend_id) {
            return Some((route.primary, false));
        }

        if let Some(fb) = route.fallback {
            if self.is_backend_callable(&fb.backend_id) {
                self.failovers_total.fetch_add(1, Ordering::Relaxed);
                return Some((fb, true));
            }
        }
        None
    }

    /// Evaluates whether a backend circuit allows traffic (transitions `Open` -> `HalfOpen` on cooldown).
    #[must_use]
    pub fn is_backend_callable(&self, backend_id: &str) -> bool {
        let mut entry = self.circuits.entry(backend_id.to_string()).or_default();
        match entry.state {
            CircuitState::Closed | CircuitState::HalfOpen => true,
            CircuitState::Open => {
                if let Some(opened) = entry.opened_at {
                    if opened.elapsed() >= self.cooldown {
                        entry.state = CircuitState::HalfOpen;
                        return true;
                    }
                }
                false
            }
        }
    }

    /// Records a successful upstream call, closing the circuit cleanly.
    pub fn record_success(&self, backend_id: &str) {
        let mut entry = self.circuits.entry(backend_id.to_string()).or_default();
        entry.state = CircuitState::Closed;
        entry.consecutive_failures = 0;
        entry.opened_at = None;
    }

    /// Records a failed upstream call, tripping the circuit to `Open` when threshold is reached.
    pub fn record_failure(&self, backend_id: &str) -> CircuitState {
        let mut entry = self.circuits.entry(backend_id.to_string()).or_default();
        entry.consecutive_failures += 1;
        if entry.consecutive_failures >= self.failure_threshold {
            entry.state = CircuitState::Open;
            entry.opened_at = Some(Instant::now());
        }
        entry.state
    }

    /// Lists all configured OpenAI-compatible model entries.
    #[must_use]
    pub fn list_models(&self) -> Vec<serde_json::Value> {
        self.routes
            .iter()
            .map(|r| {
                let route = r.value();
                serde_json::json!({
                    "id": route.profile,
                    "object": "model",
                    "owned_by": "nero-ai-v4",
                    "primary_model_id": route.primary.model_id,
                    "engine": route.primary.engine,
                    "alignment_variant": route.primary.alignment_variant,
                    "requires_gpu": route.primary.requires_gpu,
                })
            })
            .collect()
    }

    /// Returns all circuit breaker snapshots.
    #[must_use]
    pub fn circuit_snapshots(&self) -> Vec<CircuitSnapshot> {
        self.circuits
            .iter()
            .map(|e| CircuitSnapshot {
                backend_id: e.key().clone(),
                state: e.value().state,
                consecutive_failures: e.value().consecutive_failures,
            })
            .collect()
    }

    /// Computes exact cache key for deterministic (`temperature == 0.0`) requests.
    /// Always returns `None` when `req.no_cache` is set (e.g. Ghost / Blackbox private sessions).
    #[must_use]
    pub fn cache_key(req: &ChatCompletionRequest) -> Option<String> {
        if req.no_cache || req.temperature != Some(0.0) {
            return None;
        }
        let serialized = serde_json::to_string(req).ok()?;
        let mut hasher = Sha256::new();
        hasher.update(serialized.as_bytes());
        Some(hex::encode(hasher.finalize()))
    }

    /// Inserts a deterministic response into the exact cache.
    pub fn put_cache(&self, key: String, response: serde_json::Value) {
        self.cache.insert(key, response);
    }

    /// Looks up a deterministic cached completion.
    #[must_use]
    pub fn get_cache(&self, key: &str) -> Option<serde_json::Value> {
        let hit = self.cache.get(key).map(|v| v.value().clone());
        if hit.is_some() {
            self.cache_hits_total.fetch_add(1, Ordering::Relaxed);
        }
        hit
    }

    /// Forwards an OpenAI chat completion request with circuit-breaking & same-request failover.
    pub async fn route_chat_completion(
        &self,
        req: &ChatCompletionRequest,
    ) -> Result<serde_json::Value, (StatusCode, String)> {
        self.requests_total.fetch_add(1, Ordering::Relaxed);

        if let Some(ref key) = Self::cache_key(req) {
            if let Some(cached) = self.get_cache(key) {
                return Ok(cached);
            }
        }

        let Some((target, used_fb)) = self.select_backend(&req.model) else {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                format!("no healthy backend available for profile '{}'", req.model),
            ));
        };

        match self.dispatch_chat(&target, req).await {
            Ok(body) => {
                if let Some(key) = Self::cache_key(req) {
                    self.put_cache(key, body.clone());
                }
                Ok(body)
            }
            Err(primary_err) => {
                if !used_fb {
                    if let Some(fb) = self.resolve_fallback(&req.model) {
                        if self.is_backend_callable(&fb.backend_id) {
                            self.failovers_total.fetch_add(1, Ordering::Relaxed);
                            if let Ok(body) = self.dispatch_chat(&fb, req).await {
                                if let Some(key) = Self::cache_key(req) {
                                    self.put_cache(key, body.clone());
                                }
                                return Ok(body);
                            }
                        }
                    }
                }
                Err(primary_err)
            }
        }
    }

    fn resolve_fallback(&self, profile_or_model: &str) -> Option<BackendTarget> {
        self.routes
            .get(profile_or_model)
            .and_then(|r| r.value().fallback.clone())
            .or_else(|| {
                self.routes
                    .iter()
                    .find(|e| e.value().primary.model_id == profile_or_model)
                    .and_then(|e| e.value().fallback.clone())
            })
    }

    async fn dispatch_chat(
        &self,
        target: &BackendTarget,
        req: &ChatCompletionRequest,
    ) -> Result<serde_json::Value, (StatusCode, String)> {
        let url = format!("{}/chat/completions", target.base_url.trim_end_matches('/'));
        let mut forwarded = req.clone();
        forwarded.model = target.model_id.clone();

        match self.http.post(&url).json(&forwarded).send().await {
            Ok(resp) if resp.status().is_success() => {
                let body: serde_json::Value = resp.json().await.map_err(|e| {
                    self.record_failure(&target.backend_id);
                    (
                        StatusCode::BAD_GATEWAY,
                        format!("invalid upstream json: {e}"),
                    )
                })?;
                self.record_success(&target.backend_id);
                Ok(body)
            }
            Ok(resp) => {
                let status = resp.status();
                self.record_failure(&target.backend_id);
                Err((
                    StatusCode::BAD_GATEWAY,
                    format!("upstream '{}' returned HTTP {status}", target.backend_id),
                ))
            }
            Err(err) => {
                self.record_failure(&target.backend_id);
                Err((
                    StatusCode::BAD_GATEWAY,
                    format!("upstream '{}' unreachable: {err}", target.backend_id),
                ))
            }
        }
    }

    /// Forwards an OpenAI-compatible embeddings request (e.g. `bge-m3`).
    pub async fn route_embeddings(
        &self,
        req: &EmbeddingsRequest,
    ) -> Result<serde_json::Value, (StatusCode, String)> {
        let Some(target) = self.embed_backend.get("default").map(|v| v.value().clone()) else {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "no embedding backend configured (set NERO_LLM_BASE_URL)".to_string(),
            ));
        };
        let url = format!("{}/embeddings", target.base_url.trim_end_matches('/'));
        let payload = serde_json::json!({
            "model": if req.model.is_empty() || req.model == "default" {
                target.model_id.as_str()
            } else {
                req.model.as_str()
            },
            "input": req.input,
        });
        match self.http.post(&url).json(&payload).send().await {
            Ok(resp) if resp.status().is_success() => resp.json().await.map_err(|e| {
                (
                    StatusCode::BAD_GATEWAY,
                    format!("invalid embedding json: {e}"),
                )
            }),
            Ok(resp) => Err((
                StatusCode::BAD_GATEWAY,
                format!("embedding upstream returned HTTP {}", resp.status()),
            )),
            Err(err) => Err((
                StatusCode::BAD_GATEWAY,
                format!("embedding upstream unreachable: {err}"),
            )),
        }
    }

    /// Renders Prometheus text exposition metrics (`GET /metrics`).
    #[must_use]
    pub fn prometheus_metrics(&self) -> String {
        let open_circuits = self
            .circuits
            .iter()
            .filter(|e| e.value().state == CircuitState::Open)
            .count();
        format!(
            "# HELP nero_router_requests_total Total chat completion requests routed.\n\
             # TYPE nero_router_requests_total counter\n\
             nero_router_requests_total {}\n\
             # HELP nero_router_cache_hits_total Deterministic prompt cache hits.\n\
             # TYPE nero_router_cache_hits_total counter\n\
             nero_router_cache_hits_total {}\n\
             # HELP nero_router_failovers_total Circuit-breaker failovers triggered.\n\
             # TYPE nero_router_failovers_total counter\n\
             nero_router_failovers_total {}\n\
             # HELP nero_router_open_circuits Number of currently open backend circuits.\n\
             # TYPE nero_router_open_circuits gauge\n\
             nero_router_open_circuits {}\n",
            self.requests_total.load(Ordering::Relaxed),
            self.cache_hits_total.load(Ordering::Relaxed),
            self.failovers_total.load(Ordering::Relaxed),
            open_circuits,
        )
    }
}

/// Builds the Axum 0.8 OpenAI-compatible router for `nero-model-routerd`.
pub fn build_router(router: Arc<ModelRouter>) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/metrics", get(metrics_handler))
        .route("/v1/models", get(models_handler))
        .route("/v1/routes", post(register_route_handler))
        .route("/v1/circuits", get(circuits_handler))
        .route("/v1/chat/completions", post(chat_completions_handler))
        .route("/v1/embeddings", post(embeddings_handler))
        .with_state(router)
}

async fn health_handler(State(r): State<Arc<ModelRouter>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "version": "0.5.1",
        "profiles": r.routes.len(),
        "embeddings_configured": !r.embed_backend.is_empty(),
        "circuits": r.circuit_snapshots(),
    }))
}

async fn metrics_handler(State(r): State<Arc<ModelRouter>>) -> String {
    r.prometheus_metrics()
}

async fn models_handler(State(r): State<Arc<ModelRouter>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "object": "list",
        "data": r.list_models(),
    }))
}

async fn register_route_handler(
    State(r): State<Arc<ModelRouter>>,
    Json(route): Json<ProfileRoute>,
) -> (StatusCode, Json<ProfileRoute>) {
    r.register_route(route.clone());
    (StatusCode::CREATED, Json(route))
}

async fn circuits_handler(State(r): State<Arc<ModelRouter>>) -> Json<Vec<CircuitSnapshot>> {
    Json(r.circuit_snapshots())
}

async fn chat_completions_handler(
    State(r): State<Arc<ModelRouter>>,
    Json(req): Json<ChatCompletionRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    r.route_chat_completion(&req)
        .await
        .map(Json)
        .map_err(|(code, msg)| (code, Json(serde_json::json!({ "error": msg }))))
}

async fn embeddings_handler(
    State(r): State<Arc<ModelRouter>>,
    Json(req): Json<EmbeddingsRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    r.route_embeddings(&req)
        .await
        .map(Json)
        .map_err(|(code, msg)| (code, Json(serde_json::json!({ "error": msg }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn circuit_breaker_trips_fails_over_and_recovers_after_cooldown() {
        let router = ModelRouter::new(2, Duration::from_millis(25));
        router.register_route(ProfileRoute {
            profile: "coder".to_string(),
            primary: BackendTarget {
                backend_id: "exl3-muse".to_string(),
                model_id: "muse-glimmer-1.5-30b-unbound".to_string(),
                engine: InferenceEngine::ExLlamaV3,
                alignment_variant: AlignmentVariant::Unbound,
                base_url: "http://127.0.0.1:8082/v1".to_string(),
                requires_gpu: true,
            },
            fallback: Some(BackendTarget {
                backend_id: "basalt-qwen4".to_string(),
                model_id: "qwen4-35b-a3b-uncensored".to_string(),
                engine: InferenceEngine::Basalt,
                alignment_variant: AlignmentVariant::Uncensored,
                base_url: "http://127.0.0.1:8080/v1".to_string(),
                requires_gpu: true,
            }),
        });

        let (t1, fb1) = router.select_backend("coder").expect("primary");
        assert_eq!(t1.backend_id, "exl3-muse");
        assert!(!fb1);

        // 2 consecutive failures trip primary circuit -> automatic failover to fallback
        assert_eq!(router.record_failure("exl3-muse"), CircuitState::Closed);
        assert_eq!(router.record_failure("exl3-muse"), CircuitState::Open);

        let (t2, fb2) = router.select_backend("coder").expect("fallback");
        assert_eq!(t2.backend_id, "basalt-qwen4");
        assert!(fb2);

        // After cooldown, circuit transitions to HalfOpen and accepts probe again
        tokio::time::sleep(Duration::from_millis(35)).await;
        let (t3, fb3) = router.select_backend("coder").expect("half-open probe");
        assert_eq!(t3.backend_id, "exl3-muse");
        assert!(!fb3);
        router.record_success("exl3-muse");
        assert!(router
            .prometheus_metrics()
            .contains("nero_router_failovers_total 1"));
    }

    #[test]
    fn exact_cache_only_applies_to_deterministic_temperature_zero() {
        let router = ModelRouter::with_default_nero_profiles();
        let det = ChatCompletionRequest {
            model: "reflex".to_string(),
            messages: vec![serde_json::json!({"role": "user", "content": "classify"})],
            temperature: Some(0.0),
            max_tokens: Some(32),
            tools: None,
            tool_choice: None,
            reasoning_effort: None,
            no_cache: false,
        };
        let key = ModelRouter::cache_key(&det).expect("cache key");
        router.put_cache(key.clone(), serde_json::json!({"cached": true}));
        assert_eq!(
            router.get_cache(&key),
            Some(serde_json::json!({"cached": true}))
        );

        let no_cache_req = ChatCompletionRequest {
            no_cache: true,
            ..det.clone()
        };
        assert!(ModelRouter::cache_key(&no_cache_req).is_none());

        let creative = ChatCompletionRequest {
            temperature: Some(0.7),
            ..det
        };
        assert!(ModelRouter::cache_key(&creative).is_none());
    }
}
