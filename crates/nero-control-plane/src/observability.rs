//! Pure-Rust Observability, AI Telemetry Ring Buffer, OTLP/OpenInference Exporter & Qdrant Vector Sync.
//!
//! Connects NERO AI's pure-Rust control plane natively to the v6.1 Top-Tier Observability Stack:
//! - **VictoriaMetrics** (`:8428`) via enriched Prometheus `/metrics` gauges & counters
//! - **Grafana OSS** (`:3000`) via auto-provisioned VictoriaMetrics + PostgreSQL 18 dashboards
//! - **Arize Phoenix** (`:6006`) via native OpenTelemetry / OpenInference OTLP HTTP/JSON spans
//! - **Qdrant (100% Rust)** (`:6333`) via 1024-dim `bge-m3` memory mirroring & semantic vector search
//! - **Mission Control UI** (`:8000`) via live in-memory time-series ring buffer (`/api/v1/observability/timeseries`)

use jiff::Timestamp;
use nero_contracts::MemoryChoice;
use nero_memory::PermanentMemoryEngine;
use nero_model_router::{EmbeddingsRequest, ModelRouter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const MAX_TIMESERIES_POINTS: usize = 500;
const QDRANT_COLLECTION: &str = "nero_memory_v6";
/// Scripts and procedures, apart from the memory items.
const QDRANT_LIBRARY: &str = "nero_library";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTelemetryPoint {
    pub recorded_at: Timestamp,
    pub event_kind: String,
    pub profile: String,
    pub routed_agent: String,
    pub latency_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub tokens_per_sec: f64,
    pub memory_citations: usize,
    pub success: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalEndpointStatus {
    pub id: String,
    pub name: String,
    pub role: String,
    pub public_url: String,
    pub domain_url: String,
    pub configured: bool,
    pub reachable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorSyncReport {
    pub qdrant_configured: bool,
    pub qdrant_url: Option<String>,
    pub collection: String,
    pub total_memory_items: usize,
    pub points_synced: usize,
    pub embedding_source: String,
    pub dashboard_url: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorSearchReq {
    pub query: String,
    #[serde(default = "default_top_k")]
    pub limit: usize,
    #[serde(default)]
    pub memory_area: Option<MemoryChoice>,
}

const fn default_top_k() -> usize {
    5
}

pub struct ObservabilityEngine {
    http: reqwest::Client,
    otlp_traces_url: Option<String>,
    qdrant_url: Option<String>,
    victoriametrics_url: Option<String>,
    grafana_url: Option<String>,
    basalt_url: Option<String>,
    searxng_url: Option<String>,
    series: RwLock<VecDeque<AiTelemetryPoint>>,
    pub chat_requests_total: AtomicU64,
    pub chat_tokens_total: AtomicU64,
    pub chat_latency_ms_last: AtomicU64,
    pub chat_tps_x100_last: AtomicU64,
    pub hooks_fired_total: AtomicU64,
    pub hooks_blocked_total: AtomicU64,
    pub vector_points_synced_total: AtomicU64,
    pub otlp_spans_exported_total: AtomicU64,
}

pub struct OpenInferenceSpan<'a> {
    pub span_name: &'a str,
    pub openinference_kind: &'a str,
    pub model_name: &'a str,
    /// Personal text never reaches the trace viewer: only its size does.
    pub memory_area: MemoryChoice,
    pub input_preview: &'a str,
    pub output_preview: &'a str,
    pub latency_ms: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

impl ObservabilityEngine {
    #[must_use]
    pub fn from_env() -> Self {
        let env_opt = |k: &str| {
            std::env::var(k)
                .ok()
                .map(|v| v.trim().trim_end_matches('/').to_string())
                .filter(|v| !v.is_empty())
        };

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            http,
            otlp_traces_url: env_opt("NERO_OTLP_TRACES_URL"),
            qdrant_url: env_opt("NERO_QDRANT_URL"),
            victoriametrics_url: env_opt("NERO_VICTORIAMETRICS_URL"),
            grafana_url: env_opt("NERO_GRAFANA_URL"),
            basalt_url: env_opt("NERO_BASALT_BASE_URL"),
            searxng_url: env_opt("NERO_SEARXNG_URL"),
            series: RwLock::new(VecDeque::with_capacity(MAX_TIMESERIES_POINTS)),
            chat_requests_total: AtomicU64::new(0),
            chat_tokens_total: AtomicU64::new(0),
            chat_latency_ms_last: AtomicU64::new(0),
            chat_tps_x100_last: AtomicU64::new(0),
            hooks_fired_total: AtomicU64::new(0),
            hooks_blocked_total: AtomicU64::new(0),
            vector_points_synced_total: AtomicU64::new(0),
            otlp_spans_exported_total: AtomicU64::new(0),
        }
    }

    pub fn record_ai_sample(&self, point: AiTelemetryPoint) {
        self.chat_requests_total.fetch_add(1, Ordering::Relaxed);
        self.chat_tokens_total
            .fetch_add(point.completion_tokens, Ordering::Relaxed);
        self.chat_latency_ms_last
            .store(point.latency_ms, Ordering::Relaxed);
        let tps_scaled = (point.tokens_per_sec.max(0.0) * 100.0).round() as u64;
        self.chat_tps_x100_last.store(tps_scaled, Ordering::Relaxed);

        let mut ring = self.series.write().unwrap_or_else(|e| e.into_inner());
        if ring.len() >= MAX_TIMESERIES_POINTS {
            ring.pop_front();
        }
        ring.push_back(point);
    }

    pub fn record_hook_eval(&self, blocked: bool) {
        self.hooks_fired_total.fetch_add(1, Ordering::Relaxed);
        if blocked {
            self.hooks_blocked_total.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[must_use]
    pub fn list_timeseries(&self, limit: usize) -> Vec<AiTelemetryPoint> {
        let ring = self.series.read().unwrap_or_else(|e| e.into_inner());
        let take = limit.clamp(1, MAX_TIMESERIES_POINTS);
        let skip = ring.len().saturating_sub(take);
        ring.iter().skip(skip).cloned().collect()
    }

    /// Exports an OpenTelemetry + OpenInference OTLP/HTTP Protobuf (`application/x-protobuf`) span
    /// asynchronously to Arize Phoenix (or any OTLP/HTTP collector configured via `NERO_OTLP_TRACES_URL`).
    pub async fn emit_openinference_span(&self, span: OpenInferenceSpan<'_>) {
        let Some(ref url) = self.otlp_traces_url else {
            return;
        };

        let now_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let start_ns = now_ns.saturating_sub(span.latency_ms.saturating_mul(1_000_000));
        let trace_id = *Uuid::new_v4().as_bytes();
        let span_uuid = *Uuid::new_v4().as_bytes();
        let mut span_id = [0u8; 8];
        span_id.copy_from_slice(&span_uuid[..8]);

        let proto_bytes = encode_otlp_trace_protobuf(&span, &trace_id, &span_id, start_ns, now_ns);

        if let Ok(resp) = self
            .http
            .post(url)
            .header("Content-Type", "application/x-protobuf")
            .body(proto_bytes)
            .send()
            .await
        {
            if resp.status().is_success() {
                self.otlp_spans_exported_total
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Mirrors NERO's Permanent Memory items into Qdrant (100% Rust vector DB, 1024-dim Cosine)
    /// using live `bge-m3` embeddings when available (or deterministic unit-norm fallback vectors),
    /// enabling 2D UMAP/PCA cluster inspection at `http://127.0.0.1:6333/dashboard`.
    pub async fn sync_memory_to_qdrant(
        &self,
        memory: &PermanentMemoryEngine,
        router: &ModelRouter,
    ) -> VectorSyncReport {
        let items = memory.list_items();
        let Some(ref qdrant_url) = self.qdrant_url else {
            return VectorSyncReport {
                qdrant_configured: false,
                qdrant_url: None,
                collection: QDRANT_COLLECTION.to_string(),
                total_memory_items: items.len(),
                points_synced: 0,
                embedding_source: "none".to_string(),
                dashboard_url: "http://127.0.0.1:6333/dashboard".to_string(),
                error: Some(
                    "Set NERO_QDRANT_URL (e.g. http://nero-qdrant:6333) to enable live Qdrant vector mirroring."
                        .to_string(),
                ),
            };
        };

        // 1. Ensure collection exists (1024-dim Cosine matching bge-m3 & PG18 halfvec(1024))
        let col_url = format!("{qdrant_url}/collections/{QDRANT_COLLECTION}");
        let col_exists = self
            .http
            .get(&col_url)
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false);

        if !col_exists {
            let create_res = self
                .http
                .put(&col_url)
                .json(&serde_json::json!({
                    "vectors": {
                        "size": 1024,
                        "distance": "Cosine"
                    }
                }))
                .send()
                .await;
            if let Err(e) = create_res {
                return VectorSyncReport {
                    qdrant_configured: true,
                    qdrant_url: Some(qdrant_url.clone()),
                    collection: QDRANT_COLLECTION.to_string(),
                    total_memory_items: items.len(),
                    points_synced: 0,
                    embedding_source: "error".to_string(),
                    dashboard_url: "http://127.0.0.1:6333/dashboard".to_string(),
                    error: Some(format!("Failed to create Qdrant collection: {e}")),
                };
            }
        }

        // 2. Embed & build Qdrant points
        let mut points = Vec::with_capacity(items.len());
        let mut used_live_bge = false;

        for item in &items {
            let text = format!("{}: {}", item.subject, item.content);
            let vec_1024 = match embed_text_1024(router, &text).await {
                Some(v) => {
                    used_live_bge = true;
                    v
                }
                None => deterministic_unit_vec_1024(&text),
            };

            points.push(serde_json::json!({
                "id": item.id.to_string(),
                "vector": vec_1024,
                "payload": {
                    "subject": item.subject,
                    "content": truncate_str(&item.content, 600),
                    "kind": format!("{:?}", item.kind),
                    "trust": format!("{:?}", item.trust),
                    "scope": item.scope,
                    "area": item.area,
                    "source_ref": item.source_ref,
                    "confidence": item.confidence,
                    "tags": item.tags,
                }
            }));
        }

        if points.is_empty() {
            return VectorSyncReport {
                qdrant_configured: true,
                qdrant_url: Some(qdrant_url.clone()),
                collection: QDRANT_COLLECTION.to_string(),
                total_memory_items: 0,
                points_synced: 0,
                embedding_source: "empty".to_string(),
                dashboard_url: "http://127.0.0.1:6333/dashboard".to_string(),
                error: None,
            };
        }

        let upsert_url = format!("{qdrant_url}/collections/{QDRANT_COLLECTION}/points?wait=true");
        match self
            .http
            .put(&upsert_url)
            .json(&serde_json::json!({ "points": points }))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let count = points.len();
                self.vector_points_synced_total
                    .store(count as u64, Ordering::Relaxed);
                VectorSyncReport {
                    qdrant_configured: true,
                    qdrant_url: Some(qdrant_url.clone()),
                    collection: QDRANT_COLLECTION.to_string(),
                    total_memory_items: items.len(),
                    points_synced: count,
                    embedding_source: if used_live_bge {
                        "live:bge-m3(1024)".to_string()
                    } else {
                        "deterministic:sha256-proj(1024)".to_string()
                    },
                    dashboard_url: "http://127.0.0.1:6333/dashboard".to_string(),
                    error: None,
                }
            }
            Ok(resp) => {
                let status = resp.status();
                let txt = resp.text().await.unwrap_or_default();
                VectorSyncReport {
                    qdrant_configured: true,
                    qdrant_url: Some(qdrant_url.clone()),
                    collection: QDRANT_COLLECTION.to_string(),
                    total_memory_items: items.len(),
                    points_synced: 0,
                    embedding_source: "error".to_string(),
                    dashboard_url: "http://127.0.0.1:6333/dashboard".to_string(),
                    error: Some(format!("Qdrant upsert HTTP {status}: {txt}")),
                }
            }
            Err(e) => VectorSyncReport {
                qdrant_configured: true,
                qdrant_url: Some(qdrant_url.clone()),
                collection: QDRANT_COLLECTION.to_string(),
                total_memory_items: items.len(),
                points_synced: 0,
                embedding_source: "error".to_string(),
                dashboard_url: "http://127.0.0.1:6333/dashboard".to_string(),
                error: Some(format!("Qdrant connection error: {e}")),
            },
        }
    }

    pub(crate) fn has_qdrant(&self) -> bool {
        self.qdrant_url.is_some()
    }

    async fn qdrant(
        &self,
        method: reqwest::Method,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<(), String> {
        let base = self
            .qdrant_url
            .as_deref()
            .ok_or("Qdrant is not configured")?;
        let answer = self
            .http
            .request(method, format!("{base}/collections/{QDRANT_LIBRARY}{path}"))
            .json(body)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| format!("Qdrant: {e}"))?;
        let status = answer.status();
        if status.is_success() {
            return Ok(());
        }
        let said: String = answer
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        Err(format!("Qdrant answered {status}: {said}"))
    }

    /// Creates the collection of the library, and removes the points of documents that are gone.
    pub(crate) async fn keep_only_documents(&self, documents: &[String]) -> Result<(), String> {
        let wanted = serde_json::json!({ "vectors": { "size": 1024, "distance": "Cosine" } });
        if let Err(e) = self.qdrant(reqwest::Method::PUT, "", &wanted).await {
            // 409: it exists already.
            if !e.contains("409") {
                return Err(e);
            }
        }
        for field in ["area", "document", "engine", "kind"] {
            let index = serde_json::json!({ "field_name": field, "field_schema": "keyword" });
            self.qdrant(reqwest::Method::PUT, "/index?wait=true", &index)
                .await?;
        }
        let gone = serde_json::json!({
            "filter": { "must_not": [{ "key": "document", "match": { "any": documents } }] }
        });
        self.qdrant(reqwest::Method::POST, "/points/delete?wait=true", &gone)
            .await
    }

    pub(crate) async fn copy_points(&self, points: &[serde_json::Value]) -> Result<(), String> {
        let body = serde_json::json!({ "points": points });
        self.qdrant(reqwest::Method::PUT, "/points?wait=true", &body)
            .await
    }

    pub async fn search_qdrant(
        &self,
        router: &ModelRouter,
        req: &VectorSearchReq,
        choice: MemoryChoice,
    ) -> serde_json::Value {
        let Some(ref qdrant_url) = self.qdrant_url else {
            return serde_json::json!({
                "configured": false,
                "results": [],
                "error": "NERO_QDRANT_URL is not configured"
            });
        };
        let vector = match embed_text_1024(router, &req.query).await {
            Some(v) => v,
            None => deterministic_unit_vec_1024(&req.query),
        };
        let url = format!("{qdrant_url}/collections/{QDRANT_COLLECTION}/points/search");
        match self
            .http
            .post(&url)
            .json(&serde_json::json!({
                "vector": vector,
                // Every point has to match, so a point stored without an area is never found.
                "filter": { "must": [{
                    "key": "area",
                    "match": { "any": choice.allowed_areas().split(',').collect::<Vec<_>>() }
                }] },
                "limit": req.limit.clamp(1, 25),
                "with_payload": true
            }))
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp
                .json::<serde_json::Value>()
                .await
                .unwrap_or_else(|_| serde_json::json!({"result": []})),
            Ok(resp) => serde_json::json!({
                "error": format!("Qdrant HTTP {}", resp.status()),
                "result": []
            }),
            Err(e) => serde_json::json!({
                "error": format!("Qdrant unreachable: {e}"),
                "result": []
            }),
        }
    }

    /// Probes live reachability of all integrated observability, time-series, vector & GPU portals.
    pub async fn portal_statuses(&self) -> Vec<PortalEndpointStatus> {
        let probe = |opt: &Option<String>, health_suffix: &str| {
            let client = self.http.clone();
            let target = opt.as_ref().map(|base| format!("{base}{health_suffix}"));
            async move {
                match target {
                    Some(url) => client
                        .get(url)
                        .timeout(Duration::from_millis(1200))
                        .send()
                        .await
                        .map(|r| r.status().is_success() || r.status().as_u16() == 405)
                        .unwrap_or(false),
                    None => false,
                }
            }
        };

        let phoenix_base = self
            .otlp_traces_url
            .as_ref()
            .map(|u| u.trim_end_matches("/v1/traces").to_string());

        let (vm_ok, graf_ok, phx_ok, qdr_ok, bas_ok, sx_ok) = tokio::join!(
            probe(&self.victoriametrics_url, "/health"),
            probe(&self.grafana_url, "/api/health"),
            probe(&phoenix_base, "/healthz"),
            probe(&self.qdrant_url, "/readyz"),
            probe(&self.basalt_url, "/models"),
            probe(&self.searxng_url, "/"),
        );

        vec![
            PortalEndpointStatus {
                id: "grafana".to_string(),
                name: "Grafana OSS".to_string(),
                role: "Unified AI, GPU, TSDB & PG19 Dashboards".to_string(),
                public_url: "http://127.0.0.1:3000/d/nero-ai-v6-obs/nero-ai-v6-observability"
                    .to_string(),
                domain_url:
                    "http://grafana.darknero.com:8080/d/nero-ai-v6-obs/nero-ai-v6-observability"
                        .to_string(),
                configured: self.grafana_url.is_some(),
                reachable: graf_ok,
            },
            PortalEndpointStatus {
                id: "victoriametrics".to_string(),
                name: "VictoriaMetrics vmui".to_string(),
                role: "High-Compression Time-Series DB (PromQL / MetricsQL)".to_string(),
                public_url: "http://127.0.0.1:8428/vmui".to_string(),
                domain_url: "http://metrics.darknero.com:8080/vmui".to_string(),
                configured: self.victoriametrics_url.is_some(),
                reachable: vm_ok,
            },
            PortalEndpointStatus {
                id: "phoenix".to_string(),
                name: "Arize Phoenix".to_string(),
                role: "OpenTelemetry LLM Traces, Eval Drift & RAG Visualizer".to_string(),
                public_url: "http://127.0.0.1:6006".to_string(),
                domain_url: "http://traces.darknero.com:8080".to_string(),
                configured: phoenix_base.is_some(),
                reachable: phx_ok,
            },
            PortalEndpointStatus {
                id: "qdrant".to_string(),
                name: "Qdrant Vector Portal".to_string(),
                role: "100% Rust Vector DB & Interactive 2D Cluster Graph".to_string(),
                public_url: "http://127.0.0.1:6333/dashboard".to_string(),
                domain_url: "http://vector.darknero.com:8080/dashboard".to_string(),
                configured: self.qdrant_url.is_some(),
                reachable: qdr_ok,
            },
            PortalEndpointStatus {
                id: "searxng".to_string(),
                name: "SearXNG Web Search".to_string(),
                role: "Self-Hosted Private Metasearch Engine for Harness web_search".to_string(),
                public_url: "http://127.0.0.1:8888".to_string(),
                domain_url: "http://search.darknero.com:8080".to_string(),
                configured: self.searxng_url.is_some(),
                reachable: sx_ok,
            },
            PortalEndpointStatus {
                id: "basalt".to_string(),
                name: "Basalt v0.12.0 Engine".to_string(),
                role: "RTX 5070 Ti Blackwell STQ / DFlash-2 Live Stats".to_string(),
                public_url: "http://127.0.0.1:8088/".to_string(),
                domain_url: "http://llm.darknero.com:8080/".to_string(),
                configured: self.basalt_url.is_some(),
                reachable: bas_ok,
            },
        ]
    }
}

async fn embed_text_1024(router: &ModelRouter, text: &str) -> Option<Vec<f32>> {
    let req = EmbeddingsRequest {
        model: "bge-m3".to_string(),
        input: serde_json::Value::String(text.to_string()),
    };
    let resp = router.route_embeddings(&req).await.ok()?;
    let arr = resp["data"][0]["embedding"].as_array()?;
    if arr.len() != 1024 {
        return None;
    }
    let out: Vec<f32> = arr
        .iter()
        .map(|v| v.as_f64().unwrap_or(0.0) as f32)
        .collect();
    Some(out)
}

/// Deterministic 1024-dim unit-normalized feature projection (seeded by word n-grams)
/// used ONLY when `bge-m3` is offline so Qdrant vector sync never fails in CI/air-gapped dev.
#[must_use]
pub fn deterministic_unit_vec_1024(text: &str) -> Vec<f32> {
    let mut vec = vec![0.0f32; 1024];
    let lower = text.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .collect();
    if tokens.is_empty() {
        vec[0] = 1.0;
        return vec;
    }
    for tok in tokens {
        let mut h = Sha256::new();
        h.update(tok.as_bytes());
        let digest = h.finalize();
        let idx1 = (((digest[0] as usize) << 8) | (digest[1] as usize)) % 1024;
        let idx2 = (((digest[2] as usize) << 8) | (digest[3] as usize)) % 1024;
        let sign1 = if digest[4] & 1 == 0 { 1.0 } else { -1.0 };
        let sign2 = if digest[5] & 1 == 0 { 0.5 } else { -0.5 };
        vec[idx1] += sign1;
        vec[idx2] += sign2;
    }
    let norm = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut vec {
            *x /= norm;
        }
    } else {
        vec[0] = 1.0;
    }
    vec
}

fn pb_varint(buf: &mut Vec<u8>, mut val: u64) {
    loop {
        let mut byte = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn pb_tag(buf: &mut Vec<u8>, field_num: u32, wire_type: u32) {
    pb_varint(buf, u64::from((field_num << 3) | wire_type));
}

fn pb_bytes(buf: &mut Vec<u8>, field_num: u32, data: &[u8]) {
    pb_tag(buf, field_num, 2);
    pb_varint(buf, data.len() as u64);
    buf.extend_from_slice(data);
}

fn pb_fixed64(buf: &mut Vec<u8>, field_num: u32, val: u64) {
    pb_tag(buf, field_num, 1);
    buf.extend_from_slice(&val.to_le_bytes());
}

fn pb_kv_str(key: &str, val: &str) -> Vec<u8> {
    let mut any_val = Vec::new();
    pb_bytes(&mut any_val, 1, val.as_bytes());
    let mut kv = Vec::new();
    pb_bytes(&mut kv, 1, key.as_bytes());
    pb_bytes(&mut kv, 2, &any_val);
    kv
}

fn pb_kv_int(key: &str, val: u64) -> Vec<u8> {
    let mut any_val = Vec::new();
    pb_tag(&mut any_val, 3, 0);
    pb_varint(&mut any_val, val);
    let mut kv = Vec::new();
    pb_bytes(&mut kv, 1, key.as_bytes());
    pb_bytes(&mut kv, 2, &any_val);
    kv
}

/// Zero-dependency OpenTelemetry `ExportTraceServiceRequest` Protobuf wire encoder
/// carrying OpenInference semantic attributes for Arize Phoenix / OTLP collectors.
#[must_use]
pub fn encode_otlp_trace_protobuf(
    span: &OpenInferenceSpan<'_>,
    trace_id: &[u8; 16],
    span_id: &[u8; 8],
    start_ns: u64,
    end_ns: u64,
) -> Vec<u8> {
    let traced = |text: &str| match span.memory_area {
        MemoryChoice::Personal => format!("[personal, {} characters]", text.chars().count()),
        MemoryChoice::All | MemoryChoice::Work => truncate_str(text, 1200),
    };
    let mut status = Vec::new();
    pb_tag(&mut status, 3, 0);
    pb_varint(&mut status, 1); // STATUS_CODE_OK

    let mut sp = Vec::new();
    pb_bytes(&mut sp, 1, trace_id);
    pb_bytes(&mut sp, 2, span_id);
    pb_bytes(&mut sp, 5, span.span_name.as_bytes());
    pb_tag(&mut sp, 6, 0);
    pb_varint(&mut sp, 1); // SPAN_KIND_INTERNAL
    pb_fixed64(&mut sp, 7, start_ns);
    pb_fixed64(&mut sp, 8, end_ns);
    for kv in [
        pb_kv_str("openinference.span.kind", span.openinference_kind),
        pb_kv_str("llm.model_name", span.model_name),
        pb_kv_str("nero.memory_area", span.memory_area.as_str()),
        pb_kv_str("input.value", &traced(span.input_preview)),
        pb_kv_str("output.value", &traced(span.output_preview)),
        pb_kv_int("llm.token_count.prompt", span.prompt_tokens),
        pb_kv_int("llm.token_count.completion", span.completion_tokens),
        pb_kv_int(
            "llm.token_count.total",
            span.prompt_tokens + span.completion_tokens,
        ),
        pb_kv_int("nero.latency_ms", span.latency_ms),
    ] {
        pb_bytes(&mut sp, 9, &kv);
    }
    pb_bytes(&mut sp, 15, &status);

    let mut scope = Vec::new();
    pb_bytes(&mut scope, 1, b"nero-control-plane");
    pb_bytes(&mut scope, 2, b"0.6.1");

    let mut scope_spans = Vec::new();
    pb_bytes(&mut scope_spans, 1, &scope);
    pb_bytes(&mut scope_spans, 2, &sp);

    let mut resource = Vec::new();
    pb_bytes(&mut resource, 1, &pb_kv_str("service.name", "nero-ai-v6"));
    pb_bytes(
        &mut resource,
        1,
        &pb_kv_str("openinference.project.name", "nero-ai-os"),
    );

    let mut res_spans = Vec::new();
    pb_bytes(&mut res_spans, 1, &resource);
    pb_bytes(&mut res_spans, 2, &scope_spans);

    let mut req = Vec::new();
    pb_bytes(&mut req, 1, &res_spans);
    req
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_vector_is_1024_dim_unit_normalized() {
        let v1 = deterministic_unit_vec_1024("Rust E0382 borrow checker Tokio Arc");
        let v2 = deterministic_unit_vec_1024("Rust E0382 ownership Arc clone");
        assert_eq!(v1.len(), 1024);
        let norm: f32 = v1.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4);
        let cos: f32 = v1.iter().zip(v2.iter()).map(|(a, b)| a * b).sum();
        assert!(
            cos > 0.25,
            "related Rust concepts should share cosine similarity, got {cos}"
        );
    }

    #[test]
    fn otlp_protobuf_encoder_emits_valid_non_empty_wire_frame() {
        let bytes = encode_otlp_trace_protobuf(
            &OpenInferenceSpan {
                span_name: "nero.chat.general",
                openinference_kind: "LLM",
                model_name: "general",
                memory_area: MemoryChoice::All,
                input_preview: "hello",
                output_preview: "world",
                latency_ms: 420,
                prompt_tokens: 12,
                completion_tokens: 24,
            },
            &[1u8; 16],
            &[2u8; 8],
            1_700_000_000_000_000_000,
            1_700_000_000_420_000_000,
        );
        assert!(bytes.len() > 80);
        assert_eq!(bytes[0], 0x0a); // field 1 (resource_spans), wire type 2
    }
}
