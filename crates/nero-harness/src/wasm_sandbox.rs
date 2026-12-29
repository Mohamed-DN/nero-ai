//! Pure-Rust Deterministic Fuel-Metered WebAssembly Sandbox (`wasmi 2.0` — ADR-0025 Live Implementation).
//!
//! Closes the ADR-0025 "spec-only Wasm sandbox" gap with real, verifiable execution:
//! - **Zero host capabilities:** Empty `Linker` — zero filesystem, zero network, zero env, zero clock imports.
//! - **Deterministic fuel metering:** `Config::consume_fuel(true)` kills infinite loops (`OutOfFuel`) in < 1 ms.
//! - **Hard memory cap:** `StoreLimitsBuilder` bounds linear memory to <= 1 MiB (blocks memory bombs).
//! - **Cryptographic SHA-256 verification:** Optional `expected_sha256` pin checked over canonical Wasm bytes
//!   BEFORE compilation or instantiation.
//! - **Pure & stateless:** Zero persistence side effects; safe across `Standard`, `Ghost`, and `Blackbox`.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Instant;
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, Val, ValType};

const MAX_FUEL_LIMIT: u64 = 500_000;
const DEFAULT_FUEL_LIMIT: u64 = 50_000;
const MAX_MEMORY_BYTES: usize = 1024 * 1024; // 1 MiB hard cap
const MAX_MODULE_BYTES: usize = 256 * 1024; // 256 KiB binary ceiling

/// Request to execute a pure deterministic WebAssembly module inside NERO's fuel-metered sandbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WasmExecRequest {
    /// WebAssembly Text Format (WAT) module source (e.g. `(module (func (export "add") ...))`).
    #[serde(default)]
    pub wat: Option<String>,
    /// Optional hex-encoded binary `.wasm` module (alternative to `wat`).
    #[serde(default)]
    pub wasm_hex: Option<String>,
    /// Name of the exported function to invoke (default: `"run"`).
    #[serde(default = "default_wasm_fn")]
    pub function: String,
    /// Integer arguments mapped automatically to the exported function's `i32` / `i64` parameter types.
    #[serde(default)]
    pub args: Vec<i64>,
    /// Deterministic instruction fuel ceiling (clamped to `1..=500_000`).
    #[serde(default = "default_fuel")]
    pub fuel_limit: u64,
    /// Linear memory byte ceiling (clamped to `65_536..=1_048_576`).
    #[serde(default = "default_mem_bytes")]
    pub max_memory_bytes: usize,
    /// Optional SHA-256 hex digest pin verified against canonical Wasm bytes before execution.
    #[serde(default)]
    pub expected_sha256: Option<String>,
}

fn default_wasm_fn() -> String {
    "run".to_string()
}
const fn default_fuel() -> u64 {
    DEFAULT_FUEL_LIMIT
}
const fn default_mem_bytes() -> usize {
    MAX_MEMORY_BYTES
}

/// Deterministic audit-ready result returned by the WebAssembly sandbox.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WasmExecResult {
    pub ok: bool,
    pub module_sha256: String,
    pub function: String,
    pub results: Vec<serde_json::Value>,
    pub fuel_limit: u64,
    pub fuel_consumed: u64,
    pub fuel_remaining: u64,
    pub trapped_out_of_fuel: bool,
    pub duration_us: u64,
    pub error: Option<String>,
}

struct SandboxState {
    limits: StoreLimits,
}

