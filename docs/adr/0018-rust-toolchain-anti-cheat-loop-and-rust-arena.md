# ADR-0018: Autonomous Rust Development Loop, Anti-Cheat Enforcement & NERO Rust Arena

- **Status:** Accepted (New in v3)
- **Date:** 2026-12-25

## Context
Strong Python coding scores do not guarantee strong Rust engineering (borrow checking, lifetimes, trait bounds, async `Send + 'static`, `unsafe`/FFI). Furthermore, autonomous coding agents occasionally attempt to "pass" verification by deleting failing tests or suppressing Clippy warnings.

## Decision
- Create a dedicated **`nero-rust-engineer`** agent backed by the full Rust toolchain (`rustc`, `cargo`, `rust-analyzer`, `rustfmt`, `clippy -D warnings`, `cargo-nextest`, `miri`, `proptest`, `loom`, `cargo-audit`, `cargo-deny`, `Criterion.rs`, `cargo-mutants`, `cargo-llvm-cov`, `cargo-fuzz`, `cargo-semver-checks`) and grounded `docs.rs`/`cargo doc` access.
- Enforce the 11-stage loop (`Understand → Research → Plan → Implement → Compile → Test → Diagnose → Fix → Benchmark → Review → Learn`) with an automated **Anti-Cheat Diff Verifier** that rejects test deletion, `#[ignore]` injection, or `#[allow(warnings)]`/`#[allow(clippy::...)]` suppression.
- Build **NERO Rust Arena (`evaluations/rust/`)** to benchmark exact deployed 16 GB quantizations (`Muse Glimmer 1.5 30B Unbound STQ/EXL3`, `Qwen4-35B-A3B Uncensored STQ`, `Qwen3.8-27B`, `Qwen3-Coder-Next`, `Devstral Small 2`, `gpt-oss-20b`) on real multi-file Rust engineering tasks rather than toy algorithms.

## Consequences
- **Pros:** Genuine, verifiable Rust engineering autonomy that improves NERO's own Rust infrastructure safely over time.
- **Cons:** Requires dedicated sandbox containers pre-baked with Rust toolchains and crate caches for fast compile loops.
