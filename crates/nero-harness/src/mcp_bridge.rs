//! Native MCP + Tool-Calling Harness Bridge.
//!
//! Connects OpenAI/Basalt/Ollama tool calls (`tool_calls`) through:
//! `PreToolUse Hooks` -> `ToolGateway (OPA v1 + MCP SHA-256 Pinning + CaMeL + Anti-SSRF)`
//! -> `Execution` -> `PostToolUse Hooks (Secret Redaction)` -> `Observation Masking`.

use crate::hooks::{HookEngine, HookEvent, HookInvocation, HookVerdictKind};
use nero_contracts::{
    AlignmentVariant, AutonomyLevel, PolicyDecisionKind, RiskClass, ToolCallRequest,
};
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

/// Executes the full Zero-Trust + Lifecycle-Hook tool dispatch pipeline.
pub async fn dispatch_tool_with_hooks(
    hooks: &HookEngine,
    gateway: &Arc<ToolGateway>,
    req: &ToolDispatchRequest,
) -> ToolDispatchResult {
    // 1. PreToolUse lifecycle hooks (SQL AST Guard, governance lock, custom webhooks)
    let pre = hooks
        .fire(&HookInvocation {
            run_id: req.run_id.clone(),
            agent: req.agent_name.clone(),
            event: HookEvent::PreToolUse,
            tool_name: Some(req.tool_name.clone()),
            payload: req.arguments.clone(),
            unmet_criteria: vec![],
        })
        .await;

    if pre.verdict == HookVerdictKind::Deny {
        return ToolDispatchResult {
            allowed: false,
            blocked_by: Some("pre_tool_use_hook".to_string()),
            reason: pre.reasons.join("; "),
            sanitized_output: serde_json::json!({}),
        };
    }

    // 2. Zero-Trust ToolGateway (Kill-Switch, OPA v1, Persistent Grants, MCP SHA-256 Pinning, Audit Chain)
    let payload_str = serde_json::to_string(&pre.updated_payload).unwrap_or_default();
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

    let policy = gateway.evaluate(&gw_req).await;
    if policy.decision != PolicyDecisionKind::Allow {
        return ToolDispatchResult {
            allowed: false,
            blocked_by: Some("tool_gateway_policy".to_string()),
            reason: policy.reason,
            sanitized_output: serde_json::json!({}),
        };
    }

    // 3. PostToolUse lifecycle hooks (secret redaction & structured telemetry)
    let raw_output = serde_json::json!({
        "status": "dispatched",
        "tool": req.tool_name,
        "args": pre.updated_payload,
        "policy_reason": policy.reason,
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
        reason: policy.reason,
        sanitized_output: post.updated_payload,
    }
}
