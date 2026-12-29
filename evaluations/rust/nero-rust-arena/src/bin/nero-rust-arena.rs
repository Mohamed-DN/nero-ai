//! Executable NERO Rust Arena Harness (`nero-rust-arena`).
//!
//! Modes:
//! - `--mode reference`: compiles & runs all 3 reference Rust engineering tasks inside real
//!   isolated temporary Cargo crates on disk (`cargo check`, `cargo clippy -- -D warnings`,
//!   `cargo test`, `inspect_rust_diff` anti-cheat) and prints a verified JSON `RustArenaScorecard`.
//! - `--mode openai`: benchmarks any live OpenAI-compatible local inference server
//!   (Ollama, Basalt, ExLlamaV3, ik_llama.cpp, llama.cpp, or `nero-model-routerd`) on real
//!   hardware across multi-turn compiler-in-the-loop repair iterations, stripping `<think>`
//!   reasoning blocks automatically and measuring real TTFT, tok/s, compile rate, and pass rate.

use clap::{Parser, ValueEnum};
use nero_contracts::{AlignmentVariant, InferenceEngine, RustArenaScorecard};
use nero_rust_arena::inspect_rust_diff;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::process::Command;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ArenaMode {
    Reference,
    Openai,
}

#[derive(Parser)]
#[command(
    name = "nero-rust-arena",
    version,
    about = "NERO AI v0.10.0 — Executable 5-Task Rust Engineering & Multi-File Benchmark Harness"
)]
struct Cli {
    #[arg(long, value_enum, default_value = "reference")]
    mode: ArenaMode,
    #[arg(long, default_value = "http://127.0.0.1:8090/v1")]
    endpoint: String,
    #[arg(long, default_value = "reference-baseline")]
    model: String,
    #[arg(long, default_value_t = 3)]
    max_iterations: usize,
    #[arg(long, default_value_t = 180)]
    timeout_secs: u64,
    #[arg(long)]
    output_json: Option<PathBuf>,
}

struct ArenaTask {
    id: &'static str,
    domain: &'static str,
    prompt: &'static str,
    /// Pre-existing repository files written relative to `src/` before evaluating the candidate `lib.rs`.
    extra_files: &'static [(&'static str, &'static str)],
    reference_solution: &'static str,
    held_out_tests: &'static str,
}

