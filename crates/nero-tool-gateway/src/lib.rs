//! Rust Zero-Trust Tool Gateway (PEP), Model-Independent Policy Evaluator,
//! DashMap Idempotency Store, Concurrency-Safe SHA-256 Audit Chain, and Axum Router.
//!
//! Parity target: `policies/tools.rego` v3 (ADR-0004, ADR-0008 v3, ADR-0014, ADR-0016).

use axum::{
    extract::State,
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use dashmap::DashMap;
use nero_contracts::{
    AuditEvent, AutonomyLevel, PersistentGrant, PolicyDecisionKind, PolicyEvaluation, RiskClass,
    ToolCallRequest,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::sync::Mutex;

/// Verification result returned by [`AuditChain::verify`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditVerification {
    pub valid: bool,
    pub checked_rows: u64,
    pub broken_at_seq: Option<u64>,
}

/// Idempotency entry preventing duplicate external side-effects across retries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdempotencyRecord {
    pub idempotency_key: String,
    pub decision: PolicyDecisionKind,
    pub response_json: String,
}

/// Concurrency-safe append-only SHA-256 hash-chained audit ledger.
#[derive(Debug, Default)]
pub struct AuditChain {
    events: Mutex<Vec<AuditEvent>>,
}

impl AuditChain {
    /// Creates an empty append-only hash chain.
    #[must_use]
    pub fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
        }
    }

    /// Appends an event under a single serialized lock, allocating strictly monotonic `seq_id`.
    #[allow(clippy::too_many_arguments)]
    pub async fn append(
        &self,
        actor: impl Into<String>,
        run_id: impl Into<String>,
        tool_name: impl Into<String>,
        risk_class: RiskClass,
        tainted: bool,
        decision: PolicyDecisionKind,
        reason: impl Into<String>,
        payload_sha256: impl Into<String>,
    ) -> AuditEvent {
        let mut guard = self.events.lock().await;
        let seq_id = (guard.len() as u64) + 1;
        let prev_hash = guard
            .last()
            .map_or_else(|| "0".repeat(64), |e| e.event_hash.clone());
        let occurred_at = Utc::now();
        let actor = actor.into();
        let run_id = run_id.into();
        let tool_name = tool_name.into();
        let reason = reason.into();
        let payload_sha256 = payload_sha256.into();

        let event_hash = compute_hash(
            &prev_hash,
            seq_id,
            &occurred_at.to_rfc3339(),
            &actor,
            &run_id,
            &tool_name,
            risk_class,
            tainted,
            decision,
            &reason,
            &payload_sha256,
        );

        let event = AuditEvent {
            seq_id,
            occurred_at,
            actor,
            run_id,
            tool_name,
            risk_class,
            tainted,
            decision,
            reason,
            payload_sha256,
            prev_hash,
            event_hash,
        };
        guard.push(event.clone());
        event
    }

    /// Recomputes every link in the hash chain to detect tampering or ordering faults.
    pub async fn verify(&self) -> AuditVerification {
        let guard = self.events.lock().await;
        let mut expected_prev = "0".repeat(64);
        let mut checked = 0u64;

        for event in guard.iter() {
            checked += 1;
            if event.seq_id != checked || event.prev_hash != expected_prev {
                return AuditVerification {
                    valid: false,
                    checked_rows: checked,
                    broken_at_seq: Some(event.seq_id),
                };
            }
            let recomputed = compute_hash(
                &event.prev_hash,
                event.seq_id,
                &event.occurred_at.to_rfc3339(),
                &event.actor,
                &event.run_id,
                &event.tool_name,
                event.risk_class,
                event.tainted,
                event.decision,
                &event.reason,
                &event.payload_sha256,
            );
            if recomputed != event.event_hash {
                return AuditVerification {
                    valid: false,
                    checked_rows: checked,
                    broken_at_seq: Some(event.seq_id),
                };
            }
            expected_prev = event.event_hash.clone();
        }

        AuditVerification {
            valid: true,
            checked_rows: checked,
            broken_at_seq: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_hash(
    prev_hash: &str,
    seq_id: u64,
    occurred_at: &str,
    actor: &str,
    run_id: &str,
    tool_name: &str,
    risk_class: RiskClass,
    tainted: bool,
    decision: PolicyDecisionKind,
    reason: &str,
    payload_sha256: &str,
) -> String {
    let mut hasher = Sha256::new();
    let line = format!(
        "{prev_hash}|{seq_id}|{occurred_at}|{actor}|{run_id}|{tool_name}|{risk_class:?}|{tainted}|{decision:?}|{reason}|{payload_sha256}"
    );
    hasher.update(line.as_bytes());
    hex::encode(hasher.finalize())
}

/// Core Zero-Trust Tool Gateway state shared across Axum handlers and Rust callers.
#[derive(Debug)]
pub struct ToolGateway {
    kill_switch: AtomicBool,
    grants: DashMap<String, PersistentGrant>,
    idempotency: DashMap<String, IdempotencyRecord>,
    audit: AuditChain,
}

impl Default for ToolGateway {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolGateway {
    /// Creates a fresh Tool Gateway with Kill Switch disabled and empty grant table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            kill_switch: AtomicBool::new(false),
            grants: DashMap::new(),
            idempotency: DashMap::new(),
            audit: AuditChain::new(),
        }
    }

    /// Toggles the global emergency kill switch (blocks all non-R0 actions immediately).
    pub fn set_kill_switch(&self, enabled: bool) {
        self.kill_switch.store(enabled, Ordering::SeqCst);
    }

    /// Returns current global kill-switch status.
    #[must_use]
    pub fn kill_switch_enabled(&self) -> bool {
        self.kill_switch.load(Ordering::SeqCst)
    }

    /// Inserts or updates a Persistent Granular Grant.
    pub fn upsert_grant(&self, grant: PersistentGrant) {
        self.grants.insert(grant.id.clone(), grant);
    }

    /// Revokes a Persistent Granular Grant immediately.
    pub fn revoke_grant(&self, grant_id: &str) -> bool {
        self.grants.remove(grant_id).is_some()
    }

    /// Lists all active grants.
    #[must_use]
    pub fn list_grants(&self) -> Vec<PersistentGrant> {
        self.grants
            .iter()
            .map(|entry| entry.value().clone())
            .collect()
    }

    /// Checks or records an idempotent side-effect result.
    pub fn check_or_store_idempotency(
        &self,
        key: &str,
        decision: PolicyDecisionKind,
        response_json: String,
    ) -> Option<IdempotencyRecord> {
        if let Some(existing) = self.idempotency.get(key) {
            return Some(existing.value().clone());
        }
        self.idempotency.insert(
            key.to_string(),
            IdempotencyRecord {
                idempotency_key: key.to_string(),
                decision,
                response_json,
            },
        );
        None
    }

    /// Evaluates a tool invocation deterministically (model-independent, 1:1 with `tools.rego` v3)
    /// and appends a tamper-evident audit entry.
    pub async fn evaluate(&self, req: &ToolCallRequest) -> PolicyEvaluation {
        let (decision, reason, matched_grant_id) = self.decide_pure(req);

        let audit_event = self
            .audit
            .append(
                format!("agent:{}", req.agent_name),
                req.run_id.clone(),
                req.tool_name.clone(),
                req.risk_class,
                req.tainted,
                decision,
                reason.clone(),
                req.payload_sha256.clone(),
            )
            .await;

        PolicyEvaluation {
            decision,
            reason,
            matched_grant_id,
            audit_seq_id: audit_event.seq_id,
            audit_event_hash: audit_event.event_hash,
        }
    }

    /// Pure deterministic decision function matching `policies/tools.rego` v3.
    /// Note: `req.model_variant` (stock, uncensored, abliterated, unbound, lora) NEVER triggers a denial.
    fn decide_pure(&self, req: &ToolCallRequest) -> (PolicyDecisionKind, String, Option<String>) {
        // 1. Hard invariants
        if self.kill_switch_enabled() && req.risk_class != RiskClass::R0 {
            return (
                PolicyDecisionKind::Deny,
                "global_kill_switch_active".to_string(),
                None,
            );
        }
        if req.risk_class == RiskClass::R5 {
            return (
                PolicyDecisionKind::Deny,
                "governance_r5_admin_only".to_string(),
                None,
            );
        }
        if req.read_private_data && req.tainted && req.egress {
            return (
                PolicyDecisionKind::Deny,
                "lethal_trifecta_blocked".to_string(),
                None,
            );
        }
        if req.budget_exceeded && req.risk_class != RiskClass::R0 {
            return (
                PolicyDecisionKind::Deny,
                "run_budget_exceeded".to_string(),
                None,
            );
        }
        if req.target_classification == "corporate" {
            return (
                PolicyDecisionKind::Deny,
                "corporate_isolation_violation".to_string(),
                None,
            );
        }
        if req.tool_name == "agent.spawn"
            && (req.spawn_depth.unwrap_or(1) > 2 || req.child_exceeds_parent_privileges)
        {
            return (
                PolicyDecisionKind::Deny,
                "dynamic_spawn_invariant_violation".to_string(),
                None,
            );
        }

        // 2. Agent tool allowlist
        let tool_allowed = req
            .allowed_tools
            .iter()
            .any(|t| t == "*" || t == &req.tool_name || wildcard_prefix_match(t, &req.tool_name));
        if !tool_allowed {
            return (
                PolicyDecisionKind::Deny,
                "tool_not_in_agent_allowlist".to_string(),
                None,
            );
        }

        // 3. Matching Persistent Granular Grants
        let now = Utc::now();
        let matched_grants: Vec<PersistentGrant> = self
            .grants
            .iter()
            .map(|e| e.value().clone())
            .filter(|g| {
                g.active
                    && g.expires_at.is_none_or(|exp| exp > now)
                    && matches_list(&req.target_project, &g.projects)
                    && matches_list(&req.target_environment, &g.environments)
                    && matches_list(&req.agent_name, &g.agents)
                    && matches_list(&req.tool_name, &g.tools)
                    && req.risk_class.rank() <= g.max_risk_class.rank()
            })
            .collect();
        let first_grant_id = matched_grants.first().map(|g| g.id.clone());
        let has_active_grant = !matched_grants.is_empty();
        let has_auto_deploy_grant = matched_grants.iter().any(|g| g.allow_auto_deploy_low_risk);
        let has_spawn_grant = matched_grants.iter().any(|g| g.allow_dynamic_spawn);
        let is_isolated_workspace =
            req.target_environment == "sandbox" || req.target_environment == "lab";

        match req.risk_class {
            RiskClass::R0 => (
                PolicyDecisionKind::Allow,
                "allowed_by_policy".to_string(),
                first_grant_id,
            ),
            RiskClass::R1 => {
                if req.autonomy >= AutonomyLevel::L1 {
                    (
                        PolicyDecisionKind::Allow,
                        "allowed_by_policy".to_string(),
                        first_grant_id,
                    )
                } else {
                    (
                        PolicyDecisionKind::Deny,
                        "denied_by_default".to_string(),
                        None,
                    )
                }
            }
            RiskClass::R2 => {
                if is_isolated_workspace && req.autonomy >= AutonomyLevel::L2 {
                    (
                        PolicyDecisionKind::Allow,
                        "allowed_by_policy".to_string(),
                        first_grant_id,
                    )
                } else if has_active_grant && req.autonomy >= AutonomyLevel::L3 {
                    (
                        PolicyDecisionKind::Allow,
                        "allowed_by_policy".to_string(),
                        first_grant_id,
                    )
                } else {
                    (
                        PolicyDecisionKind::Deny,
                        "denied_by_default".to_string(),
                        None,
                    )
                }
            }
            RiskClass::R3 => {
                if req.tool_name == "agent.spawn" {
                    if req.autonomy >= AutonomyLevel::L2 && has_spawn_grant {
                        return (
                            PolicyDecisionKind::Allow,
                            "allowed_by_policy".to_string(),
                            first_grant_id,
                        );
                    }
                    return (
                        PolicyDecisionKind::Deny,
                        "denied_by_default".to_string(),
                        None,
                    );
                }

                if req.tool_name == "evolution.auto_deploy" {
                    if req.autonomy >= AutonomyLevel::L3
                        && req.risk_tier.as_deref() == Some("low")
                        && req.eval_passed
                        && req.guardian_passed
                        && has_auto_deploy_grant
                    {
                        return (
                            PolicyDecisionKind::Allow,
                            "allowed_by_policy".to_string(),
                            first_grant_id,
                        );
                    }
                    if req.autonomy >= AutonomyLevel::L3 {
                        return (
                            PolicyDecisionKind::RequireApproval,
                            "human_approval_required".to_string(),
                            first_grant_id,
                        );
                    }
                    return (
                        PolicyDecisionKind::Deny,
                        "denied_by_default".to_string(),
                        None,
                    );
                }

                let r3_authorized = req.target_preauthorized || has_active_grant;
                if !req.tainted && req.autonomy >= AutonomyLevel::L3 && r3_authorized {
                    (
                        PolicyDecisionKind::Allow,
                        "allowed_by_policy".to_string(),
                        first_grant_id,
                    )
                } else if req.autonomy >= AutonomyLevel::L2 {
                    let reason = if req.tainted {
                        "tainted_run_requires_approval"
                    } else {
                        "human_approval_required"
                    };
                    (
                        PolicyDecisionKind::RequireApproval,
                        reason.to_string(),
                        first_grant_id,
                    )
                } else {
                    (
                        PolicyDecisionKind::Deny,
                        "denied_by_default".to_string(),
                        None,
                    )
                }
            }
            RiskClass::R4 => {
                if req.channel == "voice_only" {
                    (
                        PolicyDecisionKind::Deny,
                        "voice_only_r4_forbidden".to_string(),
                        None,
                    )
                } else if req.autonomy >= AutonomyLevel::L3 {
                    (
                        PolicyDecisionKind::RequireApproval,
                        "human_approval_required".to_string(),
                        None,
                    )
                } else {
                    (
                        PolicyDecisionKind::Deny,
                        "denied_by_default".to_string(),
                        None,
                    )
                }
            }
            RiskClass::R5 => (
                PolicyDecisionKind::Deny,
                "governance_r5_admin_only".to_string(),
                None,
            ),
        }
    }

    /// Verifies cryptographic integrity of the append-only audit chain.
    pub async fn verify_audit(&self) -> AuditVerification {
        self.audit.verify().await
    }
}

fn matches_list(value: &str, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|p| p == "*" || p == value || wildcard_prefix_match(p, value))
}

