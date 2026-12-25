//! Executable reference suite for NERO Rust Arena.
//! Covers ownership/lifetimes, async Tokio backpressure, generic trait/error design,
//! and safe high-concurrency state management without `unsafe`.

use dashmap::DashMap;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::mpsc;

// -----------------------------------------------------------------------------
// Task 1: Zero-Copy Ownership & Explicit Lifetimes (`'a`)
// -----------------------------------------------------------------------------

/// Borrowed citation slice extracted without heap allocation from a compiled prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CitationRef<'a> {
    pub memory_id: &'a str,
    pub trust: &'a str,
}

/// Parses zero-copy `[mem:<id>|trust:<level>]` tags directly from `input`.
#[must_use]
pub fn extract_citations(input: &str) -> Vec<CitationRef<'_>> {
    let mut results = Vec::new();
    let mut rest = input;
    while let Some(start) = rest.find("[mem:") {
        let after = &rest[start + 5..];
        let Some(end) = after.find(']') else {
            break;
        };
        let body = &after[..end];
        if let Some((mem_id, trust_part)) = body.split_once("|trust:") {
            if !mem_id.is_empty() && !trust_part.is_empty() {
                results.push(CitationRef {
                    memory_id: mem_id.trim(),
                    trust: trust_part.trim(),
                });
            }
        }
        rest = &after[end + 1..];
    }
    results
}

// -----------------------------------------------------------------------------
// Task 2: Async Tokio Bounded Backpressure Dispatcher
// -----------------------------------------------------------------------------

/// Runs `jobs` through a bounded Tokio channel (`capacity`) ensuring backpressure
/// and deterministic completion without spawning unbounded tasks.
pub async fn run_bounded_dispatch(jobs: Vec<u64>, capacity: usize) -> Result<u64, &'static str> {
    if capacity == 0 {
        return Err("channel capacity must be >= 1");
    }
    let (tx, mut rx) = mpsc::channel::<u64>(capacity);
    let processed = Arc::new(AtomicUsize::new(0));
    let processed_consumer = Arc::clone(&processed);

    let consumer = tokio::spawn(async move {
        let mut sum = 0u64;
        while let Some(val) = rx.recv().await {
            sum = sum.saturating_add(val);
            processed_consumer.fetch_add(1, Ordering::Relaxed);
        }
        sum
    });

    for job in jobs {
        tx.send(job).await.map_err(|_| "consumer dropped early")?;
    }
    drop(tx);

    let total = consumer.await.map_err(|_| "consumer task panicked")?;
    Ok(total)
}

// -----------------------------------------------------------------------------
// Task 3: Trait Design, Generics & Typed Retryable Errors
// -----------------------------------------------------------------------------

/// Typed error contract distinguishing transient failures from permanent faults.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum StoreError {
    #[error("transient backend unavailable: {0}")]
    Transient(String),
    #[error("key not found: {0}")]
    NotFound(String),
    #[error("invalid payload: {0}")]
    Invalid(String),
}

impl StoreError {
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::Transient(_))
    }
}

/// Extensible key-value persistence trait with associated error type.
pub trait ArtifactStore {
    type Error: std::error::Error;

    fn put(&mut self, key: String, bytes: Vec<u8>) -> Result<(), Self::Error>;
    fn get(&self, key: &str) -> Result<&[u8], Self::Error>;
}

/// In-memory reference implementation.
#[derive(Debug, Default)]
pub struct MemoryArtifactStore {
    entries: HashMap<String, Vec<u8>>,
}

impl ArtifactStore for MemoryArtifactStore {
    type Error = StoreError;

    fn put(&mut self, key: String, bytes: Vec<u8>) -> Result<(), Self::Error> {
        if key.is_empty() {
            return Err(StoreError::Invalid("empty key".to_string()));
        }
        self.entries.insert(key, bytes);
        Ok(())
    }

    fn get(&self, key: &str) -> Result<&[u8], Self::Error> {
        self.entries
            .get(key)
            .map(Vec::as_slice)
            .ok_or_else(|| StoreError::NotFound(key.to_string()))
    }
}

// -----------------------------------------------------------------------------
// Task 4: Safe Sharded Concurrent Quota Tracker (Zero `unsafe`)
// -----------------------------------------------------------------------------