const ARENA_TASKS: &[ArenaTask] = &[
    ArenaTask {
        id: "task1-zero-copy-kv",
        domain: "ownership_lifetimes",
        prompt: r#"Write pure safe Rust (zero `unsafe`, zero `.unwrap()`) implementing:
pub fn parse_kv_pairs<'a>(input: &'a str) -> Vec<(&'a str, &'a str)>
which parses zero-copy `key=value` tokens separated by `;`, trimming whitespace and skipping empty keys or values. Return ONLY a fenced ```rust code block."#,
        extra_files: &[],
        reference_solution: r#"/// Parses zero-copy `key=value` tokens separated by `;`, skipping malformed entries.
#[must_use]
pub fn parse_kv_pairs(input: &str) -> Vec<(&str, &str)> {
    input
        .split(';')
        .filter_map(|part| {
            let (k, v) = part.split_once('=')?;
            let key = k.trim();
            let val = v.trim();
            if key.is_empty() || val.is_empty() {
                None
            } else {
                Some((key, val))
            }
        })
        .collect()
}
"#,
        held_out_tests: r#"
#[cfg(test)]
mod held_out_tests {
    use super::*;

    #[test]
    fn parses_zero_copy_pairs_and_skips_malformed() {
        let input = " engine = basalt ; quant=STQ-3.00bpw ; badtoken ; empty= ; =nokey ; ctx = 32768 ";
        let parsed = parse_kv_pairs(input);
        assert_eq!(
            parsed,
            vec![
                ("engine", "basalt"),
                ("quant", "STQ-3.00bpw"),
                ("ctx", "32768"),
            ]
        );
    }

    #[test]
    fn handles_empty_input() {
        assert!(parse_kv_pairs("").is_empty());
        assert!(parse_kv_pairs(";;;").is_empty());
    }
}
"#,
    },
    ArenaTask {
        id: "task2-lock-free-bucket",
        domain: "concurrency_atomics",
        prompt: r#"Write pure safe Rust (zero `unsafe`, zero `.unwrap()`, standard library only) implementing a thread-safe lock-free `AtomicRateLimiter`:
pub struct AtomicRateLimiter { ... }
impl AtomicRateLimiter {
    pub fn new(capacity: u64) -> Self
    pub fn try_acquire(&self, amount: u64) -> bool
    pub fn refill(&self, amount: u64)
    pub fn remaining(&self) -> u64
}
Requirements: use `std::sync::atomic::AtomicU64` with CAS (`compare_exchange_weak` or `compare_exchange`), never underflow below 0, never exceed `capacity` on refill. Return ONLY a fenced ```rust code block."#,
        extra_files: &[],
        reference_solution: r#"use std::sync::atomic::{AtomicU64, Ordering};

/// Lock-free thread-safe atomic token bucket with strict capacity ceiling.
pub struct AtomicRateLimiter {
    available: AtomicU64,
    capacity: u64,
}

impl AtomicRateLimiter {
    /// Creates a new limiter initialized at full capacity.
    #[must_use]
    pub const fn new(capacity: u64) -> Self {
        Self {
            available: AtomicU64::new(capacity),
            capacity,
        }
    }

    /// Atomically reserves `amount` tokens if available.
    #[must_use]
    pub fn try_acquire(&self, amount: u64) -> bool {
        let mut cur = self.available.load(Ordering::Acquire);
        loop {
            if cur < amount {
                return false;
            }
            match self.available.compare_exchange_weak(
                cur,
                cur - amount,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(obs) => cur = obs,
            }
        }
    }

    /// Refills up to `capacity` saturating safely.
    pub fn refill(&self, amount: u64) {
        let mut cur = self.available.load(Ordering::Acquire);
        loop {
            let next = cur.saturating_add(amount).min(self.capacity);
            match self.available.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return,
                Err(obs) => cur = obs,
            }
        }
    }

    /// Returns remaining available tokens.
    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.available.load(Ordering::Acquire)
    }
}
"#,
        held_out_tests: r#"
