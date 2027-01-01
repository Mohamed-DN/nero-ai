//! The Watcher — Real-Time Sliding-Window Log Forensics Engine.
//!
//! Upgraded from `DB-AI`'s per-container Python threads into a lock-light pure-Rust
//! ring buffer (`VecDeque<String>`). Maintains the last `window_size` (default 100)
//! log lines per database/service target and immediately emits a structured
//! `ForensicIncident` carrying exact causal pre-crash context when critical signatures fire.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    RwLock,
};
use uuid::Uuid;

const MAX_INCIDENTS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForensicSeverity {
    Critical,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForensicIncident {
    pub id: String,
    pub target: String,
    pub engine_hint: String,
    pub matched_signature: String,
    pub severity: ForensicSeverity,
    pub trigger_line: String,
    /// Exact preceding sliding-window log lines captured right up to the error.
    pub context_lines: Vec<String>,
    pub detected_at: Timestamp,
}

struct TargetRing {
    buffer: VecDeque<String>,
    last_signature_at: HashMap<String, i64>,
}

/// Multi-target sliding-window log forensics watcher with burst deduplication.
pub struct LogForensicsWatcher {
    window_size: usize,
    dedup_window_secs: i64,
    rings: RwLock<HashMap<String, TargetRing>>,
    /// The newest `MAX_INCIDENTS`; the alert book keeps what the operator has to see.
    incidents: RwLock<VecDeque<ForensicIncident>>,
    incidents_total: AtomicU64,
}

impl LogForensicsWatcher {
    #[must_use]
    pub fn new(window_size: usize, dedup_window_secs: i64) -> Self {
        Self {
            window_size: window_size.clamp(10, 500),
            dedup_window_secs: dedup_window_secs.max(0),
            rings: RwLock::new(HashMap::new()),
            incidents: RwLock::new(VecDeque::new()),
            incidents_total: AtomicU64::new(0),
        }
    }

    /// Ingests a batch of raw log lines for `target` and returns any newly detected incidents.
    pub fn ingest_lines(&self, target: &str, lines: &[String]) -> Vec<ForensicIncident> {
        let mut emitted = Vec::new();
        let now = Timestamp::now();
        let now_sec = now.as_second();

        let mut rings = self.rings.write().unwrap_or_else(|e| e.into_inner());
        let ring = rings
            .entry(target.to_string())
            .or_insert_with(|| TargetRing {
                buffer: VecDeque::with_capacity(self.window_size),
                last_signature_at: HashMap::new(),
            });

        for raw in lines {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if ring.buffer.len() >= self.window_size {
                ring.buffer.pop_front();
            }
            ring.buffer.push_back(line.to_string());

            if let Some((sig, severity, engine_hint)) = match_critical_signature(line) {
                let suppressed = ring
                    .last_signature_at
                    .get(&sig)
                    .is_some_and(|&prev| now_sec.saturating_sub(prev) < self.dedup_window_secs);
                if suppressed {
                    continue;
                }
                ring.last_signature_at.insert(sig.clone(), now_sec);

                let incident = ForensicIncident {
                    id: Uuid::new_v4().to_string(),
                    target: target.to_string(),
                    engine_hint: engine_hint.to_string(),
                    matched_signature: sig,
                    severity,
                    trigger_line: line.to_string(),
                    context_lines: ring.buffer.iter().cloned().collect(),
                    detected_at: now,
                };
                emitted.push(incident);
            }
        }
        drop(rings);

        if !emitted.is_empty() {
            let mut store = self.incidents.write().unwrap_or_else(|e| e.into_inner());
            store.extend(emitted.iter().cloned());
            let excess = store.len().saturating_sub(MAX_INCIDENTS);
            store.drain(..excess);
            self.incidents_total
                .fetch_add(emitted.len() as u64, Ordering::Relaxed);
        }
        emitted
    }

    pub fn list_incidents(&self) -> Vec<ForensicIncident> {
        self.incidents
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    /// Incidents detected since the start.
    pub fn incidents_total(&self) -> u64 {
        self.incidents_total.load(Ordering::Relaxed)
    }
}

impl Default for LogForensicsWatcher {
    fn default() -> Self {
        Self::new(100, 30)
    }
}

/// Deterministic zero-regex signature classifier for Oracle, PostgreSQL, Valkey & Linux OOM logs.
fn match_critical_signature(line: &str) -> Option<(String, ForensicSeverity, &'static str)> {
    let upper = line.to_ascii_uppercase();

    // Oracle ORA-xxxxx / TNS-xxxxx codes
    if let Some(code) = extract_prefixed_digits(&upper, "ORA-") {
        return Some((code, ForensicSeverity::Critical, "oracle"));
    }
    if let Some(code) = extract_prefixed_digits(&upper, "TNS-") {
        return Some((code, ForensicSeverity::Critical, "oracle"));
    }

    // PostgreSQL & Kernel fatal patterns
    for (needle, label, severity, engine) in [
        (
            "PANIC:",
            "PG_PANIC",
            ForensicSeverity::Critical,
            "postgresql",
        ),
        (
            "FATAL:",
            "PG_FATAL",
            ForensicSeverity::Critical,
            "postgresql",
        ),
        (
            "DEADLOCK DETECTED",
            "DEADLOCK_DETECTED",
            ForensicSeverity::Critical,
            "postgresql",
        ),
        (
            "CHECKSUM FAILURE",
            "CHECKSUM_CORRUPTION",
            ForensicSeverity::Critical,
            "postgresql",
        ),
        (
            "CORRUPT",
            "DATA_CORRUPTION",
            ForensicSeverity::Critical,
            "database",
        ),
        (
            "OUT OF MEMORY",
            "OOM_KILLER",
            ForensicSeverity::Critical,
            "linux",
        ),
        (
            "REPLICATION SLOT",
            "REPLICATION_SLOT_WARNING",
            ForensicSeverity::Warning,
            "postgresql",
        ),
        (
            "TOO MANY CLIENTS",
            "SESSION_OVERFLOW",
            ForensicSeverity::Critical,
            "postgresql",
        ),
    ] {
        if upper.contains(needle) {
            return Some((label.to_string(), severity, engine));
        }
    }

    None
}

fn extract_prefixed_digits(upper: &str, prefix: &str) -> Option<String> {
    let idx = upper.find(prefix)?;
    let rest = &upper[idx + prefix.len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() >= 4 {
        Some(format!("{prefix}{digits}"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_captures_pre_crash_ring_context_and_deduplicates_bursts() {
        let watcher = LogForensicsWatcher::new(10, 60);
        let batch = vec![
            "2026-12-25 18:00:01 checkpoint starting: wal".to_string(),
            "2026-12-25 18:00:02 active_sessions=498".to_string(),
            "2026-12-25 18:00:03 ORA-04031: unable to allocate shared memory".to_string(),
            "2026-12-25 18:00:04 ORA-04031: unable to allocate shared memory".to_string(),
        ];
        let found = watcher.ingest_lines("ora-lab-01", &batch);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].matched_signature, "ORA-04031");
        assert_eq!(found[0].engine_hint, "oracle");
        assert_eq!(found[0].context_lines.len(), 3);
        assert!(found[0].context_lines[0].contains("checkpoint starting"));
    }

    #[test]
    fn watcher_detects_postgres_deadlock_and_checksum_failure() {
        let watcher = LogForensicsWatcher::new(50, 0);
        let found = watcher.ingest_lines(
            "pg18-lab",
            &[
                "ERROR:  deadlock detected".to_string(),
                "WARNING: page verification failed: checksum failure".to_string(),
            ],
        );
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].matched_signature, "DEADLOCK_DETECTED");
        assert_eq!(found[1].matched_signature, "CHECKSUM_CORRUPTION");
    }
}