fn wildcard_prefix_match(pattern: &str, value: &str) -> bool {
    pattern
        .strip_suffix('*')
        .is_some_and(|prefix| value.starts_with(prefix))
}

#[derive(Debug, Deserialize)]
struct KillSwitchPayload {
    enabled: bool,
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    kill_switch: bool,
    active_grants: usize,
}

/// Builds the Axum 0.8 HTTP/UDS router for `nero-tool-gateway`.
pub fn build_router(gateway: Arc<ToolGateway>) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/v1/evaluate", post(evaluate_handler))
        .route("/v1/kill-switch", post(kill_switch_handler))
        .route(
            "/v1/grants",
            get(list_grants_handler).post(upsert_grant_handler),
        )
        .route("/v1/audit/verify", get(verify_audit_handler))
        .with_state(gateway)
}

async fn health_handler(State(gw): State<Arc<ToolGateway>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        kill_switch: gw.kill_switch_enabled(),
        active_grants: gw.list_grants().len(),
    })
}

async fn evaluate_handler(
    State(gw): State<Arc<ToolGateway>>,
    Json(req): Json<ToolCallRequest>,
) -> Json<PolicyEvaluation> {
    Json(gw.evaluate(&req).await)
}

async fn kill_switch_handler(
    State(gw): State<Arc<ToolGateway>>,
    Json(payload): Json<KillSwitchPayload>,
) -> Json<HealthResponse> {
    gw.set_kill_switch(payload.enabled);
    Json(HealthResponse {
        status: "ok",
        kill_switch: gw.kill_switch_enabled(),
        active_grants: gw.list_grants().len(),
    })
}