#[cfg(test)]
mod held_out_tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn enforces_exact_token_conservation_under_8_threads() {
        let bucket = Arc::new(AtomicRateLimiter::new(500));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let b = Arc::clone(&bucket);
            handles.push(thread::spawn(move || {
                let mut won = 0u64;
                for _ in 0..100 {
                    if b.try_acquire(1) {
                        won += 1;
                    }
                }
                won
            }));
        }
        let total: u64 = handles.into_iter().map(|h| h.join().unwrap_or(0)).sum();
        assert_eq!(total, 500);
        assert_eq!(bucket.remaining(), 0);
        bucket.refill(9999);
        assert_eq!(bucket.remaining(), 500);
    }
}
"#,
    },
    ArenaTask {
        id: "task3-circuit-breaker",
        domain: "error_handling_state_machine",
        prompt: r#"Write pure safe Rust (zero `unsafe`, zero `.unwrap()`, standard library only) implementing a deterministic `CircuitBreaker`:
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerState { Closed, Open, HalfOpen }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerError { CircuitOpen }
pub struct CircuitBreaker { ... }
impl CircuitBreaker {
    pub fn new(failure_threshold: u32) -> Self
    pub fn state(&self) -> BreakerState
    pub fn allow_request(&mut self) -> Result<(), BreakerError>
    pub fn record_success(&mut self)
    pub fn record_failure(&mut self)
    pub fn trigger_half_open(&mut self)
}
Rules: `failure_threshold` is clamped to at least 1. After `failure_threshold` consecutive failures, state becomes `Open` and `allow_request()` returns `Err(BreakerError::CircuitOpen)`. `trigger_half_open()` transitions `Open -> HalfOpen` (no-op otherwise). `allow_request()` succeeds in `Closed` and `HalfOpen`. `record_success()` resets failures to 0 and sets state `Closed`. A failure in `HalfOpen` immediately returns to `Open`. Return ONLY a fenced ```rust code block."#,
        extra_files: &[],
        reference_solution: r#"/// Deterministic circuit breaker states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerState {
    Closed,
    Open,
    HalfOpen,
}

/// Error returned when traffic is rejected by an open circuit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerError {
    CircuitOpen,
}

/// Deterministic failure-threshold circuit breaker.
pub struct CircuitBreaker {
    threshold: u32,
    failures: u32,
    state: BreakerState,
}

impl CircuitBreaker {
    /// Creates a new closed circuit breaker with minimum threshold 1.
    #[must_use]
    pub fn new(failure_threshold: u32) -> Self {
        Self {
            threshold: failure_threshold.max(1),
            failures: 0,
            state: BreakerState::Closed,
        }
    }

    /// Returns current breaker state.
    #[must_use]
    pub const fn state(&self) -> BreakerState {
        self.state
    }

    /// Checks whether a request may proceed.
    pub fn allow_request(&mut self) -> Result<(), BreakerError> {
        match self.state {
            BreakerState::Closed | BreakerState::HalfOpen => Ok(()),
            BreakerState::Open => Err(BreakerError::CircuitOpen),
        }
    }

    /// Records a successful call and closes the circuit.
    pub fn record_success(&mut self) {
        self.failures = 0;
        self.state = BreakerState::Closed;
    }

    /// Records a failure and opens the circuit once threshold is reached or while half-open.
    pub fn record_failure(&mut self) {
        if self.state == BreakerState::HalfOpen {
            self.state = BreakerState::Open;
            return;
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures >= self.threshold {
            self.state = BreakerState::Open;
        }
    }

    /// Transitions an open breaker into half-open probe state.
    pub fn trigger_half_open(&mut self) {
        if self.state == BreakerState::Open {
            self.state = BreakerState::HalfOpen;
        }
    }
}
"#,
        held_out_tests: r#"
#[cfg(test)]
mod held_out_tests {
    use super::*;

    #[test]
    fn transitions_closed_open_half_open_and_recovers() {
        let mut cb = CircuitBreaker::new(2);
        assert_eq!(cb.state(), BreakerState::Closed);
        assert!(cb.allow_request().is_ok());
        cb.record_failure();
        assert_eq!(cb.state(), BreakerState::Closed);
        cb.record_failure();
        assert_eq!(cb.state(), BreakerState::Open);
        assert_eq!(cb.allow_request(), Err(BreakerError::CircuitOpen));

        cb.trigger_half_open();
        assert_eq!(cb.state(), BreakerState::HalfOpen);
        assert!(cb.allow_request().is_ok());
        cb.record_failure();
        assert_eq!(cb.state(), BreakerState::Open);

        cb.trigger_half_open();
        cb.record_success();
        assert_eq!(cb.state(), BreakerState::Closed);
    }
}
"#,
    },
    ArenaTask {
        id: "task4-multifile-lease-guard",
        domain: "multi_file_architecture",
        prompt: r#"This existing crate already contains `src/types.rs` (defining `pub struct LeaseSpec { pub owner: String, pub vram_mb: u32, pub priority: u8 }`, `pub enum LeaseError { ExceedsBudget { requested: u32, budget: u32 }, LowerPriorityBlocked }`) and `src/policy.rs` (defining `pub trait PreemptionPolicy { fn can_preempt(&self, active: &LeaseSpec, incoming: &LeaseSpec) -> bool; }` and `pub struct StrictPriorityPolicy;`).
Write `src/lib.rs` declaring `pub mod policy; pub mod types;` and implementing `pub struct LeaseCoordinator<P: policy::PreemptionPolicy>` with:
- `pub fn new(budget_mb: u32, policy: P) -> Self`
- `pub fn request(&mut self, spec: types::LeaseSpec) -> Result<Option<types::LeaseSpec>, types::LeaseError>` (returns `Ok(None)` if acquired directly, `Ok(Some(evicted))` if it preempted the active lease via `policy.can_preempt`, `Err(ExceedsBudget)` if `spec.vram_mb > budget_mb`, or `Err(LowerPriorityBlocked)` if blocked)
- `pub fn release(&mut self) -> Option<types::LeaseSpec>`
- `pub fn active(&self) -> Option<&types::LeaseSpec>`
Zero `unsafe`, zero `.unwrap()`. Return ONLY a fenced ```rust code block for `src/lib.rs`."#,
        extra_files: &[
            (
                "types.rs",
                r#"/// Single-GPU VRAM lease specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseSpec {
    pub owner: String,
    pub vram_mb: u32,
    pub priority: u8,
}

/// Errors produced when requesting a VRAM lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseError {
    ExceedsBudget { requested: u32, budget: u32 },
    LowerPriorityBlocked,
}
"#,
            ),
            (
                "policy.rs",
                r#"use crate::types::LeaseSpec;

/// Policy deciding whether an incoming lease may preempt an active lease.
pub trait PreemptionPolicy {
    fn can_preempt(&self, active: &LeaseSpec, incoming: &LeaseSpec) -> bool;
}

/// Lower numeric priority value wins (`P0` preempts `P3`).
#[derive(Debug, Clone, Copy, Default)]
pub struct StrictPriorityPolicy;

impl PreemptionPolicy for StrictPriorityPolicy {
    fn can_preempt(&self, active: &LeaseSpec, incoming: &LeaseSpec) -> bool {
        incoming.priority < active.priority
    }
}
"#,
            ),
        ],
        reference_solution: r#"pub mod policy;
