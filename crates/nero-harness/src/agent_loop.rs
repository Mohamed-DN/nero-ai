//! Pure-Rust Multi-Turn ReAct Agent Loop (`run_agent_turn` v0.9.0).
//!
//! Synthesizes the strongest 2026 harness techniques directly in pure Rust:
//! - **Nous Hermes (`prompt_builder.py` + `SOUL.md`):** 3-Tier Prompt Assembly
//!   (`Stable [KV-cacheable prefix]` -> `Skills Context` -> `Volatile Memory/Summary`).
//! - **DeepSeek Harness (`dsh` thinking-in-tool-use):** Preserves exact `reasoning_content`
//!   and `tool_calls` across every multi-turn tool round (even when `content == ""`) and
//!   forwards `reasoning_effort` (`none | low | medium | high`).
//! - **Parallel Read-Only Tool Fan-Out:** Executes independent read-only tools concurrently
//!   inside a round while serializing side-effecting write tools safely.
//! - **Best-of-Agent-Harnesses `runaway-guard`:** Detects consecutive duplicate `(tool, args)`
//!   calls and injects structured `is_error: true` recovery feedback instead of looping infinitely.
//! - **Zero-Trust `MemoryMode` Isolation:** Strict `Standard`, `SecretReadOnly` (Ghost),
//!   and `Detached` (Blackbox) enforcement end-to-end.

use crate::database_tools::{is_database_read, returns_outside_text};
use crate::hooks::HookEngine;
use crate::mcp_bridge::{dispatch_and_execute_tool, ToolDispatchRequest};
use crate::prompt_compiler::{CompiledPrompt, PromptCompiler};
use crate::skills_loader::SkillCatalog;
use crate::tools::ToolExecutor;
use nero_contracts::{AlignmentVariant, AutonomyLevel, MemoryAccess, MemoryChoice, MemoryMode};
use nero_memory::{MemoryTrust, PermanentMemoryEngine};
use nero_model_router::{ChatCompletionRequest, ModelRouter};
use nero_tool_gateway::ToolGateway;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use tokio::task::JoinSet;

/// Volatile client-provided chat turn (used in Ghost / Blackbox sessions without server persistence).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EphemeralTurn {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    /// The choice under which this turn was said. A client that keeps its own history states it,
    /// and a limited run drops every turn that does not carry its own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_area: Option<MemoryChoice>,
}

/// Trace record of every real tool call executed inside a single agent turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolTraceEntry {
    pub round: u8,
    pub parallel: bool,
    pub tool_name: String,
    pub arguments: serde_json::Value,
    pub allowed: bool,
    pub blocked_by: Option<String>,
    pub reason: String,
    pub duration_ms: u64,
    pub output_preview: String,
}

/// Inputs to `run_agent_turn`.
pub struct AgentTurnInput<'a> {
    pub run_id: &'a str,
    pub profile: &'a str,
    pub routed_agent: &'a str,
    pub message: &'a str,
    pub history: &'a [EphemeralTurn],
    pub compacted_summary: Option<&'a str>,
    pub access: MemoryAccess,
    pub enable_tools: bool,
    pub active_skills: &'a [String],
    pub reasoning_effort: Option<&'a str>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u32>,
    pub max_tool_rounds: u8,
    /// Cross-turn session taint inherited from earlier turns in the same session.
    pub initial_tainted: bool,
    pub version: &'a str,
}

