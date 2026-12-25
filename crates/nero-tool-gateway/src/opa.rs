//! Live HTTP PDP client for Open Policy Agent (OPA v1) enforcing fail-closed evaluation.

use nero_contracts::{
    AutonomyLevel, PersistentGrant, PolicyDecisionKind, RiskClass, ToolCallRequest,
};
use serde::Deserialize;
use std::time::Duration;

/// Live OPA v1 HTTP client (`POST /v1/data/nero/tools`).
#[derive(Debug, Clone)]
pub struct OpaHttpClient {
    endpoint_url: String,
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct OpaEnvelope {
    result: Option<OpaResult>,
}

#[derive(Debug, Deserialize)]
struct OpaResult {
    decision: String,
    reason: String,
}

impl OpaHttpClient {
    /// Creates an OPA HTTP client targeting e.g. `http://127.0.0.1:8181/v1/data/nero/tools`.
    #[must_use]
    pub fn new(endpoint_url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            endpoint_url: endpoint_url.into(),
            http,
        }
    }

    /// Evaluates a request against live OPA v1; fails closed (`Deny`) on transport or parse error.
    pub async fn evaluate(
        &self,
        req: &ToolCallRequest,
        grants: &[PersistentGrant],
        kill_switch: bool,
        autonomy_ceiling: AutonomyLevel,
        pinned_mcp_sha256: Option<&str>,
    ) -> (PolicyDecisionKind, String) {
        let risk_str = risk_to_str(req.risk_class);
        let autonomy_str = autonomy_to_str(req.autonomy);
        let ceiling_str = autonomy_to_str(autonomy_ceiling);

        let grants_json: Vec<serde_json::Value> = grants
            .iter()
            .map(|g| {
                serde_json::json!({
                    "id": g.id,
                    "active": g.active,
                    "projects": g.projects,
                    "environments": g.environments,
                    "agents": g.agents,
                    "tools": g.tools,
                    "max_risk_class": risk_to_str(g.max_risk_class),
                    "allow_auto_deploy_low_risk": g.allow_auto_deploy_low_risk,
                    "allow_dynamic_spawn": g.allow_dynamic_spawn,
                })
            })
            .collect();

        let elic_mode = req.elicitation_mode.map(|m| match m {
            nero_contracts::McpElicitationMode::Form => "form",
            nero_contracts::McpElicitationMode::Url => "url",
        });

        let payload = serde_json::json!({
            "input": {
                "system": {
                    "kill_switch": kill_switch,
                    "autonomy_ceiling": ceiling_str,
                },
                "channel": req.channel,
                "grants": grants_json,
                "agent": {
                    "name": req.agent_name,
                    "autonomy": autonomy_str,
                    "allowed_tools": req.allowed_tools,
                },
                "run": {
                    "tainted": req.tainted,
                    "read_private_data": req.read_private_data,
                    "budget_exceeded": req.budget_exceeded,
                },
                "target": {
                    "project": req.target_project,
                    "environment": req.target_environment,
                    "preauthorized": req.target_preauthorized,
                    "classification": req.target_classification,
                },
                "action": {
                    "tool_name": req.tool_name,
                    "risk_class": risk_str,
                    "egress": req.egress,
                    "risk_tier": req.risk_tier,
                    "eval_passed": req.eval_passed,
                    "guardian_passed": req.guardian_passed,
                    "spawn_depth": req.spawn_depth.unwrap_or(0),
                    "child_exceeds_parent_privileges": req.child_exceeds_parent_privileges,
                    "mcp_pinned_sha256": pinned_mcp_sha256.unwrap_or(""),
                    "mcp_descriptor_sha256": req.mcp_descriptor_sha256.as_deref().unwrap_or(""),
                    "elicitation_mode": elic_mode.unwrap_or(""),
                    "elicitation_requests_secret": req.elicitation_requests_secret,
                }
            }
        });

        let response = match self
            .http
            .post(&self.endpoint_url)
            .json(&payload)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp,
            _ => return (PolicyDecisionKind::Deny, "opa_pdp_unreachable".to_string()),
        };

        let envelope: OpaEnvelope = match response.json().await {
            Ok(env) => env,
            Err(_) => {
                return (
                    PolicyDecisionKind::Deny,
                    "opa_pdp_invalid_response".to_string(),
                )
            }
        };

        match envelope.result {
            Some(res) => {
                let kind = match res.decision.as_str() {
                    "allow" => PolicyDecisionKind::Allow,
                    "require_approval" => PolicyDecisionKind::RequireApproval,
                    _ => PolicyDecisionKind::Deny,
                };
                (kind, res.reason)
            }
            None => (PolicyDecisionKind::Deny, "opa_pdp_empty_result".to_string()),
        }
    }
}

fn risk_to_str(risk: RiskClass) -> &'static str {
    match risk {
        RiskClass::R0 => "R0",
        RiskClass::R1 => "R1",
        RiskClass::R2 => "R2",
        RiskClass::R3 => "R3",
        RiskClass::R4 => "R4",
        RiskClass::R5 => "R5",
    }
}

fn autonomy_to_str(level: AutonomyLevel) -> &'static str {
    match level {
        AutonomyLevel::L0 => "L0",
        AutonomyLevel::L1 => "L1",
        AutonomyLevel::L2 => "L2",
        AutonomyLevel::L3 => "L3",
        AutonomyLevel::L4 => "L4",
    }
}