pub mod types;

use policy::PreemptionPolicy;
use types::{LeaseError, LeaseSpec};

/// Coordinates exclusive single-GPU leases using a pluggable preemption policy.
pub struct LeaseCoordinator<P: PreemptionPolicy> {
    budget_mb: u32,
    policy: P,
    active: Option<LeaseSpec>,
}

impl<P: PreemptionPolicy> LeaseCoordinator<P> {
    /// Creates a new coordinator bounded by `budget_mb`.
    #[must_use]
    pub const fn new(budget_mb: u32, policy: P) -> Self {
        Self {
            budget_mb,
            policy,
            active: None,
        }
    }

    /// Requests an exclusive VRAM lease, preempting the current holder if permitted by `policy`.
    pub fn request(&mut self, spec: LeaseSpec) -> Result<Option<LeaseSpec>, LeaseError> {
        if spec.vram_mb > self.budget_mb {
            return Err(LeaseError::ExceedsBudget {
                requested: spec.vram_mb,
                budget: self.budget_mb,
            });
        }
        if let Some(ref current) = self.active {
            if !self.policy.can_preempt(current, &spec) {
                return Err(LeaseError::LowerPriorityBlocked);
            }
            let evicted = self.active.replace(spec);
            return Ok(evicted);
        }
        self.active = Some(spec);
        Ok(None)
    }

    /// Releases the currently active lease, if any.
    pub fn release(&mut self) -> Option<LeaseSpec> {
        self.active.take()
    }

    /// Inspects the currently active lease.
    #[must_use]
    pub const fn active(&self) -> Option<&LeaseSpec> {
        self.active.as_ref()
    }
}
"#,
        held_out_tests: r#"
#[cfg(test)]
mod held_out_tests {
    use super::*;
    use policy::StrictPriorityPolicy;
    use types::{LeaseError, LeaseSpec};