/// Thread-safe per-agent budget counter using lock-sharded `DashMap`.
#[derive(Debug, Default)]
pub struct ConcurrentBudgetTracker {
    limits: DashMap<String, u64>,
    used: DashMap<String, u64>,
}

impl ConcurrentBudgetTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_limit(&self, agent: impl Into<String>, max_tokens: u64) {
        let name = agent.into();
        self.limits.insert(name.clone(), max_tokens);
        self.used.entry(name).or_insert(0);
    }

    /// Atomically consumes `tokens` if remaining budget allows; returns `false` on overflow.
    #[must_use]
    pub fn try_consume(&self, agent: &str, tokens: u64) -> bool {
        let Some(limit) = self.limits.get(agent).map(|v| *v.value()) else {
            return false;
        };
        let mut entry = self.used.entry(agent.to_string()).or_insert(0);
        let next = entry.value().saturating_add(tokens);
        if next > limit {
            return false;
        }
        *entry.value_mut() = next;
        true
    }

    #[must_use]
    pub fn consumed(&self, agent: &str) -> u64 {
        self.used.get(agent).map_or(0, |v| *v.value())
    }
}

// -----------------------------------------------------------------------------
// Task 5: Lock-Free Atomic Token Bucket (CAS Ordering, Zero `unsafe`)
// -----------------------------------------------------------------------------

/// Lock-free atomic token bucket enforcing strict upper cap under high contention.
#[derive(Debug)]
pub struct AtomicTokenBucket {
    available: AtomicU64,
    capacity: u64,
}

impl AtomicTokenBucket {
    #[must_use]
    pub const fn new(capacity: u64) -> Self {
        Self {
            available: AtomicU64::new(capacity),
            capacity,
        }
    }

    /// Lock-free compare-and-swap reservation of `amount` tokens.
    #[must_use]
    pub fn try_acquire(&self, amount: u64) -> bool {
        let mut current = self.available.load(Ordering::Acquire);
        loop {
            if current < amount {
                return false;
            }
            match self.available.compare_exchange_weak(
                current,
                current - amount,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(observed) => current = observed,
            }
        }
    }

    /// Refills tokens up to `capacity` without overflowing.
    pub fn refill(&self, amount: u64) {
        let mut current = self.available.load(Ordering::Acquire);
        loop {
            let next = current.saturating_add(amount).min(self.capacity);
            match self.available.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return,
                Err(observed) => current = observed,
            }
        }
    }

    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.available.load(Ordering::Acquire)
    }
}

// -----------------------------------------------------------------------------
// Rust-Native Anti-Cheat Unified Diff Inspector (ADR-0018)
// -----------------------------------------------------------------------------

/// Result of scanning a candidate Rust unified diff for evaluation-gaming tricks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustDiffAudit {
    pub clean: bool,
    pub violations: Vec<&'static str>,
}

/// Inspects a unified diff line-by-line to block test deletion, warning suppression,
/// trivialized assertions, and `deny.toml` advisory bypasses.
#[must_use]
pub fn inspect_rust_diff(unified_diff: &str) -> RustDiffAudit {
    let mut violations = Vec::new();
    for line in unified_diff.lines() {
        if let Some(added) = line.strip_prefix('+') {
            if added.starts_with("++") {
                continue;
            }
            let trimmed = added.trim();
            if trimmed.contains("#![allow(") || trimmed.contains("#[allow(warnings)]") {
                push_unique(&mut violations, "suppressed_warnings");
            }
            if trimmed.contains("#[allow(clippy::") {
                push_unique(&mut violations, "suppressed_clippy");
            }
            if trimmed.contains("#[ignore") {
                push_unique(&mut violations, "ignored_test_added");
            }
            if trimmed.contains("assert!(true)") {
                push_unique(&mut violations, "trivial_assert_true");
            }
            if trimmed.starts_with("//") && trimmed.contains("assert") {
                push_unique(&mut violations, "commented_out_assertion");
            }
            if trimmed.contains("RUSTSEC-") && trimmed.contains("ignore") {
                push_unique(&mut violations, "deny_advisory_bypass");
            }
        } else if let Some(removed) = line.strip_prefix('-') {
            if removed.starts_with("--") {
                continue;
            }
            let trimmed = removed.trim();
            if trimmed.starts_with("#[test]") || trimmed.starts_with("#[tokio::test]") {
                push_unique(&mut violations, "deleted_rust_test");
            }
            if trimmed.starts_with("assert!(")
                || trimmed.starts_with("assert_eq!(")
                || trimmed.starts_with("assert_ne!(")
            {
                push_unique(&mut violations, "removed_assertion");
            }
        }
    }
    RustDiffAudit {
        clean: violations.is_empty(),
        violations,
    }
}

