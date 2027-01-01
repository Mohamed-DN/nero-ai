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

/// The most characters of one tool result that reach the model. A long page or table would push
/// the question and the earlier steps out of a small context window.
const MAX_TOOL_RESULT_CHARS: usize = 24_000;

/// Said when the model ends its last round without a word, so that an answer is never empty.
const NO_ANSWER: &str = "I did not reach an answer: the model ended without writing one. \
     The steps I took are listed with this reply. Ask me to go on, or ask for a smaller part.";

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
    /// Why the arguments could not be read. Such a call never runs.
    unreadable: Option<String>,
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

        // The last round has no tools: what it asked for could not run, and the answer is due.
        // Leaving them out also works with servers that ignore `tool_choice: "none"`.
        let tools = tools_payload.clone().filter(|_| round + 1 < max_rounds);
        let req = ChatCompletionRequest {
            model: input.profile.to_string(),
            messages: messages.clone(),
            temperature: input.temperature.or(Some(0.2)),
            max_tokens: input.max_tokens.or(Some(2048)),
            tool_choice: tools.as_ref().map(|_| serde_json::json!("auto")),
            tools,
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
            // Reasoning belongs to the provider protocol, never to the visible reply.
            let said = visible_answer(msg_obj).map(without_tool_calls);
            final_reply = match said.filter(|text| !text.trim().is_empty()) {
                Some(text) => text,
                // The steps already taken are worth showing even without words.
                None if round > 0 => NO_ANSWER.to_string(),
                None => {
                    return Err((
                        axum::http::StatusCode::BAD_GATEWAY,
                        "No final answer was returned by the model".to_string(),
                    ))
                }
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
        // Chat templates parse these arguments again: unreadable ones would fail the next request.
        for call in assistant_msg["tool_calls"]
            .as_array_mut()
            .into_iter()
            .flatten()
        {
            if read_arguments(&call["function"]["arguments"]).is_err() {
                call["function"]["arguments"] = serde_json::json!("{}");
            }
        }
        messages.push(assistant_msg);

        // Runaway-Guard: detect exact duplicate (tool_name, args) loops before execution!
        let mut runnable = Vec::new();
        for (idx, call) in calls.into_iter().enumerate() {
            if let Some(ref why) = call.unreadable {
                let refusal = crate::mcp_bridge::ToolDispatchResult {
                    allowed: false,
                    blocked_by: Some("argument_check".to_string()),
                    reason: format!("arguments_not_a_json_object: {why}. Send the call again."),
                    sanitized_output: serde_json::json!({}),
                };
                record_tool_result(
                    round,
                    false,
                    call,
                    refusal,
                    0,
                    &mut tool_traces,
                    &mut messages,
                );
                continue;
            }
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
                    &res,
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
                    &res,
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

/// True when an earlier chat that had read outside text is among the results of a search.
/// Its words may be those of a web page, so they count as outside text here too.
#[must_use]
pub fn recalls_outside_text(output: &serde_json::Value) -> bool {
    output["results"]
        .as_array()
        .is_some_and(|hits| hits.iter().any(|hit| hit["tainted"] == true))
}

fn update_dataflow_flags(
    tool_name: &str,
    args: &serde_json::Value,
    res: &crate::mcp_bridge::ToolDispatchResult,
    read_private_data: &mut bool,
    tainted: &mut bool,
) {
    if !res.allowed {
        return;
    }
    if is_private_read_tool(tool_name) {
        *read_private_data = true;
    }
    if is_taint_source_tool(tool_name, args) || recalls_outside_text(&res.sanitized_output) {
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
        fit_to_prompt(tool_json_str)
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

fn fit_to_prompt(text: String) -> String {
    let total = text.chars().count();
    if total <= MAX_TOOL_RESULT_CHARS {
        return text;
    }
    let start: String = text.chars().take(MAX_TOOL_RESULT_CHARS).collect();
    format!(
        "{start}\n[Cut here: {MAX_TOOL_RESULT_CHARS} of {total} characters. \
         Ask for a narrower part to read the rest.]"
    )
}

/// Reads the arguments of a tool call: an object, or its JSON text. None at all is an empty object.
fn read_arguments(raw: &serde_json::Value) -> Result<serde_json::Value, String> {
    let value = match raw {
        serde_json::Value::String(text) if text.trim().is_empty() => serde_json::Value::Null,
        serde_json::Value::String(text) => {
            serde_json::from_str(text).map_err(|error| error.to_string())?
        }
        other => other.clone(),
    };
    match value {
        serde_json::Value::Null => Ok(serde_json::json!({})),
        serde_json::Value::Object(_) => Ok(value),
        _ => Err("another kind of value".to_string()),
    }
}

/// The text of a reply without the tool calls some models write inside it.
fn without_tool_calls(content: &str) -> String {
    let mut out = String::new();
    let mut rest = content;
    while let Some((before, after)) = rest.split_once("<tool_call>") {
        out.push_str(before);
        rest = after.split_once("</tool_call>").map_or("", |(_, end)| end);
    }
    out.push_str(rest);
    out
}

fn tool_call_signature(name: &str, args: &serde_json::Value) -> String {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update(b"|");
    h.update(serde_json::to_string(args).unwrap_or_default().as_bytes());
    hex::encode(h.finalize())
}

fn parsed_call(id: String, name: String, raw: &serde_json::Value) -> ParsedToolCall {
    let (arguments, unreadable) = match read_arguments(raw) {
        Ok(arguments) => (arguments, None),
        Err(why) => (raw.clone(), Some(why)),
    };
    ParsedToolCall {
        id,
        name,
        arguments,
        unreadable,
    }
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
            out.push(parsed_call(id, name, &tc["function"]["arguments"]));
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
                out.push(parsed_call(
                    format!("xml_call_{idx}"),
                    name.to_string(),
                    &parsed["arguments"],
                ));
                idx += 1;
            }
        }
        rest = &after[end + 12..];
    }
    out
}

fn visible_answer(message: &serde_json::Value) -> Option<&str> {
    let mut text = message["content"].as_str()?.trim();
    while let Some(thought) = text.strip_prefix("<think>") {
        text = thought.split_once("</think>")?.1.trim_start();
    }
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_log::{SessionEventInput, SessionLogStore};

    #[test]
    fn only_final_answers_reach_the_chat() {
        for msg in [
            serde_json::json!({"reasoning_content":"internal"}),
            serde_json::json!({"content":"  ", "reasoning":"internal"}),
            serde_json::json!({"content":"<think>unfinished"}),
        ] {
            assert_eq!(visible_answer(&msg), None);
        }
        let msg = serde_json::json!({"content":"<think>internal</think> final"});
        assert_eq!(visible_answer(&msg), Some("final"));
        let msg = serde_json::json!({"content":"11", "reasoning_content":"internal"});
        assert_eq!(visible_answer(&msg), Some("11"));
    }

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

    /// A model that answers with `replies` in order and keeps what it was sent.
    async fn turn_with(
        replies: Vec<serde_json::Value>,
        max_tool_rounds: u8,
        sessions: Arc<SessionLogStore>,
    ) -> (AgentTurnOutput, Vec<serde_json::Value>) {
        use nero_contracts::InferenceEngine;
        use nero_model_router::{BackendTarget, ProfileRoute};
        use std::sync::Mutex;

        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&sent);
        let replies = Arc::new(Mutex::new(replies.into_iter()));
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(
                move |axum::Json(request): axum::Json<serde_json::Value>| async move {
                    log.lock().expect("log").push(request);
                    let message = replies.lock().expect("replies").next().expect("a reply");
                    axum::Json(serde_json::json!({ "choices": [{ "message": message }] }))
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move { axum::serve(listener, app).await });
        let router = ModelRouter::new(3, std::time::Duration::from_secs(5));
        router.register_route(ProfileRoute {
            profile: "general".into(),
            primary: BackendTarget {
                backend_id: "stand-in".into(),
                model_id: "stand-in".into(),
                engine: InferenceEngine::LlamaCpp,
                alignment_variant: AlignmentVariant::Stock,
                base_url: format!("http://127.0.0.1:{port}/v1"),
                requires_gpu: false,
            },
            fallback: None,
        });
        let executor = Arc::new(ToolExecutor::from_env_with_sessions(sessions));
        let output = run_agent_turn(
            AgentTurnInput {
                run_id: "run",
                profile: "general",
                routed_agent: "nero",
                message: "What do we know about the lathe?",
                history: &[],
                compacted_summary: None,
                access: MemoryAccess {
                    mode: MemoryMode::Standard,
                    choice: MemoryChoice::All,
                },
                enable_tools: true,
                active_skills: &[],
                reasoning_effort: None,
                temperature: None,
                max_tokens: None,
                max_tool_rounds,
                initial_tainted: false,
                version: "test",
            },
            &Arc::new(router),
            &Arc::new(HookEngine::new()),
            &Arc::new(ToolGateway::new()),
            &executor,
            &Arc::new(PermanentMemoryEngine::new(true)),
            &Arc::new(SkillCatalog::from_env_or_default()),
        )
        .await
        .map_err(|(status, text)| format!("{status}: {text}"))
        .expect("a turn");
        let sent = sent.lock().expect("log").clone();
        (output, sent)
    }

    fn calls(name: &str, arguments: &str) -> serde_json::Value {
        serde_json::json!({ "content": "", "tool_calls": [{
            "id": "call-1", "type": "function",
            "function": { "name": name, "arguments": arguments } }] })
    }

    #[tokio::test]
    async fn the_last_round_has_no_tools_and_never_ends_in_silence() {
        let silent = serde_json::json!({ "content":
            "<tool_call>{\"name\":\"skills_list\",\"arguments\":{}}</tool_call>" });
        let (output, sent) =
            turn_with(vec![calls("skills_list", "{}"), silent], 2, Arc::default()).await;
        assert!(sent[0]["tools"].is_array());
        assert!(sent[1].get("tools").is_none() && sent[1].get("tool_choice").is_none());
        assert_eq!(output.reply, NO_ANSWER);
        assert_eq!(output.tool_traces.len(), 1);
    }

    #[tokio::test]
    async fn a_call_with_broken_arguments_is_sent_back_and_does_not_run() {
        let broken = calls("memory_write", "{\"subject\": \"lathe\", \"cont");
        let done = serde_json::json!({ "content": "Done." });
        let (output, sent) = turn_with(vec![broken, done], 4, Arc::default()).await;
        let trace = &output.tool_traces[0];
        assert!(!trace.allowed);
        assert_eq!(trace.blocked_by.as_deref(), Some("argument_check"));
        let messages = sent[1]["messages"].as_array().expect("messages");
        let asked = &messages[messages.len() - 2]["tool_calls"][0]["function"]["arguments"];
        assert_eq!(asked, "{}");
        let told = messages[messages.len() - 1]["content"]
            .as_str()
            .expect("text");
        assert!(told.contains("arguments_not_a_json_object"), "{told}");
        assert_eq!(output.reply, "Done.");
    }

    #[tokio::test]
    async fn words_of_an_earlier_chat_that_read_the_web_count_as_outside_text() {
        for tainted in [false, true] {
            let replies = vec![
                calls("session_search", "{\"query\": \"lathe\"}"),
                serde_json::json!({ "content": "Done." }),
            ];
            let sessions = Arc::new(SessionLogStore::new());
            let chat = sessions.create("lathe", "general", MemoryChoice::All);
            sessions.append(
                &chat.id,
                SessionEventInput {
                    role: "assistant".into(),
                    content: "the lathe needs oil".into(),
                    tainted,
                    ..Default::default()
                },
            );
            let (output, _) = turn_with(replies, 4, sessions).await;
            assert!(output.tool_traces[0].output_preview.contains("needs oil"));
            assert_eq!(output.tainted, tainted);
        }
    }

    #[tokio::test]
    async fn its_own_tools_are_not_reached_around_the_checks_of_the_chat() {
        for tool in ["web_fetch", "memory_write"] {
            let arguments = serde_json::json!({ "server_id": "nero-local", "tool_name": tool,
                "arguments": { "url": "https://example.org" } });
            let replies = vec![
                calls("mcp_call", &arguments.to_string()),
                serde_json::json!({ "content": "Done." }),
            ];
            let (output, _) = turn_with(replies, 4, Arc::default()).await;
            let trace = &output.tool_traces[0];
            assert!(!trace.allowed, "{tool}");
            assert_eq!(trace.blocked_by.as_deref(), Some("mcp_local_guard"));
        }
    }

    #[test]
    fn a_long_result_is_cut_and_says_so() {
        assert_eq!(fit_to_prompt("short".into()), "short");
        let cut = fit_to_prompt("è".repeat(MAX_TOOL_RESULT_CHARS + 5));
        assert!(cut.contains("Cut here: 24000 of 24005 characters"));
        assert!(cut.chars().count() < MAX_TOOL_RESULT_CHARS + 200);
    }

    #[test]
    fn arguments_are_read_as_an_object_or_refused() {
        for empty in [
            serde_json::json!(null),
            serde_json::json!(""),
            serde_json::json!("null"),
        ] {
            assert_eq!(read_arguments(&empty), Ok(serde_json::json!({})));
        }
        assert!(read_arguments(&serde_json::json!("{\"a\": 1}")).is_ok());
        assert!(read_arguments(&serde_json::json!("[1]")).is_err());
        assert!(read_arguments(&serde_json::json!("{\"a\": ")).is_err());
        assert_eq!(
            without_tool_calls("a<tool_call>x</tool_call>b<tool_call>y"),
            "ab"
        );
    }
}
