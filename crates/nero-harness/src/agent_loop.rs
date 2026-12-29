//! Real Multi-Turn ReAct / OpenAI Tool-Calling Agent Loop (`run_agent_turn`).
//!
//! Connects Basalt STQ (`Muse-Glimmer-1.5-30B-Unbound` / `Qwen4-35B-A3B-Uncensored`)
//! and Ollama failover to real NERO tools (`web_search`, `web_fetch`, `memory_search`,
//! `memory_write`, `skills_*`, `mcp_*`, `sql_inspect`, `workspace_*`) while strictly
//! enforcing `MemoryMode` (`Standard`, `SecretReadOnly`, `Detached`), Lifecycle Hooks,
//! and the Zero-Trust `ToolGateway`.

use crate::hooks::HookEngine;
use crate::mcp_bridge::{dispatch_and_execute_tool, ToolDispatchRequest};
use crate::skills_loader::SkillCatalog;
use crate::tools::ToolExecutor;
use nero_contracts::{AlignmentVariant, AutonomyLevel, MemoryMode};
use nero_memory::PermanentMemoryEngine;
use nero_model_router::{ChatCompletionRequest, ModelRouter};
use nero_tool_gateway::ToolGateway;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;

/// Volatile client-provided chat turn (used in Ghost / Blackbox sessions without server persistence).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EphemeralTurn {
    pub role: String,
    pub content: String,
}

/// Trace record of every real tool call executed inside a single agent turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolTraceEntry {
    pub round: u8,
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
    pub memory_mode: MemoryMode,
    pub enable_tools: bool,
    pub active_skills: &'a [String],
    pub temperature: Option<f64>,
    pub max_tokens: Option<u32>,
    pub max_tool_rounds: u8,
    pub version: &'a str,
}