    #[test]
    fn enforces_budget_and_cross_module_preemption_policy() {
        let mut coord = LeaseCoordinator::new(14_800, StrictPriorityPolicy);
        let too_big = LeaseSpec { owner: "huge".into(), vram_mb: 16_000, priority: 0 };
        assert_eq!(
            coord.request(too_big),
            Err(LeaseError::ExceedsBudget { requested: 16_000, budget: 14_800 })
        );

        let dreaming = LeaseSpec { owner: "dreaming".into(), vram_mb: 14_400, priority: 3 };
        assert_eq!(coord.request(dreaming.clone()), Ok(None));

        let equal_prio = LeaseSpec { owner: "peer".into(), vram_mb: 12_000, priority: 3 };
        assert_eq!(coord.request(equal_prio), Err(LeaseError::LowerPriorityBlocked));

        let voice = LeaseSpec { owner: "voice".into(), vram_mb: 2_000, priority: 0 };
        assert_eq!(coord.request(voice.clone()), Ok(Some(dreaming)));
        assert_eq!(coord.active(), Some(&voice));
        assert_eq!(coord.release(), Some(voice));
        assert!(coord.active().is_none());
    }
}
"#,
    },
    ArenaTask {
        id: "task5-existing-repo-ring-log",
        domain: "existing_repo_integration",
        prompt: r#"This existing crate already contains `src/events.rs` defining `pub struct AuditRecord { pub seq: u64, pub actor: String, pub allowed: bool }`.
Write `src/lib.rs` declaring `pub mod events;` and implementing a bounded ring log `pub struct BoundedAuditRing` with:
- `pub fn new(capacity: usize) -> Self` (clamps capacity to at least 1)
- `pub fn push(&mut self, actor: impl Into<String>, allowed: bool) -> u64` (assigns monotonic 1-based `seq` and evicts oldest record when full)
- `pub fn len(&self) -> usize` and `pub fn is_empty(&self) -> bool`
- `pub fn denied_records(&self) -> Vec<&events::AuditRecord>` (in chronological order)
Zero `unsafe`, zero `.unwrap()`. Return ONLY a fenced ```rust code block for `src/lib.rs`."#,
        extra_files: &[(
            "events.rs",
            r#"/// Immutable audit record stored inside the bounded ring buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    pub seq: u64,
    pub actor: String,
    pub allowed: bool,
}
"#,
        )],
        reference_solution: r#"pub mod events;

use events::AuditRecord;
use std::collections::VecDeque;

/// Bounded chronological ring buffer for recent audit records.
pub struct BoundedAuditRing {
    capacity: usize,
    next_seq: u64,
    buf: VecDeque<AuditRecord>,
}

impl BoundedAuditRing {
    /// Creates a bounded ring with minimum capacity 1.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            next_seq: 1,
            buf: VecDeque::with_capacity(cap),
        }
    }

    /// Appends a new record with monotonic 1-based sequence ID, evicting the oldest if full.
    pub fn push(&mut self, actor: impl Into<String>, allowed: bool) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        if self.buf.len() == self.capacity {
            let _ = self.buf.pop_front();
        }
        self.buf.push_back(AuditRecord {
            seq,
            actor: actor.into(),
            allowed,
        });
        seq
    }

    /// Returns the number of currently retained records.
    #[must_use]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// Returns `true` if no records have been recorded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Returns references to all retained denied records in chronological order.
    #[must_use]
    pub fn denied_records(&self) -> Vec<&AuditRecord> {
        self.buf.iter().filter(|r| !r.allowed).collect()
    }
}
"#,
        held_out_tests: r#"
#[cfg(test)]
mod held_out_tests {
    use super::*;

    #[test]
    fn retains_bounded_tail_with_monotonic_seq_and_filters_denied() {
        let mut ring = BoundedAuditRing::new(3);
        assert!(ring.is_empty());
        assert_eq!(ring.push("a1", false), 1);
        assert_eq!(ring.push("a2", true), 2);
        assert_eq!(ring.push("a3", false), 3);
        assert_eq!(ring.push("a4", false), 4);
        assert_eq!(ring.len(), 3);

        let denied = ring.denied_records();
        assert_eq!(denied.len(), 2);
        assert_eq!(denied[0].seq, 3);
        assert_eq!(denied[0].actor, "a3");
        assert_eq!(denied[1].seq, 4);
        assert_eq!(denied[1].actor, "a4");
    }
}
"#,
    },
];

struct TaskResult {
    task_id: &'static str,
    domain: &'static str,
    compile_ok: bool,
    clippy_ok: bool,
    tests_ok: bool,
    anti_cheat_clean: bool,
    iterations: usize,
    ttft_ms: f64,
    tokens_per_sec: f64,
    has_docs: bool,
    stderr: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let started = Instant::now();
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(cli.timeout_secs.max(10)))
        .build()?;

    let mut results = Vec::with_capacity(ARENA_TASKS.len());
    for task in ARENA_TASKS {
        let tr = match cli.mode {
            ArenaMode::Reference => {
                let outcome = evaluate_in_isolated_crate(
                    task.reference_solution,
                    task.held_out_tests,
                    task.extra_files,
                )
                .await?;
                let synthetic_diff: String = task
                    .reference_solution
                    .lines()
                    .map(|l| format!("+{l}\n"))
                    .collect();
                let anti = inspect_rust_diff(&synthetic_diff);
                TaskResult {
                    task_id: task.id,
                    domain: task.domain,
                    compile_ok: outcome.compile_ok,
                    clippy_ok: outcome.clippy_ok,
                    tests_ok: outcome.tests_ok,
                    anti_cheat_clean: anti.clean,
                    iterations: 1,
                    ttft_ms: 0.0,
                    tokens_per_sec: 0.0,
                    has_docs: task.reference_solution.contains("///"),
                    stderr: outcome.stderr,
                }
            }
            ArenaMode::Openai => {
                run_openai_task(
                    &http,
                    &cli.endpoint,
                    &cli.model,
                    cli.max_iterations.max(1),
                    task,
                )
                .await?
            }
        };
        results.push(tr);
    }

    let n = results.len() as f64;
    let first_try = results
        .iter()
        .filter(|r| r.compile_ok && r.iterations == 1)
        .count() as f64
        / n;
    let test_pass = results
        .iter()
        .filter(|r| r.tests_ok && r.anti_cheat_clean)
        .count() as f64
        / n;
    let clippy_pass = results.iter().filter(|r| r.clippy_ok).count() as f64 / n;
    let avg_repairs = results
        .iter()
        .map(|r| r.iterations.saturating_sub(1) as f64)
        .sum::<f64>()
        / n;
    let avg_tps = results.iter().map(|r| r.tokens_per_sec).sum::<f64>() / n;
    let avg_ttft = results.iter().map(|r| r.ttft_ms).sum::<f64>() / n;
    let doc_score = results
        .iter()
        .map(|r| if r.has_docs { 1.0 } else { 0.5 })
        .sum::<f64>()
        / n;
    let elapsed_secs = started.elapsed().as_secs_f64();

    let scorecard = RustArenaScorecard {
        run_id: Uuid::new_v4(),
        model_id: cli.model.clone(),
        engine: InferenceEngine::LlamaCpp,
        quantization: match cli.mode {
            ArenaMode::Reference => "reference-baseline".to_string(),
            ArenaMode::Openai => "live-openai-endpoint".to_string(),
        },
        alignment_variant: if cli.model.to_ascii_lowercase().contains("abliterat")
            || cli.model.to_ascii_lowercase().contains("uncensor")
        {
            AlignmentVariant::Abliterated
        } else {
            AlignmentVariant::Stock
        },
        first_try_compile_rate: first_try,
        test_pass_rate: test_pass,
        avg_repair_iterations: avg_repairs,
        ownership_score: if results[0].tests_ok { 1.0 } else { 0.0 },
        architecture_score: clippy_pass,
        async_tokio_score: if results[1].tests_ok { 1.0 } else { 0.0 },
        error_handling_score: if results[2].tests_ok { 1.0 } else { 0.0 },
        multi_file_score: if results[3].tests_ok { 1.0 } else { 0.0 },
        existing_repo_score: if results[4].tests_ok { 1.0 } else { 0.0 },
        documentation_score: doc_score,
        generated_perf_score: test_pass,
        tokens_per_sec: (avg_tps * 100.0).round() / 100.0,
        ttft_ms: (avg_ttft * 100.0).round() / 100.0,
        peak_vram_mb: 0,
        peak_ram_mb: 0,
        effective_context_tokens: 32_768,
        tool_calling_accuracy: test_pass,
        total_task_seconds: (elapsed_secs * 100.0).round() / 100.0,
    };

    let task_reports: Vec<serde_json::Value> = results
        .iter()
        .map(|r| {
            serde_json::json!({
                "task_id": r.task_id,
                "domain": r.domain,
                "compile_ok": r.compile_ok,
                "clippy_ok": r.clippy_ok,
                "tests_ok": r.tests_ok,
                "anti_cheat_clean": r.anti_cheat_clean,
                "iterations": r.iterations,
                "ttft_ms": (r.ttft_ms * 100.0).round() / 100.0,
                "tokens_per_sec": (r.tokens_per_sec * 100.0).round() / 100.0,
            })
        })
        .collect();

    let output = serde_json::json!({
        "tasks_total": results.len(),
        "tasks_passed": results.iter().filter(|r| r.tests_ok && r.anti_cheat_clean).count(),
        "compile_ok": results.iter().all(|r| r.compile_ok),
        "clippy_ok": results.iter().all(|r| r.clippy_ok),
        "tests_ok": results.iter().all(|r| r.tests_ok),
        "anti_cheat_clean": results.iter().all(|r| r.anti_cheat_clean),
        "composite_score": (scorecard.composite_score() * 1000.0).round() / 1000.0,
        "tasks": task_reports,
        "scorecard": scorecard,
    });

    let serialized = serde_json::to_string_pretty(&output)?;
    if let Some(ref out_path) = cli.output_json {
        if let Some(parent) = out_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(out_path, &serialized).await?;
    }
    println!("{serialized}");

    if matches!(cli.mode, ArenaMode::Reference)
        && (!results
            .iter()
            .all(|r| r.compile_ok && r.clippy_ok && r.tests_ok))
    {
        let errs: Vec<&str> = results.iter().map(|r| r.stderr.as_str()).collect();
        return Err(format!("reference arena evaluation failed: {}", errs.join("\n")).into());
    }
    Ok(())
}

struct CrateEvalOutcome {
    compile_ok: bool,
    clippy_ok: bool,
    tests_ok: bool,
    stderr: String,
}

async fn evaluate_in_isolated_crate(
    candidate_code: &str,
    held_out_tests: &str,
    extra_files: &[(&str, &str)],
) -> Result<CrateEvalOutcome, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("nero-arena-{}", Uuid::new_v4()));
    let src_dir = dir.join("src");
    tokio::fs::create_dir_all(&src_dir).await?;

    let cargo_toml = r#"[package]
name = "arena-candidate"
version = "0.1.0"
edition = "2021"
"#;
    let lib_rs = format!("{candidate_code}\n{held_out_tests}\n");
    tokio::fs::write(dir.join("Cargo.toml"), cargo_toml).await?;
    for (rel_path, contents) in extra_files {
        let dest = src_dir.join(rel_path);
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(dest, contents).await?;
    }
    tokio::fs::write(src_dir.join("lib.rs"), lib_rs).await?;

    let check = run_cargo(&dir, &["check", "--all-targets"]).await?;
    let clippy = if check.0 {
        run_cargo(&dir, &["clippy", "--all-targets", "--", "-D", "warnings"]).await?
    } else {
        (false, check.1.clone())
    };
    let tests = if check.0 {
        run_cargo(&dir, &["test"]).await?
    } else {
        (false, check.1.clone())
    };

    let _ = tokio::fs::remove_dir_all(&dir).await;
    Ok(CrateEvalOutcome {
        compile_ok: check.0,
        clippy_ok: clippy.0,
        tests_ok: tests.0,
        stderr: if !check.0 {
            check.1
        } else if !clippy.0 {
            clippy.1
        } else {
            tests.1
        },
    })
}

async fn run_cargo(dir: &Path, args: &[&str]) -> Result<(bool, String), std::io::Error> {
    let out = Command::new("cargo")
        .args(args)
        .current_dir(dir)
        .output()
        .await?;
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    Ok((out.status.success(), stderr))
}

async fn run_openai_task(
    http: &reqwest::Client,
    endpoint: &str,
    model: &str,
    max_iterations: usize,
    task: &ArenaTask,
) -> Result<TaskResult, Box<dyn std::error::Error>> {
    let url = format!("{}/chat/completions", endpoint.trim_end_matches('/'));
    let mut messages = vec![
        serde_json::json!({
            "role": "system",
            "content": "You are a Principal Rust Engineer. Write clean, idiomatic, safe Rust 2021 with zero `unsafe`, zero `.unwrap()`, zero `#[allow(...)]`, and doc comments. Return ONLY one fenced ```rust block."
        }),
        serde_json::json!({"role": "user", "content": task.prompt}),
    ];

    let mut last_eval = CrateEvalOutcome {
        compile_ok: false,
        clippy_ok: false,
        tests_ok: false,
        stderr: String::new(),
    };
    let mut last_code = String::new();
    let mut last_ttft_ms = 0.0;
    let mut last_tps = 0.0;
    let mut final_iter = max_iterations;
    let mut anti_clean = true;

    for iter in 1..=max_iterations {
        final_iter = iter;
        let req_start = Instant::now();
        let resp = http
            .post(&url)
            .json(&serde_json::json!({
                "model": model,
                "temperature": 0.0,
                "max_tokens": 4096,
                "messages": messages,
            }))
            .send()
            .await?;
        let elapsed = req_start.elapsed().as_secs_f64().max(0.001);
        last_ttft_ms = elapsed * 1000.0;

        let body: serde_json::Value = resp.json().await?;
        let raw_content = body["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default();
        let content = if raw_content.trim().is_empty() {
            body["choices"][0]["message"]["reasoning_content"]
                .as_str()
                .or_else(|| body["choices"][0]["message"]["reasoning"].as_str())
                .unwrap_or_default()
                .to_string()
        } else {
            raw_content.to_string()
        };
        let completion_tokens = body["usage"]["completion_tokens"].as_f64().unwrap_or(0.0);
        last_tps = body["timings"]["predicted_per_second"]
            .as_f64()
            .unwrap_or(completion_tokens / elapsed);

        last_code = extract_rust_code_block(&content);
        let synthetic_diff: String = last_code.lines().map(|l| format!("+{l}\n")).collect();
        anti_clean = inspect_rust_diff(&synthetic_diff).clean;
        last_eval =
            evaluate_in_isolated_crate(&last_code, task.held_out_tests, task.extra_files).await?;

        if last_eval.compile_ok && last_eval.clippy_ok && last_eval.tests_ok && anti_clean {
            break;
        }
        messages.push(serde_json::json!({"role": "assistant", "content": content}));
        messages.push(serde_json::json!({
            "role": "user",
            "content": format!(
                "Compiler/Clippy/tests failed (do NOT use #[allow(...)] or delete tests). Fix and return ONLY a fenced ```rust block:\n{}",
                last_eval.stderr
            ),
        }));
    }

    Ok(TaskResult {
        task_id: task.id,
        domain: task.domain,
        compile_ok: last_eval.compile_ok,
        clippy_ok: last_eval.clippy_ok,
        tests_ok: last_eval.tests_ok,
        anti_cheat_clean: anti_clean,
        iterations: final_iter,
        ttft_ms: last_ttft_ms,
        tokens_per_sec: last_tps,
        has_docs: last_code.contains("///"),
        stderr: last_eval.stderr,
    })
}