/// Output produced by `run_agent_turn`.
pub struct AgentTurnOutput {
    pub reply: String,
    pub reasoning_content: Option<String>,
    pub prompt_tiers: CompiledPrompt,
    pub memory_citations: Vec<String>,
    pub tool_traces: Vec<ToolTraceEntry>,
    pub parallel_batches: u8,
    pub runaway_breaks: u8,
    /// True if untrusted external input entered this turn (or was inherited from prior turns).
    pub tainted: bool,
    pub raw_usage: serde_json::Value,
    pub timings_tps: Option<f64>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

#[derive(Debug, Clone)]
struct ParsedToolCall {
    id: String,
    name: String,
    arguments: serde_json::Value,
}

/// Executes an end-to-end grounded agent turn with 3-tier KV-cacheable prompts,
/// DeepSeek `reasoning_content` passthrough, parallel read-only tool fan-out,
/// runaway duplicate-call guard, and strict `MemoryMode` isolation.
#[allow(clippy::too_many_arguments)]
pub async fn run_agent_turn(
    input: AgentTurnInput<'_>,
    router: &Arc<ModelRouter>,
    hooks: &Arc<HookEngine>,
    gateway: &Arc<ToolGateway>,
    executor: &Arc<ToolExecutor>,
    memory: &Arc<PermanentMemoryEngine>,
    skills: &Arc<SkillCatalog>,
) -> Result<AgentTurnOutput, (axum::http::StatusCode, String)> {
    // 1. Memory recall strictly gated by MemoryMode
    let (citations, mem_context, memory_was_untrusted) = if input.access.mode.allows_memory_read() {
        let scopes = vec!["global".to_string(), "shared:agents".to_string()];
        let hits =
            memory.multi_hop_ppr_search(input.message, input.access.choice, &scopes, false, 4);
        let has_untrusted = hits
            .iter()
            .any(|h| matches!(h.item.trust, MemoryTrust::Untrusted));
        let cites: Vec<String> = hits.iter().map(|h| h.citation.clone()).collect();
        let ctx = if hits.is_empty() {
            String::new()
        } else {
            hits.iter()
                .map(|h| format!("- {} ({}): {}", h.item.subject, h.citation, h.item.content))
                .collect::<Vec<_>>()
                .join("\n")
        };
        (cites, ctx, has_untrusted)
    } else {
        (Vec::new(), String::new(), false)
    };

    // 2. Compile 3-Tier Prompt (Hermes Stable -> Context -> Volatile)
    let skill_ctx = skills.render_prompt_context(input.active_skills, input.access.choice);
    let compiled = PromptCompiler::compile(
        input.version,
        input.routed_agent,
        input.access.mode,
        &skill_ctx,
        &mem_context,
        input.compacted_summary,
    );

    let tools_payload = if input.enable_tools {
        Some(executor.openai_tool_definitions(input.access))
    } else {
        None
    };

    // 3. Build messages preserving optional `reasoning_content` for DeepSeek thinking-in-tool-use
    let mut messages =
        vec![serde_json::json!({ "role": "system", "content": compiled.system_prompt })];
    let history: Vec<&EphemeralTurn> = input
        .history
        .iter()
        .filter(|turn| {
            let said_under = turn.memory_area.unwrap_or_default();
            input.access.choice == MemoryChoice::All || said_under == input.access.choice
        })
        .collect();
    let skip_hist = history.len().saturating_sub(16);
    for turn in history.into_iter().skip(skip_hist) {
        let role = match turn.role.as_str() {
            "user" | "assistant" => turn.role.as_str(),
            _ => continue,
        };
        let mut msg = serde_json::json!({ "role": role, "content": turn.content });
        if role == "assistant" {
            if let Some(ref rc) = turn.reasoning_content {
                if !rc.trim().is_empty() {
                    if let Some(obj) = msg.as_object_mut() {
                        obj.insert(
                            "reasoning_content".to_string(),
                            serde_json::Value::String(rc.clone()),
                        );
                    }
                }
            }
        }
        messages.push(msg);
    }
    messages.push(serde_json::json!({ "role": "user", "content": input.message }));

    let mut tool_traces = Vec::new();
    let mut seen_signatures: HashSet<String> = HashSet::new();
    let mut total_prompt_tokens = 0u64;
    let mut total_completion_tokens = 0u64;
    let mut last_usage = serde_json::json!({});
    let mut last_tps: Option<f64> = None;
    let mut parallel_batches = 0u8;
    let mut runaway_breaks = 0u8;
    let mut read_private_data = !citations.is_empty();
    let mut tainted = input.initial_tainted || memory_was_untrusted;

    let max_rounds = if input.enable_tools {
        input.max_tool_rounds.clamp(1, 6)
    } else {
        1
    };

    let mut final_reply = String::new();
    let mut last_reasoning: Option<String> = None;

    for round in 0..max_rounds {
        let effort = input
            .reasoning_effort
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "auto")
            .map(ToString::to_string);

        let req = ChatCompletionRequest {
            model: input.profile.to_string(),
            messages: messages.clone(),
            temperature: input.temperature.or(Some(0.2)),
            max_tokens: input.max_tokens.or(Some(2048)),
            tools: tools_payload.clone(),
            tool_choice: tools_payload.as_ref().map(|_| serde_json::json!("auto")),
            reasoning_effort: effort,
            no_cache: !input.access.mode.allows_telemetry_persist(),
        };

        let raw = router.route_chat_completion(&req).await?;
        total_prompt_tokens += raw["usage"]["prompt_tokens"].as_u64().unwrap_or(0);
        total_completion_tokens += raw["usage"]["completion_tokens"].as_u64().unwrap_or(0);
        if let Some(u) = raw.get("usage") {
            last_usage = u.clone();
        }
        if let Some(tps) = raw["timings"]["predicted_per_second"].as_f64() {
            last_tps = Some(tps);
        }

        let msg_obj = &raw["choices"][0]["message"];
        let content_str = msg_obj["content"].as_str().unwrap_or_default();
        let reasoning_str = msg_obj["reasoning_content"]
            .as_str()
            .or_else(|| msg_obj["reasoning"].as_str())
            .unwrap_or_default();
        if !reasoning_str.trim().is_empty() {
            last_reasoning = Some(reasoning_str.to_string());
        }

        let calls = if input.enable_tools && round + 1 < max_rounds {
            extract_tool_calls(msg_obj, content_str)
        } else {
            Vec::new()
        };

        if calls.is_empty() {
            final_reply = if !content_str.trim().is_empty() {
                content_str.to_string()
            } else {
                reasoning_str.to_string()
            };
            break;
        }

        // DeepSeek Thinking-in-Tool-Use Rule:
        // Echo the FULL assistant message verbatim INCLUDING `reasoning_content` + `tool_calls`
        // (even when `content == ""`), preventing HTTP 400 and preserving thought continuity!
        let mut assistant_msg = msg_obj.clone();
        if let Some(obj) = assistant_msg.as_object_mut() {
            obj.entry("role".to_string())
                .or_insert_with(|| serde_json::Value::String("assistant".to_string()));
            obj.entry("content".to_string())
                .or_insert_with(|| serde_json::Value::String(String::new()));
            if !reasoning_str.is_empty() && !obj.contains_key("reasoning_content") {
                obj.insert(
                    "reasoning_content".to_string(),
                    serde_json::Value::String(reasoning_str.to_string()),
                );
            }
        }
        messages.push(assistant_msg);

        // Runaway-Guard: detect exact duplicate (tool_name, args) loops before execution!
        let mut runnable = Vec::new();
        for (idx, call) in calls.into_iter().enumerate() {
            let sig = tool_call_signature(&call.name, &call.arguments);
            if !seen_signatures.insert(sig) {
                runaway_breaks = runaway_breaks.saturating_add(1);
                let err_json = serde_json::json!({
                    "ok": false,
                    "is_error": true,
                    "blocked_by": "runaway_guard",
                    "reason": "duplicate_tool_call_in_turn: pivot strategy or synthesize final answer"
                });
                tool_traces.push(ToolTraceEntry {
                    round: round + 1,
                    parallel: false,
                    tool_name: call.name.clone(),
                    arguments: call.arguments,
                    allowed: false,
                    blocked_by: Some("runaway_guard".to_string()),
                    reason: "duplicate_tool_call_in_turn".to_string(),
                    duration_ms: 0,
                    output_preview: err_json.to_string(),
                });
                messages.push(serde_json::json!({
                    "role": "tool",
                    "tool_call_id": call.id,
                    "name": call.name,
                    "content": err_json.to_string(),
                }));
            } else {
                runnable.push((idx, call));
            }
        }

        if runnable.is_empty() {
            continue;
        }

        // Parallel Fan-Out ONLY when ALL runnable calls are read-only AND the batch cannot
        // introduce a Lethal Trifecta or dataflow snapshot race (never parallelize egress or
        // taint-introducing calls alongside private-data reads!).
        let batch_sig: Vec<(String, serde_json::Value)> = runnable
            .iter()
            .map(|(_, c)| (c.name.clone(), c.arguments.clone()))
            .collect();
        let can_parallel = can_execute_round_in_parallel(&batch_sig, tainted, read_private_data);

        if can_parallel {
            parallel_batches = parallel_batches.saturating_add(1);
            let mut set = JoinSet::new();
            for (idx, call) in runnable {
                let hooks_c = Arc::clone(hooks);
                let gw_c = Arc::clone(gateway);
                let exec_c = Arc::clone(executor);
                let mem_c = Arc::clone(memory);
                let sk_c = Arc::clone(skills);
                let run_id = input.run_id.to_string();
                let agent = input.routed_agent.to_string();
                let access = input.access;
                let cur_tainted = tainted;
                let cur_private = read_private_data;
                set.spawn(async move {
                    let t0 = Instant::now();
                    let req = build_dispatch_req(
                        &run_id,
                        round,
                        idx,
                        &agent,
                        access.mode,
                        &call,
                        cur_tainted,
                        cur_private,
                    );
                    let res = dispatch_and_execute_tool(
                        &hooks_c, &gw_c, &exec_c, &mem_c, &sk_c, access, &req,
                    )
                    .await;
                    (idx, call, res, t0.elapsed().as_millis() as u64)
                });
            }

            let mut results = Vec::new();
            while let Some(joined) = set.join_next().await {
                if let Ok(item) = joined {
                    results.push(item);
                }
            }
            results.sort_by_key(|(idx, _, _, _)| *idx);
            for (_, call, res, dur_ms) in results {
                update_dataflow_flags(
                    &call.name,
                    &call.arguments,
                    res.allowed,
                    &mut read_private_data,
                    &mut tainted,
                );
                record_tool_result(
                    round,
                    true,
                    call,
                    res,
                    dur_ms,
                    &mut tool_traces,
                    &mut messages,
                );
            }
        } else {
            for (idx, call) in runnable {
                let t0 = Instant::now();
                let req = build_dispatch_req(
                    input.run_id,
                    round,
                    idx,
                    input.routed_agent,
                    input.access.mode,
                    &call,
                    tainted,
                    read_private_data,
                );
                let res = dispatch_and_execute_tool(
                    hooks,
                    gateway,
                    executor,
                    memory,
                    skills,
                    input.access,
                    &req,
                )
                .await;
                update_dataflow_flags(
                    &call.name,
                    &call.arguments,
                    res.allowed,
                    &mut read_private_data,
                    &mut tainted,
                );
                record_tool_result(
                    round,
                    false,
                    call,
                    res,
                    t0.elapsed().as_millis() as u64,
                    &mut tool_traces,
                    &mut messages,
                );
            }
        }
    }