/// Output produced by `run_agent_turn`.
pub struct AgentTurnOutput {
    pub reply: String,
    pub memory_citations: Vec<String>,
    pub tool_traces: Vec<ToolTraceEntry>,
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

/// Executes an end-to-end grounded agent turn with optional real tool-calling rounds
/// and strict `MemoryMode` isolation.
#[allow(clippy::too_many_arguments)]
pub async fn run_agent_turn(
    input: AgentTurnInput<'_>,
    router: &Arc<ModelRouter>,
    hooks: &HookEngine,
    gateway: &Arc<ToolGateway>,
    executor: &ToolExecutor,
    memory: &PermanentMemoryEngine,
    skills: &SkillCatalog,
) -> Result<AgentTurnOutput, (axum::http::StatusCode, String)> {
    // 1. Memory recall strictly gated by MemoryMode
    let (citations, mem_context) = if input.memory_mode.allows_memory_read() {
        let scopes = vec!["global".to_string(), "shared:agents".to_string()];
        let hits = memory.multi_hop_ppr_search(input.message, &scopes, false, 4);
        let cites: Vec<String> = hits.iter().map(|h| h.citation.clone()).collect();
        let ctx = if hits.is_empty() {
            "No prior memory hits.".to_string()
        } else {
            hits.iter()
                .map(|h| format!("- {} ({}): {}", h.item.subject, h.citation, h.item.content))
                .collect::<Vec<_>>()
                .join("\n")
        };
        (cites, ctx)
    } else {
        (Vec::new(), String::new())
    };

    // 2. Skill prompt injection from disk-backed SkillCatalog
    let skill_ctx = skills.render_prompt_context(input.active_skills);

    // 3. Construct system prompt cleanly per MemoryMode
    let mut system_prompt = match input.memory_mode {
        MemoryMode::Standard => format!(
            "You are NERO AI v{} (active agent: {}). Answer directly with real evidence. \
             Retrieved 10D memory:\n{}",
            input.version, input.routed_agent, mem_context
        ),
        MemoryMode::SecretReadOnly => format!(
            "You are NERO AI v{} running in GHOST SECRET READ-ONLY MODE (active agent: {}). \
             You may read user memory below to maintain context, but ZERO data from this session \
             will ever be saved to memory, database, vector store, or traces.\n\
             Retrieved 10D memory (read-only):\n{}",
            input.version, input.routed_agent, mem_context
        ),
        MemoryMode::Detached => format!(
            "You are a stateless local AI instance (NERO Blackbox v{}). \
             You have ZERO access to user memory, profile, or history outside this single volatile window, \
             and ZERO data will be persisted.",
            input.version
        ),
    };

    if !skill_ctx.is_empty() {
        system_prompt.push_str("\n\nActive Skills:\n");
        system_prompt.push_str(&skill_ctx);
    }

    let tools_payload = if input.enable_tools {
        Some(executor.openai_tool_definitions(input.memory_mode))
    } else {
        None
    };

    // 4. Build initial messages including optional volatile client history (capped to 16 turns)
    let mut messages = vec![serde_json::json!({ "role": "system", "content": system_prompt })];
    let skip_hist = input.history.len().saturating_sub(16);
    for turn in input.history.iter().skip(skip_hist) {
        let role = match turn.role.as_str() {
            "user" | "assistant" => turn.role.as_str(),
            _ => continue,
        };
        messages.push(serde_json::json!({ "role": role, "content": turn.content }));
    }
    messages.push(serde_json::json!({ "role": "user", "content": input.message }));

    let mut tool_traces = Vec::new();
    let mut total_prompt_tokens = 0u64;
    let mut total_completion_tokens = 0u64;
    let mut last_usage = serde_json::json!({});
    let mut last_tps: Option<f64> = None;
    let max_rounds = if input.enable_tools {
        input.max_tool_rounds.clamp(1, 6)
    } else {
        1
    };

    let mut final_reply = String::new();

    for round in 0..max_rounds {
        let req = ChatCompletionRequest {
            model: input.profile.to_string(),
            messages: messages.clone(),
            temperature: input.temperature.or(Some(0.2)),
            max_tokens: input.max_tokens.or(Some(2048)),
            tools: tools_payload.clone(),
            tool_choice: tools_payload.as_ref().map(|_| serde_json::json!("auto")),
            no_cache: !input.memory_mode.allows_telemetry_persist(),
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

        // Append assistant message carrying tool calls
        messages.push(msg_obj.clone());

        // Execute EVERY requested tool through Hooks -> ToolGateway -> Real ToolExecutor -> PostToolUse
        for (idx, call) in calls.into_iter().enumerate() {
            let t0 = Instant::now();
            let mut args_with_mode = call.arguments.clone();
            if let Some(obj) = args_with_mode.as_object_mut() {
                obj.insert(
                    "_memory_mode".to_string(),
                    serde_json::Value::String(input.memory_mode.as_str().to_string()),
                );
            }

            let dispatch_req = ToolDispatchRequest {
                run_id: input.run_id.to_string(),
                step_index: u32::from(round) * 10 + (idx as u32),
                agent_name: input.routed_agent.to_string(),
                autonomy: AutonomyLevel::L3,
                model_variant: AlignmentVariant::Uncensored,
                tool_name: call.name.clone(),
                risk_class: ToolExecutor::risk_class_for(&call.name),
                target_project: "nero-ai".to_string(),
                target_environment: "sandbox".to_string(),
                arguments: args_with_mode,
                mcp_server_id: None,
                mcp_descriptor_sha256: None,
            };

            let res = dispatch_and_execute_tool(
                hooks,
                gateway,
                executor,
                memory,
                skills,
                input.memory_mode,
                &dispatch_req,
            )
            .await;

            let dur_ms = t0.elapsed().as_millis() as u64;
            let tool_json_str =
                serde_json::to_string(&res.sanitized_output).unwrap_or_else(|_| "{}".to_string());
            let preview: String = tool_json_str.chars().take(360).collect();

            tool_traces.push(ToolTraceEntry {
                round: round + 1,
                tool_name: call.name.clone(),
                arguments: call.arguments,
                allowed: res.allowed,
                blocked_by: res.blocked_by.clone(),
                reason: res.reason.clone(),
                duration_ms: dur_ms,
                output_preview: preview,
            });

            let tool_msg_content = if res.allowed {
                tool_json_str
            } else {
                serde_json::json!({
                    "ok": false,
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
    }

    Ok(AgentTurnOutput {
        reply: final_reply,
        memory_citations: citations,
        tool_traces,
        raw_usage: last_usage,
        timings_tps: last_tps,
        prompt_tokens: total_prompt_tokens,
        completion_tokens: total_completion_tokens,
    })
}

fn extract_tool_calls(msg_obj: &serde_json::Value, content: &str) -> Vec<ParsedToolCall> {
    let mut out = Vec::new();
    // 1. Standard OpenAI `message.tool_calls`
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

    // 2. Fallback XML `<tool_call>{"name": "...", "arguments": {...}}</tool_call>` (Qwen/local models)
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