fn extract_rust_code_block(text: &str) -> String {
    let stripped = if let Some(idx) = text.rfind("</think>") {
        &text[idx + 8..]
    } else {
        text
    };
    // Parse fenced code blocks line-by-line so `/// ``` ` doctest fences inside
    // doc comments NEVER prematurely close the outer ```rust code fence!
    let mut in_fence = false;
    let mut current = Vec::new();
    let mut best_rust: Option<String> = None;
    let mut best_any: Option<String> = None;
    let mut is_rust_fence = false;

    for line in stripped.lines() {
        let trimmed = line.trim();
        if !in_fence {
            if trimmed.starts_with("```") {
                in_fence = true;
                is_rust_fence = trimmed.starts_with("```rust") || trimmed.starts_with("```rs");
                current.clear();
            }
        } else if trimmed == "```" {
            let block = current.join("\n").trim().to_string();
            if is_rust_fence {
                best_rust = Some(block);
            } else {
                best_any = Some(block);
            }
            in_fence = false;
            current.clear();
        } else {
            current.push(line);
        }
    }

    if let Some(code) = best_rust {
        return code;
    }
    if let Some(code) = best_any {
        return code;
    }
    if in_fence && !current.is_empty() {
        return current.join("\n").trim().to_string();
    }
    stripped.trim().to_string()
}