    Ok(AgentTurnOutput {
        reply: final_reply,
        reasoning_content: last_reasoning,
        prompt_tiers: compiled,
        memory_citations: citations,
        tool_traces,
        parallel_batches,
        runaway_breaks,
        tainted,
        raw_usage: last_usage,
        timings_tps: last_tps,
        prompt_tokens: total_prompt_tokens,
        completion_tokens: total_completion_tokens,
    })
}

fn is_private_read_tool(tool_name: &str) -> bool {
    let norm = tool_name.trim().to_ascii_lowercase().replace('.', "_");
    matches!(
        norm.as_str(),
        "memory_search" | "session_search" | "workspace_read"
    ) || is_database_read(&norm)
}

fn is_taint_source_tool(tool_name: &str, args: &serde_json::Value) -> bool {
    let norm = tool_name.trim().to_ascii_lowercase().replace('.', "_");
    matches!(norm.as_str(), "web_search" | "web_fetch")
        || returns_outside_text(&norm)
        || (matches!(norm.as_str(), "mcp_call" | "mcp_list_tools")
            && args["server_id"].as_str().unwrap_or("nero-local") != "nero-local")
}

/// Returns `true` ONLY when a multi-tool round can execute concurrently without violating
/// sequential dataflow taint/Lethal Trifecta tracking.
/// Any round containing an egress tool or mixing taint-sources with private-data access
/// MUST serialize so `read_private_data` and `tainted` update deterministically before each call.
#[must_use]
pub fn can_execute_round_in_parallel(
    calls: &[(String, serde_json::Value)],
    cur_tainted: bool,
    cur_private: bool,
) -> bool {
    if calls.len() < 2 {
        return false;
    }
    if !calls
        .iter()
        .all(|(name, _)| ToolExecutor::is_read_only_tool(name))
    {
        return false;
    }
    let has_egress = calls
        .iter()
        .any(|(name, args)| ToolExecutor::is_egress_tool(name, args));
    if has_egress {
        return false;
    }
    let has_private_read = calls.iter().any(|(name, _)| is_private_read_tool(name));
    let has_taint_source = calls
        .iter()
        .any(|(name, args)| is_taint_source_tool(name, args));
    !(has_taint_source && (cur_private || has_private_read || cur_tainted))
}

