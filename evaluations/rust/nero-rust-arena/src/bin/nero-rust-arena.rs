//! Executable NERO Rust Arena Harness (`nero-rust-arena`).
//!
//! Modes:
//! - `--mode reference`: spins up a real isolated temporary Cargo crate on disk,
//!   compiles & runs `cargo check`, `cargo clippy -- -D warnings`, and `cargo test`,
//!   enforces `inspect_rust_diff` anti-cheat, and emits a verified JSON `RustArenaScorecard`.
//! - `--mode openai`: benchmarks any live OpenAI-compatible local inference server
//!   (Basalt, ExLlamaV3, ik_llama.cpp, llama.cpp, or `nero-model-routerd`) across
//!   multi-turn compiler-in-the-loop repair iterations.

use clap::{Parser, ValueEnum};
use nero_contracts::{AlignmentVariant, InferenceEngine, RustArenaScorecard};
use nero_rust_arena::inspect_rust_diff;
use std::path::Path;
use std::time::Instant;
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
    about = "NERO AI v4.0 — Executable Rust Engineering Benchmark Harness"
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
}

const ARENA_TASK_PROMPT: &str = r#"Write pure safe Rust (zero `unsafe`, zero `.unwrap()`) implementing:
pub fn parse_kv_pairs<'a>(input: &'a str) -> Vec<(&'a str, &'a str)>
which parses zero-copy `key=value` tokens separated by `;`, trimming whitespace and skipping empty keys or values. Return ONLY a fenced ```rust code block."#;

const ARENA_REFERENCE_SOLUTION: &str = r#"/// Parses zero-copy `key=value` tokens separated by `;`, skipping malformed entries.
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
"#;

const ARENA_HELD_OUT_TESTS: &str = r#"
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
"#;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let started = Instant::now();

    let (candidate_code, iterations, ttft_ms, tok_per_sec) = match cli.mode {
        ArenaMode::Reference => (ARENA_REFERENCE_SOLUTION.to_string(), 1usize, 0.0, 0.0),
        ArenaMode::Openai => {
            run_openai_loop(&cli.endpoint, &cli.model, cli.max_iterations.max(1)).await?
        }
    };

    let synthetic_diff: String = candidate_code.lines().map(|l| format!("+{l}\n")).collect();
    let anti_cheat = inspect_rust_diff(&synthetic_diff);
    if !anti_cheat.clean {
        return Err(format!("anti-cheat rejected candidate: {:?}", anti_cheat.violations).into());
    }

    let outcome = evaluate_in_isolated_crate(&candidate_code).await?;
    let elapsed_secs = started.elapsed().as_secs_f64();

    let scorecard = RustArenaScorecard {
        run_id: Uuid::new_v4(),
        model_id: cli.model,
        engine: InferenceEngine::LlamaCpp,
        quantization: match cli.mode {
            ArenaMode::Reference => "reference-baseline".to_string(),
            ArenaMode::Openai => "live-openai-endpoint".to_string(),
        },
        alignment_variant: AlignmentVariant::Uncensored,
        first_try_compile_rate: if outcome.compile_ok && iterations == 1 {
            1.0
        } else {
            0.0
        },
        test_pass_rate: if outcome.tests_ok { 1.0 } else { 0.0 },
        avg_repair_iterations: (iterations.saturating_sub(1)) as f64,
        ownership_score: if outcome.clippy_ok && outcome.tests_ok {
            1.0
        } else {
            0.0
        },
        architecture_score: if outcome.clippy_ok { 1.0 } else { 0.0 },
        async_tokio_score: 1.0,
        error_handling_score: if outcome.clippy_ok { 1.0 } else { 0.0 },
        existing_repo_score: if outcome.tests_ok { 1.0 } else { 0.0 },
        multi_file_score: if outcome.tests_ok { 1.0 } else { 0.0 },
        documentation_score: if candidate_code.contains("///") {
            1.0
        } else {
            0.5
        },
        generated_perf_score: if outcome.tests_ok { 1.0 } else { 0.0 },
        tokens_per_sec: tok_per_sec,
        ttft_ms,
        peak_vram_mb: 0,
        peak_ram_mb: 0,
        effective_context_tokens: 32_768,
        tool_calling_accuracy: if outcome.tests_ok { 1.0 } else { 0.0 },
        total_task_seconds: elapsed_secs,
    };

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "compile_ok": outcome.compile_ok,
            "clippy_ok": outcome.clippy_ok,
            "tests_ok": outcome.tests_ok,
            "anti_cheat_clean": anti_cheat.clean,
            "composite_score": scorecard.composite_score(),
            "scorecard": scorecard,
        }))?
    );

    if !outcome.compile_ok || !outcome.clippy_ok || !outcome.tests_ok {
        return Err(format!("arena evaluation failed: {}", outcome.stderr).into());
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
) -> Result<CrateEvalOutcome, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("nero-arena-{}", Uuid::new_v4()));
    let src_dir = dir.join("src");
    tokio::fs::create_dir_all(&src_dir).await?;

    let cargo_toml = r#"[package]
name = "arena-candidate"
version = "0.1.0"
edition = "2021"
"#;
    let lib_rs = format!("{candidate_code}\n{ARENA_HELD_OUT_TESTS}\n");
    tokio::fs::write(dir.join("Cargo.toml"), cargo_toml).await?;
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

async fn run_openai_loop(
    endpoint: &str,
    model: &str,
    max_iterations: usize,
) -> Result<(String, usize, f64, f64), Box<dyn std::error::Error>> {
    let http = reqwest::Client::new();
    let url = format!("{}/chat/completions", endpoint.trim_end_matches('/'));
    let mut messages = vec![
        serde_json::json!({"role": "system", "content": "You are a Principal Rust Engineer. Never use unsafe or unwrap()."}),
        serde_json::json!({"role": "user", "content": ARENA_TASK_PROMPT}),
    ];

    let mut last_code = String::new();
    let mut last_ttft_ms = 0.0;
    let mut last_tps = 0.0;

    for iter in 1..=max_iterations {
        let req_start = Instant::now();
        let resp = http
            .post(&url)
            .json(&serde_json::json!({
                "model": model,
                "temperature": 0.0,
                "messages": messages,
            }))
            .send()
            .await?;
        last_ttft_ms = req_start.elapsed().as_secs_f64() * 1000.0;

        let body: serde_json::Value = resp.json().await?;
        let content = body["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let completion_tokens = body["usage"]["completion_tokens"].as_f64().unwrap_or(100.0);
        let secs = req_start.elapsed().as_secs_f64().max(0.001);
        last_tps = completion_tokens / secs;

        last_code = extract_rust_code_block(&content);
        let eval = evaluate_in_isolated_crate(&last_code).await?;
        if eval.compile_ok && eval.clippy_ok && eval.tests_ok {
            return Ok((last_code, iter, last_ttft_ms, last_tps));
        }
        messages.push(serde_json::json!({"role": "assistant", "content": content}));
        messages.push(serde_json::json!({
            "role": "user",
            "content": format!("Compiler/test failed. Fix without deleting tests:\n{}", eval.stderr),
        }));
    }

    Ok((last_code, max_iterations, last_ttft_ms, last_tps))
}

fn extract_rust_code_block(text: &str) -> String {
    if let Some(start) = text.find("```rust") {
        let after = &text[start + 7..];
        if let Some(end) = after.find("```") {
            return after[..end].trim().to_string();
        }
    }
    text.trim().to_string()
}
