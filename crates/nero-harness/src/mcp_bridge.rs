//! Native MCP + Tool-Calling Harness Bridge (v0.8.0).
//!
//! Connects OpenAI/Basalt/Ollama tool calls (`tool_calls`) and MCP JSON-RPC 2.0 calls through:
//! `PreToolUse Hooks (MemoryMode + SQL AST + Governance Lock)`
//! -> `ToolGateway (OPA v1 + MCP SHA-256 Pinning + CaMeL + Anti-SSRF)`
//! -> `Real ToolExecutor (web_search, web_fetch, memory, skills, MCP, SQL, workspace)`
//! -> `PostToolUse Hooks (Secret Redaction)` -> `Observation Masking`.

use crate::hooks::{HookEngine, HookEvent, HookInvocation, HookVerdictKind};
use crate::skills_loader::SkillCatalog;
use crate::tools::ToolExecutor;
use nero_contracts::{
    AlignmentVariant, AutonomyLevel, MemoryMode, PolicyDecisionKind, RiskClass, ToolCallRequest,
};
use nero_memory::PermanentMemoryEngine;
use nero_tool_gateway::ToolGateway;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDispatchRequest {
    pub run_id: String,
    pub step_index: u32,
    pub agent_name: String,
    pub autonomy: AutonomyLevel,
    pub model_variant: AlignmentVariant,
    pub tool_name: String,
    pub risk_class: RiskClass,
    pub target_project: String,
    pub target_environment: String,
    pub arguments: serde_json::Value,
    pub mcp_server_id: Option<String>,
    pub mcp_descriptor_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDispatchResult {
    pub allowed: bool,
    pub blocked_by: Option<String>,
    pub reason: String,
    pub sanitized_output: serde_json::Value,
}

/// Evaluates `PreToolUse` hooks + `ToolGateway` policy (without executing a backend tool).
pub async fn dispatch_tool_with_hooks(
    hooks: &HookEngine,
    gateway: &Arc<ToolGateway>,
    req: &ToolDispatchRequest,
) -> ToolDispatchResult {
    let (allowed, blocked_by, reason, clean_args) =
        evaluate_pre_policy(hooks, gateway, req, MemoryMode::Standard).await;
    if !allowed {
        return ToolDispatchResult {
            allowed: false,
            blocked_by,
            reason,
            sanitized_output: serde_json::json!({}),
        };
    }

    let raw_output = serde_json::json!({
        "status": "policy_approved",
        "tool": req.tool_name,
        "args": clean_args,
        "policy_reason": reason,
    });
    let post = hooks
        .fire(&HookInvocation {
            run_id: req.run_id.clone(),
            agent: req.agent_name.clone(),
            event: HookEvent::PostToolUse,
            tool_name: Some(req.tool_name.clone()),
            payload: raw_output,
            unmet_criteria: vec![],
        })
        .await;

    ToolDispatchResult {
        allowed: true,
        blocked_by: None,
        reason,
        sanitized_output: post.updated_payload,
    }
}

/// Full end-to-end Zero-Trust + Lifecycle-Hook + REAL `ToolExecutor` pipeline.
pub async fn dispatch_and_execute_tool(
    hooks: &HookEngine,
    gateway: &Arc<ToolGateway>,
    executor: &ToolExecutor,
    memory: &PermanentMemoryEngine,
    skills: &SkillCatalog,
    memory_mode: MemoryMode,
    req: &ToolDispatchRequest,
) -> ToolDispatchResult {
    let (allowed, blocked_by, reason, clean_args) =
        evaluate_pre_policy(hooks, gateway, req, memory_mode).await;
    if !allowed {
        return ToolDispatchResult {
            allowed: false,
            blocked_by,
            reason,
            sanitized_output: serde_json::json!({}),
        };
    }

    // Execute the REAL Rust tool!
    let mut raw_output = executor
        .execute(&req.tool_name, &clean_args, memory, skills, memory_mode)
        .await;

    if let Some(obj) = raw_output.as_object_mut() {
        obj.insert(
            "_memory_mode".to_string(),
            serde_json::Value::String(memory_mode.as_str().to_string()),
        );
    }

    // PostToolUse lifecycle hooks (secret redaction & zero-history in private modes)
    let mut post = hooks
        .fire(&HookInvocation {
            run_id: req.run_id.clone(),
            agent: req.agent_name.clone(),
            event: HookEvent::PostToolUse,
            tool_name: Some(req.tool_name.clone()),
            payload: raw_output,
            unmet_criteria: vec![],
        })
        .await;

    if let Some(obj) = post.updated_payload.as_object_mut() {
        obj.remove("_memory_mode");
    }

    ToolDispatchResult {
        allowed: true,
        blocked_by: None,
        reason,
        sanitized_output: post.updated_payload,
    }
}

async fn evaluate_pre_policy(
    hooks: &HookEngine,
    gateway: &Arc<ToolGateway>,
    req: &ToolDispatchRequest,
    memory_mode: MemoryMode,
) -> (bool, Option<String>, String, serde_json::Value) {
    let mut pre_payload = req.arguments.clone();
    if let Some(obj) = pre_payload.as_object_mut() {
        obj.entry("_memory_mode".to_string())
            .or_insert_with(|| serde_json::Value::String(memory_mode.as_str().to_string()));
    }

    // 1. PreToolUse lifecycle hooks (MemoryIsolationGuard, SQL AST Guard, governance lock, custom webhooks)
    let pre = hooks
        .fire(&HookInvocation {
            run_id: req.run_id.clone(),
            agent: req.agent_name.clone(),
            event: HookEvent::PreToolUse,
            tool_name: Some(req.tool_name.clone()),
            payload: pre_payload,
            unmet_criteria: vec![],
        })
        .await;

    if pre.verdict == HookVerdictKind::Deny {
        return (
            false,
            Some("pre_tool_use_hook".to_string()),
            pre.reasons.join("; "),
            serde_json::json!({}),
        );
    }

    // 2. Zero-Trust ToolGateway (Kill-Switch, OPA v1, Persistent Grants, MCP SHA-256 Pinning)
    // In private modes (`secret_readonly`/`detached`), hash only the mode & tool name so zero
    // user-argument hashes can ever be correlated in the audit chain, and skip audit persistence if needed.
    let payload_str = if memory_mode.allows_telemetry_persist() {
        serde_json::to_string(&pre.updated_payload).unwrap_or_default()
    } else {
        format!("ephemeral:{}:{}", memory_mode.as_str(), req.tool_name)
    };
    let mut hasher = Sha256::new();
    hasher.update(payload_str.as_bytes());
    let payload_sha256 = hex::encode(hasher.finalize());

    let gw_req = ToolCallRequest {
        run_id: req.run_id.clone(),
        idempotency_key: format!("{}:{}:{}", req.run_id, req.step_index, req.tool_name),
        channel: "harness".to_string(),
        agent_name: req.agent_name.clone(),
        autonomy: req.autonomy,
        allowed_tools: vec!["*".to_string()],
        model_variant: req.model_variant,
        tool_name: req.tool_name.clone(),
        risk_class: req.risk_class,
        egress: false,
        tainted: false,
        read_private_data: false,
        budget_exceeded: false,
        target_project: req.target_project.clone(),
        target_environment: req.target_environment.clone(),
        target_preauthorized: false,
        target_classification: "personal".to_string(),
        risk_tier: None,
        eval_passed: true,
        guardian_passed: true,
        spawn_depth: None,
        child_exceeds_parent_privileges: false,
        mcp_server_id: req.mcp_server_id.clone(),
        mcp_descriptor_sha256: req.mcp_descriptor_sha256.clone(),
        elicitation_mode: None,
        elicitation_requests_secret: false,
        payload_sha256,
    };

    let policy = gateway
        .evaluate_with_audit(&gw_req, memory_mode.allows_telemetry_persist())
        .await;
    if policy.decision != PolicyDecisionKind::Allow {
        return (
            false,
            Some("tool_gateway_policy".to_string()),
            policy.reason,
            serde_json::json!({}),
        );
    }

    (true, None, policy.reason, pre.updated_payload)
}