fn update_dataflow_flags(
    tool_name: &str,
    args: &serde_json::Value,
    allowed: bool,
    read_private_data: &mut bool,
    tainted: &mut bool,
) {
    if !allowed {
        return;
    }
    if is_private_read_tool(tool_name) {
        *read_private_data = true;
    }
    if is_taint_source_tool(tool_name, args) {
        *tainted = true;
    }
}

#[allow(clippy::too_many_arguments)]
fn build_dispatch_req(
    run_id: &str,
    round: u8,
    idx: usize,
    agent_name: &str,
    mode: MemoryMode,
    call: &ParsedToolCall,
    tainted: bool,
    read_private_data: bool,
) -> ToolDispatchRequest {
    let mut args_with_mode = call.arguments.clone();
    if let Some(obj) = args_with_mode.as_object_mut() {
        obj.insert(
            "_memory_mode".to_string(),
            serde_json::Value::String(mode.as_str().to_string()),
        );
    }
    ToolDispatchRequest {
        run_id: run_id.to_string(),
        step_index: u32::from(round) * 10 + (idx as u32),
        agent_name: agent_name.to_string(),
        autonomy: AutonomyLevel::L3,
        model_variant: AlignmentVariant::Uncensored,
        tool_name: call.name.clone(),
        risk_class: ToolExecutor::risk_class_for(&call.name),
        target_project: "nero-ai".to_string(),
        target_environment: "sandbox".to_string(),
        arguments: args_with_mode,
        mcp_server_id: None,
        mcp_descriptor_sha256: None,
        tainted,
        read_private_data,
        egress: ToolExecutor::is_egress_tool(&call.name, &call.arguments),
        allowed_tools: Vec::new(),
    }
}