/// Compiles and runs an untrusted Wasm/WAT module inside a zero-capability, fuel-metered `wasmi` store.
#[must_use]
pub fn execute_wasm_sandbox(req: &WasmExecRequest) -> WasmExecResult {
    let started = Instant::now();
    let fuel_limit = req.fuel_limit.clamp(1, MAX_FUEL_LIMIT);
    let max_mem = req.max_memory_bytes.clamp(65_536, MAX_MEMORY_BYTES);

    let fail = |sha: String, msg: String, oof: bool, consumed: u64| WasmExecResult {
        ok: false,
        module_sha256: sha,
        function: req.function.clone(),
        results: Vec::new(),
        fuel_limit,
        fuel_consumed: consumed,
        fuel_remaining: fuel_limit.saturating_sub(consumed),
        trapped_out_of_fuel: oof,
        duration_us: started.elapsed().as_micros() as u64,
        error: Some(msg),
    };

    // 1. Decode WAT or hex-encoded Wasm into canonical binary bytes
    let wasm_bytes = if let Some(ref wat_src) = req.wat {
        match wat::parse_str(wat_src) {
            Ok(b) => b,
            Err(e) => return fail(String::new(), format!("wat_parse_error: {e}"), false, 0),
        }
    } else if let Some(ref hex_src) = req.wasm_hex {
        match hex::decode(hex_src.trim()) {
            Ok(b) => b,
            Err(e) => {
                return fail(
                    String::new(),
                    format!("wasm_hex_decode_error: {e}"),
                    false,
                    0,
                )
            }
        }
    } else {
        return fail(
            String::new(),
            "missing_module: provide either 'wat' or 'wasm_hex'".to_string(),
            false,
            0,
        );
    };

    if wasm_bytes.len() > MAX_MODULE_BYTES {
        return fail(
            String::new(),
            format!(
                "module_too_large: {} bytes exceeds {MAX_MODULE_BYTES} limit",
                wasm_bytes.len()
            ),
            false,
            0,
        );
    }

    // 2. Compute canonical SHA-256 & enforce optional cryptographic pin BEFORE instantiation
    let mut hasher = Sha256::new();
    hasher.update(&wasm_bytes);
    let module_sha256 = hex::encode(hasher.finalize());
    if let Some(ref expected) = req.expected_sha256 {
        let exp_norm = expected.trim().to_ascii_lowercase();
        if !exp_norm.is_empty() && exp_norm != module_sha256 {
            return fail(
                module_sha256,
                format!("sha256_pin_mismatch: expected {exp_norm}"),
                false,
                0,
            );
        }
    }

    // 3. Configure deterministic fuel-metered `wasmi` engine (zero JIT, zero host imports)
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);

    let module = match Module::new(&engine, &wasm_bytes) {
        Ok(m) => m,
        Err(e) => {
            return fail(module_sha256, format!("wasm_compile_error: {e}"), false, 0);
        }
    };

    let limits = StoreLimitsBuilder::new()
        .memory_size(max_mem)
        .memories(1)
        .tables(1)
        .instances(1)
        .trap_on_grow_failure(true)
        .build();
    let mut store = Store::new(&engine, SandboxState { limits });
    store.limiter(|state| &mut state.limits);
    if let Err(e) = store.set_fuel(fuel_limit) {
        return fail(module_sha256, format!("set_fuel_error: {e}"), false, 0);
    }

    // Empty linker => ZERO host capabilities (no FS, no network, no WASI syscalls!)
    let linker = <Linker<SandboxState>>::new(&engine);
    let instance = match linker.instantiate_and_start(&mut store, &module) {
        Ok(inst) => inst,
        Err(e) => {
            let rem = store.get_fuel().unwrap_or(0);
            return fail(
                module_sha256,
                format!("wasm_instantiate_blocked: {e}"),
                e.to_string().to_ascii_lowercase().contains("fuel"),
                fuel_limit.saturating_sub(rem),
            );
        }
    };

    let Some(func) = instance.get_func(&store, &req.function) else {
        let rem = store.get_fuel().unwrap_or(0);
        return fail(
            module_sha256,
            format!("export_not_found: function '{}'", req.function),
            false,
            fuel_limit.saturating_sub(rem),
        );
    };

    // 4. Map integer arguments safely to exported signature (supports 0..=8 params)
    let fty = func.ty(&store);
    if fty.params().len() != req.args.len() {
        let rem = store.get_fuel().unwrap_or(0);
        return fail(
            module_sha256,
            format!(
                "arity_mismatch: function '{}' expects {} args, got {}",
                req.function,
                fty.params().len(),
                req.args.len()
            ),
            false,
            fuel_limit.saturating_sub(rem),
        );
    }

    let mut params = Vec::with_capacity(req.args.len());
    for (val_ty, &arg) in fty.params().iter().zip(&req.args) {
        match val_ty {
            ValType::I32 => params.push(Val::I32(arg as i32)),
            ValType::I64 => params.push(Val::I64(arg)),
            other => {
                return fail(
                    module_sha256,
                    format!("unsupported_param_type: {other:?} (supported: i32, i64)"),
                    false,
                    0,
                );
            }
        }
    }

    let mut raw_results: Vec<Val> = fty
        .results()
        .iter()
        .map(|ty| match ty {
            ValType::I32 => Val::I32(0),
            ValType::I64 => Val::I64(0),
            ValType::F32 => Val::F32(0.0f32.into()),
            ValType::F64 => Val::F64(0.0f64.into()),
            _ => Val::I32(0),
        })
        .collect();

    // 5. Execute inside fuel-metered sandbox
    if let Err(e) = func.call(&mut store, &params, &mut raw_results) {
        let rem = store.get_fuel().unwrap_or(0);
        let msg = e.to_string();
        let is_oof = msg.to_ascii_lowercase().contains("fuel") || rem == 0;
        return fail(
            module_sha256,
            if is_oof {
                format!("out_of_fuel_trap: terminated runaway guest after {fuel_limit} fuel units")
            } else {
                format!("wasm_runtime_trap: {msg}")
            },
            is_oof,
            fuel_limit.saturating_sub(rem),
        );
    }

    let remaining = store.get_fuel().unwrap_or(0);
    let consumed = fuel_limit.saturating_sub(remaining);
    let json_results = raw_results
        .into_iter()
        .map(|v| match v {
            Val::I32(n) => serde_json::json!(n),
            Val::I64(n) => serde_json::json!(n),
            Val::F32(n) => serde_json::json!(f32::from(n)),
            Val::F64(n) => serde_json::json!(f64::from(n)),
            other => serde_json::json!(format!("{other:?}")),
        })
        .collect();

    WasmExecResult {
        ok: true,
        module_sha256,
        function: req.function.clone(),
        results: json_results,
        fuel_limit,
        fuel_consumed: consumed,
        fuel_remaining: remaining,
        trapped_out_of_fuel: false,
        duration_us: started.elapsed().as_micros() as u64,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasm_sandbox_executes_pure_wat_and_verifies_sha256_pin() {
        let wat = r#"(module (func (export "add") (param i64 i64) (result i64) local.get 0 local.get 1 i64.add))"#;
        let res = execute_wasm_sandbox(&WasmExecRequest {
            wat: Some(wat.to_string()),
            wasm_hex: None,
            function: "add".to_string(),
            args: vec![19, 23],
            fuel_limit: 10_000,
            max_memory_bytes: 65_536,
            expected_sha256: None,
        });
        assert!(res.ok, "expected ok: {:?}", res.error);
        assert_eq!(res.results, vec![serde_json::json!(42)]);
        assert!(res.fuel_consumed > 0);
        assert!(!res.trapped_out_of_fuel);

        // Tampered SHA-256 pin MUST be rejected before instantiation
        let bad_pin = execute_wasm_sandbox(&WasmExecRequest {
            wat: Some(wat.to_string()),
            wasm_hex: None,
            function: "add".to_string(),
            args: vec![1, 2],
            fuel_limit: 10_000,
            max_memory_bytes: 65_536,
            expected_sha256: Some("0000deadbeef".to_string()),
        });
        assert!(!bad_pin.ok);
        assert!(bad_pin
            .error
            .unwrap_or_default()
            .contains("sha256_pin_mismatch"));
    }

    #[test]
    fn wasm_sandbox_kills_infinite_loop_via_fuel_and_blocks_memory_bomb_and_host_imports() {
        let loop_wat = r#"(module (func (export "spin") (loop br 0)))"#;
        let oof = execute_wasm_sandbox(&WasmExecRequest {
            wat: Some(loop_wat.to_string()),
            wasm_hex: None,
            function: "spin".to_string(),
            args: vec![],
            fuel_limit: 5_000,
            max_memory_bytes: 65_536,
            expected_sha256: None,
        });
        assert!(!oof.ok);
        assert!(oof.trapped_out_of_fuel);
        assert_eq!(oof.fuel_remaining, 0);

        // Memory bomb trying to allocate 200 pages (12.8 MiB) must be blocked by 64 KiB StoreLimits
        let mem_bomb =
            r#"(module (memory 1) (func (export "bomb") (result i32) i32.const 200 memory.grow))"#;
        let mem_res = execute_wasm_sandbox(&WasmExecRequest {
            wat: Some(mem_bomb.to_string()),
            wasm_hex: None,
            function: "bomb".to_string(),
            args: vec![],
            fuel_limit: 10_000,
            max_memory_bytes: 65_536,
            expected_sha256: None,
        });
        assert!(!mem_res.ok);

        // Host capability import attempt must be rejected by empty zero-capability Linker
        let host_import = r#"(module (import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32))) (func (export "run")))"#;
        let imp_res = execute_wasm_sandbox(&WasmExecRequest {
            wat: Some(host_import.to_string()),
            wasm_hex: None,
            function: "run".to_string(),
            args: vec![],
            fuel_limit: 10_000,
            max_memory_bytes: 65_536,
            expected_sha256: None,
        });
        assert!(!imp_res.ok);
        assert!(imp_res
            .error
            .unwrap_or_default()
            .contains("wasm_instantiate_blocked"));
    }
}