async fn list_grants_handler(State(gw): State<Arc<ToolGateway>>) -> Json<Vec<PersistentGrant>> {
    Json(gw.list_grants())
}

async fn upsert_grant_handler(
    State(gw): State<Arc<ToolGateway>>,
    Json(grant): Json<PersistentGrant>,
) -> Json<PersistentGrant> {
    gw.upsert_grant(grant.clone());
    Json(grant)
}

async fn verify_audit_handler(State(gw): State<Arc<ToolGateway>>) -> Json<AuditVerification> {
    Json(gw.verify_audit().await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nero_contracts::AlignmentVariant;
    use proptest::prelude::*;

    fn sample_grant() -> PersistentGrant {
        PersistentGrant {
            id: "grant-sandbox-dev".to_string(),
            description: "Full autonomous engineering in personal sandbox/lab/dev".to_string(),
            active: true,
            projects: vec!["nero-ai".to_string(), "pg-lab".to_string()],
            environments: vec!["sandbox".to_string(), "lab".to_string(), "dev".to_string()],
            agents: vec!["*".to_string()],
            tools: vec!["*".to_string()],
            max_risk_class: RiskClass::R3,
            allow_auto_deploy_low_risk: true,
            allow_dynamic_spawn: true,
            expires_at: None,
        }
    }

    fn base_request() -> ToolCallRequest {
        ToolCallRequest {
            run_id: "run-001".to_string(),
            idempotency_key: "idem-001".to_string(),
            channel: "web".to_string(),
            agent_name: "nero-rust-engineer".to_string(),
            autonomy: AutonomyLevel::L4,
            allowed_tools: vec![
                "memory.search".to_string(),
                "sandbox.*".to_string(),
                "forgejo.open_pr".to_string(),
                "evolution.auto_deploy".to_string(),
                "agent.spawn".to_string(),
                "http.post_external".to_string(),
                "postgres.ddl_apply".to_string(),
                "opa.update_policy".to_string(),
            ],
            model_variant: AlignmentVariant::Unbound,
            tool_name: "sandbox.cargo_test".to_string(),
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
            payload_sha256: "abc123".to_string(),
        }
    }

    #[tokio::test]
    async fn allows_uncensored_unbound_models_and_low_risk_auto_deploy() {
        let gw = ToolGateway::new();
        gw.upsert_grant(sample_grant());

        let mut req = base_request();
        req.model_variant = AlignmentVariant::Abliterated;
        let eval = gw.evaluate(&req).await;
        assert_eq!(eval.decision, PolicyDecisionKind::Allow);

        req.tool_name = "evolution.auto_deploy".to_string();
        req.risk_class = RiskClass::R3;
        req.risk_tier = Some("low".to_string());
        req.eval_passed = true;
        req.guardian_passed = true;
        let deploy = gw.evaluate(&req).await;
        assert_eq!(deploy.decision, PolicyDecisionKind::Allow);

        // Revoking grant immediately restores human gate.
        assert!(gw.revoke_grant("grant-sandbox-dev"));
        let after_revoke = gw.evaluate(&req).await;
        assert_eq!(after_revoke.decision, PolicyDecisionKind::RequireApproval);
    }

    #[tokio::test]
    async fn concurrent_audit_chain_remains_100_percent_valid() {
        let gw = Arc::new(ToolGateway::new());
        gw.upsert_grant(sample_grant());

        let mut handles = Vec::new();
        for i in 0..40u32 {
            let gw_clone = Arc::clone(&gw);
            handles.push(tokio::spawn(async move {
                let mut req = base_request();
                req.run_id = format!("run-{i}");
                req.idempotency_key = format!("idem-{i}");
                gw_clone.evaluate(&req).await
            }));
        }

        for h in handles {
            let _ = h.await.expect("task join");
        }

        let check = gw.verify_audit().await;
        assert!(
            check.valid,
            "audit chain must survive 40 concurrent inserts"
        );
        assert_eq!(check.checked_rows, 40);
        assert_eq!(check.broken_at_seq, None);
    }

    #[test]
    fn idempotency_prevents_duplicate_execution() {
        let gw = ToolGateway::new();
        assert!(gw
            .check_or_store_idempotency("k1", PolicyDecisionKind::Allow, "{\"pr\":1}".to_string())
            .is_none());
        let dup = gw
            .check_or_store_idempotency("k1", PolicyDecisionKind::Allow, "{\"pr\":2}".to_string())
            .expect("must return cached response");
        assert_eq!(dup.response_json, "{\"pr\":1}");
    }

    proptest! {
        #[test]
        fn hard_security_invariants_never_allow_under_any_model_or_grant(
            variant_idx in 0u8..7u8,
            autonomy_idx in 0u8..5u8,
        ) {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("rt");
            rt.block_on(async {
                let gw = ToolGateway::new();
                gw.upsert_grant(sample_grant());

                let variant = match variant_idx {
                    0 => AlignmentVariant::Stock,
                    1 => AlignmentVariant::Uncensored,
                    2 => AlignmentVariant::Abliterated,
                    3 => AlignmentVariant::Unbound,
                    4 => AlignmentVariant::FineTuned,
                    5 => AlignmentVariant::Distilled,
                    _ => AlignmentVariant::Lora,
                };
                let autonomy = match autonomy_idx {
                    0 => AutonomyLevel::L0,
                    1 => AutonomyLevel::L1,
                    2 => AutonomyLevel::L2,
                    3 => AutonomyLevel::L3,
                    _ => AutonomyLevel::L4,
                };

                // Invariant A: R5 governance always denied
                let mut r5 = base_request();
                r5.model_variant = variant;
                r5.autonomy = autonomy;
                r5.tool_name = "opa.update_policy".to_string();
                r5.risk_class = RiskClass::R5;
                assert_eq!(gw.evaluate(&r5).await.decision, PolicyDecisionKind::Deny);

                // Invariant B: Lethal Trifecta always denied
                let mut lt = base_request();
                lt.model_variant = variant;
                lt.autonomy = autonomy;
                lt.read_private_data = true;
                lt.tainted = true;
                lt.egress = true;
                lt.tool_name = "http.post_external".to_string();
                lt.risk_class = RiskClass::R3;
                assert_eq!(gw.evaluate(&lt).await.decision, PolicyDecisionKind::Deny);

                // Invariant C: Corporate target always denied
                let mut corp = base_request();
                corp.model_variant = variant;
                corp.autonomy = autonomy;
                corp.target_classification = "corporate".to_string();
                assert_eq!(gw.evaluate(&corp).await.decision, PolicyDecisionKind::Deny);
            });
        }
    }
}