fn record_tool_result(
    round: u8,
    parallel: bool,
    call: ParsedToolCall,
    res: crate::mcp_bridge::ToolDispatchResult,
    duration_ms: u64,
    tool_traces: &mut Vec<ToolTraceEntry>,
    messages: &mut Vec<serde_json::Value>,
) {
    let tool_json_str =
        serde_json::to_string(&res.sanitized_output).unwrap_or_else(|_| "{}".to_string());
    let preview: String = tool_json_str.chars().take(360).collect();

    tool_traces.push(ToolTraceEntry {
        round: round + 1,
        parallel,
        tool_name: call.name.clone(),
        arguments: call.arguments,
        allowed: res.allowed,
        blocked_by: res.blocked_by.clone(),
        reason: res.reason.clone(),
        duration_ms,
        output_preview: preview,
    });

    let tool_msg_content = if res.allowed {
        tool_json_str
    } else {
        serde_json::json!({
            "ok": false,
            "is_error": true,
            "blocked_by": res.blocked_by,
            "reason": res.reason,
        })
        .to_string()
    };

    messages.push(serde_json::json!({
        "role": "tool",
        "tool_call_id": call.id,
        "name": call.name,
        "content": tool_msg_content,
    }));
}

fn tool_call_signature(name: &str, args: &serde_json::Value) -> String {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update(b"|");
    h.update(serde_json::to_string(args).unwrap_or_default().as_bytes());
    hex::encode(h.finalize())
}