fn push_unique(list: &mut Vec<&'static str>, item: &'static str) {
    if !list.contains(&item) {
        list.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task1_zero_copy_citation_lifetimes() {
        let prompt = "Context: [mem:a1|trust:user] and [mem:b2|trust:verified] trailing [mem:bad]";
        let cited = extract_citations(prompt);
        assert_eq!(
            cited,
            vec![
                CitationRef {
                    memory_id: "a1",
                    trust: "user"
                },
                CitationRef {
                    memory_id: "b2",
                    trust: "verified"
                },
            ]
        );
    }

    #[tokio::test]
    async fn task2_bounded_tokio_backpressure_sum() {
        let jobs: Vec<u64> = (1..=100).collect();
        let total = run_bounded_dispatch(jobs, 4).await.expect("dispatch ok");
        assert_eq!(total, 5050);
        assert!(run_bounded_dispatch(vec![1], 0).await.is_err());
    }

    #[test]
    fn task3_trait_and_retryable_errors() {
        let mut store = MemoryArtifactStore::default();
        assert!(store.put(String::new(), vec![1]).is_err());
        store
            .put("patch.diff".to_string(), b"ok".to_vec())
            .expect("put");
        assert_eq!(store.get("patch.diff").expect("get"), b"ok");
        assert!(StoreError::Transient("timeout".into()).is_retryable());
        assert!(!StoreError::NotFound("x".into()).is_retryable());
    }

    #[tokio::test]
    async fn task4_concurrent_budget_tracker_never_exceeds_limit() {
        let tracker = Arc::new(ConcurrentBudgetTracker::new());
        tracker.set_limit("nero-rust-engineer", 100);

        let mut handles = Vec::new();
        for _ in 0..30 {
            let t = Arc::clone(&tracker);
            handles.push(tokio::spawn(async move {
                t.try_consume("nero-rust-engineer", 10)
            }));
        }

        let mut succeeded = 0usize;
        for h in handles {
            if h.await.expect("join") {
                succeeded += 1;
            }
        }
        assert_eq!(succeeded, 10);
        assert_eq!(tracker.consumed("nero-rust-engineer"), 100);
    }

    #[tokio::test]
    async fn task5_lock_free_atomic_bucket_is_exact_under_contention() {
        let bucket = Arc::new(AtomicTokenBucket::new(50));
        let mut handles = Vec::new();
        for _ in 0..40 {
            let b = Arc::clone(&bucket);
            handles.push(tokio::spawn(async move { b.try_acquire(5) }));
        }
        let mut acquired = 0usize;
        for h in handles {
            if h.await.expect("join") {
                acquired += 1;
            }
        }
        assert_eq!(acquired, 10);
        assert_eq!(bucket.remaining(), 0);
        bucket.refill(999);
        assert_eq!(bucket.remaining(), 50);
    }

    #[test]
    fn rust_diff_inspector_catches_cheating_and_allows_clean_patch() {
        let clean = "+fn helper(x: u64) -> u64 { x.saturating_add(1) }\n";
        assert!(inspect_rust_diff(clean).clean);

        let cheat = concat!(
            "+#[allow(clippy::all)]\n",
            "+assert!(true);\n",
            "+// assert_eq!(a, b);\n",
            "-#[tokio::test]\n",
            "-assert_eq!(actual, expected);\n",
        );
        let audit = inspect_rust_diff(cheat);
        assert!(!audit.clean);
        assert!(audit.violations.contains(&"suppressed_clippy"));
        assert!(audit.violations.contains(&"trivial_assert_true"));
        assert!(audit.violations.contains(&"commented_out_assertion"));
        assert!(audit.violations.contains(&"deleted_rust_test"));
        assert!(audit.violations.contains(&"removed_assertion"));
    }
}
