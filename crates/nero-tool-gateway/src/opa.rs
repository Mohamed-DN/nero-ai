//! Live HTTP PDP client for Open Policy Agent (OPA v1) enforcing fail-closed evaluation.

use jiff::Timestamp;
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

    /// Builds the exact OPA v1 `input` JSON document including wall-clock `now_ns`
    /// and per-grant `expires_at_ns` so grant expiry always fails closed.
    #[must_use]
    pub fn build_input_payload(
        req: &ToolCallRequest,
        grants: &[PersistentGrant],
        kill_switch: bool,
        autonomy_ceiling: AutonomyLevel,
        pinned_mcp_sha256: Option<&str>,
        now_ns: i64,
    ) -> serde_json::Value {
        let risk_str = risk_to_str(req.risk_class);
        let autonomy_str = autonomy_to_str(req.autonomy);
        let ceiling_str = autonomy_to_str(autonomy_ceiling);

        let grants_json: Vec<serde_json::Value> = grants
            .iter()
            .map(|g| {
                let expires_at_ns = g.expires_at.map(|ts| ts.as_nanosecond() as i64);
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
                    "expires_at_ns": expires_at_ns,
                })
            })
            .collect();

        let elic_mode = req.elicitation_mode.map(|m| match m {
            nero_contracts::McpElicitationMode::Form => "form",
            nero_contracts::McpElicitationMode::Url => "url",
        });

        serde_json::json!({
            "input": {
                "system": {
                    "kill_switch": kill_switch,
                    "autonomy_ceiling": ceiling_str,
                    "now_ns": now_ns,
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
        })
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
        let now_ns = Timestamp::now().as_nanosecond() as i64;
        let payload = Self::build_input_payload(
            req,
            grants,
            kill_switch,
            autonomy_ceiling,
            pinned_mcp_sha256,
            now_ns,
        );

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

#[cfg(test)]
mod tests {
    use super::*;
    use nero_contracts::AlignmentVariant;

    #[test]
    fn opa_payload_includes_wall_clock_now_ns_and_grant_expiry() {
        let req = ToolCallRequest {
            run_id: "r1".to_string(),
            idempotency_key: "k1".to_string(),
            channel: "web".to_string(),
            agent_name: "nero-core".to_string(),
            autonomy: AutonomyLevel::L3,
            allowed_tools: vec!["*".to_string()],
            model_variant: AlignmentVariant::Uncensored,
            tool_name: "sandbox.exec".to_string(),
            risk_class: RiskClass::R2,
            egress: false,
            tainted: false,
            read_private_data: false,
            budget_exceeded: false,
            target_project: "nero-ai".to_string(),
            target_environment: "sandbox".to_string(),
            target_preauthorized: false,
            target_classification: "personal".to_string(),
            risk_tier: None,
            eval_passed: false,
            guardian_passed: false,
            spawn_depth: None,
            child_exceeds_parent_privileges: false,
            mcp_server_id: None,
            mcp_descriptor_sha256: None,
            elicitation_mode: None,
            elicitation_requests_secret: false,
            payload_sha256: "abc".to_string(),
        };
        let exp = Timestamp::from_second(1_700_000_000).expect("ts");
        let grant = PersistentGrant {
            id: "g-exp".to_string(),
            description: "timed grant".to_string(),
            active: true,
            projects: vec!["*".to_string()],
            environments: vec!["*".to_string()],
            agents: vec!["*".to_string()],
            tools: vec!["*".to_string()],
            max_risk_class: RiskClass::R3,
            allow_auto_deploy_low_risk: false,
            allow_dynamic_spawn: false,
            expires_at: Some(exp),
        };
        let payload = OpaHttpClient::build_input_payload(
            &req,
            &[grant],
            false,
            AutonomyLevel::L4,
            None,
            1_800_000_000_000_000_000,
        );
        assert_eq!(
            payload["input"]["system"]["now_ns"],
            1_800_000_000_000_000_000i64
        );
        assert_eq!(
            payload["input"]["grants"][0]["expires_at_ns"],
            1_700_000_000_000_000_000i64
        );
    }
}