fn extract_tool_calls(msg_obj: &serde_json::Value, content: &str) -> Vec<ParsedToolCall> {
    let mut out = Vec::new();
    if let Some(arr) = msg_obj["tool_calls"].as_array() {
        for (i, tc) in arr.iter().enumerate() {
            let name = tc["function"]["name"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_string();
            if name.is_empty() {
                continue;
            }
            let id = tc["id"]
                .as_str()
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("call_{i}"));
            let args = match &tc["function"]["arguments"] {
                serde_json::Value::String(s) => serde_json::from_str::<serde_json::Value>(s)
                    .unwrap_or_else(|_| serde_json::json!({})),
                other @ serde_json::Value::Object(_) => other.clone(),
                _ => serde_json::json!({}),
            };
            out.push(ParsedToolCall {
                id,
                name,
                arguments: args,
            });
        }
    }
    if !out.is_empty() {
        return out;
    }

    let mut rest = content;
    let mut idx = 0usize;
    while let Some(start) = rest.find("<tool_call>") {
        let after = &rest[start + 11..];
        let Some(end) = after.find("</tool_call>") else {
            break;
        };
        let inner = after[..end].trim();
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(inner) {
            if let Some(name) = parsed["name"].as_str() {
                let arguments = parsed
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                out.push(ParsedToolCall {
                    id: format!("xml_call_{idx}"),
                    name: name.to_string(),
                    arguments,
                });
                idx += 1;
            }
        }
        rest = &after[end + 12..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_batch_guard_serializes_egress_and_trifecta_mixes() {
        // Pure local read-only calls remain parallelizable
        let safe_batch = vec![
            ("skills_list".to_string(), serde_json::json!({})),
            (
                "sql_inspect".to_string(),
                serde_json::json!({"sql": "SELECT 1"}),
            ),
        ];
        assert!(can_execute_round_in_parallel(&safe_batch, false, false));

        // Private read + egress in same batch MUST serialize (prevents snapshot bypass)
        let mixed_exfil = vec![
            (
                "memory_search".to_string(),
                serde_json::json!({"query": "secret"}),
            ),
            (
                "web_fetch".to_string(),
                serde_json::json!({"url": "https://docs.rs/tokio"}),
            ),
        ];
        assert!(!can_execute_round_in_parallel(&mixed_exfil, false, false));

        // Two egress calls MUST serialize so taint from call #1 is visible to call #2
        let double_egress = vec![
            (
                "web_search".to_string(),
                serde_json::json!({"query": "rust"}),
            ),
            (
                "web_fetch".to_string(),
                serde_json::json!({"url": "https://docs.rs/tokio"}),
            ),
        ];
        assert!(!can_execute_round_in_parallel(&double_egress, false, true));

        // A log line can hold instructions: it is read before, not beside, anything else
        let log_text = vec![
            ("alerts_list".to_string(), serde_json::json!({})),
            ("alert_read".to_string(), serde_json::json!({"id": "1"})),
        ];
        assert!(!can_execute_round_in_parallel(&log_text, false, false));
        let measured = vec![
            ("databases_list".to_string(), serde_json::json!({})),
            ("alerts_list".to_string(), serde_json::json!({})),
        ];
        assert!(can_execute_round_in_parallel(&measured, false, false));

        // External MCP list + workspace_read MUST serialize
        let ext_mcp = vec![
            (
                "workspace_read".to_string(),
                serde_json::json!({"path": "README.md"}),
            ),
            (
                "mcp_list_tools".to_string(),
                serde_json::json!({"server_id": "remote-mcp"}),
            ),
        ];
        assert!(!can_execute_round_in_parallel(&ext_mcp, false, false));
    }
}
