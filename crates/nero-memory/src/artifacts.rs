//! Temporal Claim-Check Artifact Store in Pure Rust (ADR-0021).
//!
//! Transparently offloads payloads exceeding `threshold_bytes` (default 64 KiB)
//! into SHA-256 content-addressed storage so Temporal workflows stay far beneath
//! the hard 2 MiB payload / 4 MiB gRPC ceiling.

use dashmap::DashMap;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Default threshold above which payloads offload to claim-check pointers (64 KiB).
pub const DEFAULT_OFFLOAD_THRESHOLD_BYTES: usize = 64 * 1024;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ArtifactError {
    #[error("artifact not found: {0}")]
    NotFound(String),
    #[error("artifact integrity mismatch for {uri}: expected {expected}, got {actual}")]
    IntegrityMismatch {
        uri: String,
        expected: String,
        actual: String,
    },
    #[error("invalid utf-8 in text artifact: {0}")]
    InvalidUtf8(String),
}

/// Lightweight claim-check pointer passed safely across Temporal workflow boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRef {
    pub uri: String,
    pub sha256: String,
    pub size_bytes: usize,
    pub content_type: String,
    pub created_at: Timestamp,
}

/// Result of packing a payload for Temporal workflow boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum PackedPayload {
    Inline { text: String, size_bytes: usize },
    Offloaded { r#ref: ArtifactRef },
}

/// Thread-safe content-addressed artifact store backing Temporal Claim-Check & Observation Masking.
#[derive(Debug)]
pub struct ClaimCheckStore {
    threshold_bytes: usize,
    blobs: DashMap<String, Vec<u8>>,
}

impl Default for ClaimCheckStore {
    fn default() -> Self {
        Self::new(DEFAULT_OFFLOAD_THRESHOLD_BYTES)
    }
}

impl ClaimCheckStore {
    #[must_use]
    pub fn new(threshold_bytes: usize) -> Self {
        Self {
            threshold_bytes: threshold_bytes.max(64),
            blobs: DashMap::new(),
        }
    }

    /// Stores raw bytes under `nero-artifact://sha256/<digest>`.
    #[must_use]
    pub fn put_bytes(&self, data: Vec<u8>, content_type: impl Into<String>) -> ArtifactRef {
        let digest = sha256_hex(&data);
        let uri = format!("nero-artifact://sha256/{digest}");
        let size_bytes = data.len();
        self.blobs.insert(uri.clone(), data);
        ArtifactRef {
            uri,
            sha256: digest,
            size_bytes,
            content_type: content_type.into(),
            created_at: Timestamp::now(),
        }
    }

    /// Stores UTF-8 text as an integrity-verified claim-check blob.
    #[must_use]
    pub fn put_text(&self, text: &str, content_type: impl Into<String>) -> ArtifactRef {
        self.put_bytes(text.as_bytes().to_vec(), content_type)
    }

    /// Returns inline payload if <= threshold, else offloads to content-addressed store.
    #[must_use]
    pub fn pack_for_temporal(&self, text: &str, content_type: impl Into<String>) -> PackedPayload {
        let size_bytes = text.len();
        if size_bytes <= self.threshold_bytes {
            PackedPayload::Inline {
                text: text.to_string(),
                size_bytes,
            }
        } else {
            PackedPayload::Offloaded {
                r#ref: self.put_text(text, content_type),
            }
        }
    }

    /// Fetches and cryptographically verifies raw artifact bytes.
    pub fn fetch_bytes(&self, artifact_ref: &ArtifactRef) -> Result<Vec<u8>, ArtifactError> {
        let raw = self
            .blobs
            .get(&artifact_ref.uri)
            .map(|v| v.value().clone())
            .ok_or_else(|| ArtifactError::NotFound(artifact_ref.uri.clone()))?;
        let actual = sha256_hex(&raw);
        if actual != artifact_ref.sha256 {
            return Err(ArtifactError::IntegrityMismatch {
                uri: artifact_ref.uri.clone(),
                expected: artifact_ref.sha256.clone(),
                actual,
            });
        }
        Ok(raw)
    }

    /// Fetches and verifies a UTF-8 text artifact.
    pub fn fetch_text(&self, artifact_ref: &ArtifactRef) -> Result<String, ArtifactError> {
        let raw = self.fetch_bytes(artifact_ref)?;
        String::from_utf8(raw).map_err(|e| ArtifactError::InvalidUtf8(e.to_string()))
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.blobs.len()
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}
