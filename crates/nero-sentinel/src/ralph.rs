//! Hardened RALPH Loop & Cryptographically Pinned Code-as-Data Registry.
//!
//! Combines `DB-AI`'s stateless iterative remediation loop (`past_attempts`,
//! `next_state_hint`, confidence gate, DB-stored runbooks) with `OpenFang` + WASI P2
//! hardening:
//! - ZERO `exec()` / `eval()` on mutable text: every runbook is verified against its
//!   canonical SHA-256 digest before dispatch into a fuel-metered WASI/sandbox runtime.
//! - Deterministic `past_attempts` anti-loop breaker prevents repeating failed actions.
//! - High-risk (`R3+`) actions with `confidence_score < 0.90` auto-downgrade to `EscalateHuman`.
//! - `RiskClass::R5` is unconditionally denied for autonomous execution.
//! - Successful remediations crystallize into reusable Skill Factory candidates (`MemOS` pattern).

use jiff::Timestamp;
use nero_contracts::RiskClass;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::RwLock;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RalphError {
    #[error("runbook '{0}' is not registered in the signed catalog")]
    UnknownRunbook(String),
    #[error("runbook '{0}' failed SHA-256 digest verification (tampering blocked)")]
    DigestMismatch(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRunbook {
    pub name: String,
    pub version: String,
    pub description: String,
    pub risk_class: RiskClass,
    pub read_only: bool,
    /// Deterministic WASI fuel cap (instructions) preventing runaway loops.
    pub wasi_fuel_budget: u64,
    pub timeout_secs: u64,
    /// Canonical script/WASI-component artifact spec pinned by `sha256_digest`.
    pub artifact_body: String,
    pub sha256_digest: String,
    pub approved_by: String,
    pub registered_at: Timestamp,
}

/// Input specification used to construct a SHA-256 signed runbook.
#[derive(Debug, Clone)]
pub struct SignedRunbookDraft {
    pub name: String,
    pub version: String,
    pub description: String,
    pub risk_class: RiskClass,
    pub read_only: bool,
    pub wasi_fuel_budget: u64,
    pub timeout_secs: u64,
    pub artifact_body: String,
    pub approved_by: String,
}

impl SignedRunbook {
    /// Computes canonical SHA-256 over `(name, version, risk_class, artifact_body)`.
    #[must_use]
    pub fn compute_digest(
        name: &str,
        version: &str,
        risk_class: RiskClass,
        artifact_body: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(format!("{name}|{version}|{risk_class:?}|{artifact_body}").as_bytes());
        hex::encode(hasher.finalize())
    }

    /// Creates a newly signed runbook with verified canonical SHA-256 digest.
    #[must_use]
    pub fn from_draft(draft: SignedRunbookDraft) -> Self {
        let sha256_digest = Self::compute_digest(
            &draft.name,
            &draft.version,
            draft.risk_class,
            &draft.artifact_body,
        );
        Self {
            name: draft.name,
            version: draft.version,
            description: draft.description,
            risk_class: draft.risk_class,
            read_only: draft.read_only,
            wasi_fuel_budget: draft.wasi_fuel_budget,
            timeout_secs: draft.timeout_secs,
            artifact_body: draft.artifact_body,
            sha256_digest,
            approved_by: draft.approved_by,
            registered_at: Timestamp::now(),
        }
    }

    #[must_use]
    pub fn verify_integrity(&self) -> bool {
        let expected = Self::compute_digest(
            &self.name,
            &self.version,
            self.risk_class,
            &self.artifact_body,
        );
        expected == self.sha256_digest
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastAttempt {
    pub runbook_name: String,
    pub target: String,
    pub succeeded: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RalphDecisionRequest {
    pub incident_id: String,
    pub target: String,
    pub proposed_runbook: String,
    /// Optional digest asserted by the caller/agent to verify zero rug-pull drift.
    pub expected_sha256: Option<String>,
    pub confidence_score: f64,
    pub rationale: String,
    pub past_attempts: Vec<PastAttempt>,
    pub next_state_hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RalphAction {
    ExecuteSignedRunbook,
    EscalateHuman,
    BlockedLoopDetected,
    BlockedTamperedRunbook,
    BlockedForbiddenRisk,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RalphVerdict {
    pub decision_id: String,
    pub action: RalphAction,
    pub runbook_name: String,
    pub verified_sha256: Option<String>,
    pub wasi_fuel_budget: u64,
    pub risk_class: Option<RiskClass>,
    pub reason: String,
    pub next_state_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrystallizedSkillCandidate {
    pub skill_id: String,
    pub name: String,
    pub source_incident_id: String,
    pub verified_runbook: String,
    pub sha256_digest: String,
    pub summary: String,
    pub crystallized_at: Timestamp,
}

/// Thread-safe Hardened RALPH Decision Engine & Signed Code-as-Data Registry.
pub struct RalphEngine {
    runbooks: RwLock<HashMap<String, SignedRunbook>>,
    high_risk_confidence_floor: f64,
}

impl RalphEngine {
    #[must_use]
    pub fn new(high_risk_confidence_floor: f64) -> Self {
        let engine = Self {
            runbooks: RwLock::new(HashMap::new()),
            high_risk_confidence_floor: high_risk_confidence_floor.clamp(0.5, 0.99),
        };
        engine.seed_builtin_runbooks();
        engine
    }

    fn seed_builtin_runbooks(&self) {
        let drafts = [
            SignedRunbookDraft {
                name: "gather_diagnostics".to_string(),
                version: "1.0.0".to_string(),
                description: "Collects read-only PG18/Oracle lock tree, AWR delta & wait events."
                    .to_string(),
                risk_class: RiskClass::R1,
                read_only: true,
                wasi_fuel_budget: 2_000_000,
                timeout_secs: 30,
                artifact_body: "wasi:nero/dba-diagnostics@1.0.0::collect_snapshot".to_string(),
                approved_by: "admin".to_string(),
            },
            SignedRunbookDraft {
                name: "flush_wal_archive_logs".to_string(),
                version: "1.0.0".to_string(),
                description:
                    "Rotates and compresses verified archived WAL/trace logs inside sandbox/lab."
                        .to_string(),
                risk_class: RiskClass::R2,
                read_only: false,
                wasi_fuel_budget: 5_000_000,
                timeout_secs: 60,
                artifact_body: "wasi:nero/dba-ops@1.0.0::rotate_archived_logs".to_string(),
                approved_by: "admin".to_string(),
            },
            SignedRunbookDraft {
                name: "terminate_idle_blocker".to_string(),
                version: "1.0.0".to_string(),
                description:
                    "Terminates a verified idle-in-transaction blocking PID after lock-tree proof."
                        .to_string(),
                risk_class: RiskClass::R3,
                read_only: false,
                wasi_fuel_budget: 3_000_000,
                timeout_secs: 30,
                artifact_body: "wasi:nero/dba-ops@1.0.0::terminate_idle_blocker".to_string(),
                approved_by: "admin".to_string(),
            },
            SignedRunbookDraft {
                name: "emergency_db_restart".to_string(),
                version: "1.0.0".to_string(),
                description:
                    "Controlled service restart requiring high confidence or human approval."
                        .to_string(),
                risk_class: RiskClass::R4,
                read_only: false,
                wasi_fuel_budget: 4_000_000,
                timeout_secs: 120,
                artifact_body: "wasi:nero/dba-ops@1.0.0::controlled_restart".to_string(),
                approved_by: "admin".to_string(),
            },
        ];
        for draft in drafts {
            let _ = self.register_runbook(SignedRunbook::from_draft(draft));
        }
    }

    pub fn register_runbook(&self, runbook: SignedRunbook) -> Result<(), RalphError> {
        if !runbook.verify_integrity() {
            return Err(RalphError::DigestMismatch(runbook.name));
        }
        self.runbooks
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(runbook.name.clone(), runbook);
        Ok(())
    }

    pub fn list_runbooks(&self) -> Vec<SignedRunbook> {
        let mut items: Vec<SignedRunbook> = self
            .runbooks
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        items.sort_by(|a, b| a.name.cmp(&b.name));
        items
    }

    /// Evaluates a proposed RALPH remediation step with strict deterministic guards.
    #[must_use]
    pub fn decide(&self, req: &RalphDecisionRequest) -> RalphVerdict {
        let decision_id = Uuid::new_v4().to_string();
        let hint = req.next_state_hint.clone().unwrap_or_else(|| {
            format!(
                "Re-verify telemetry on {} after evaluating {}",
                req.target, req.proposed_runbook
            )
        });

        // 1. Deterministic anti-loop guard: never repeat an already-failed (runbook, target)
        let already_failed = req.past_attempts.iter().any(|a| {
            !a.succeeded
                && a.runbook_name == req.proposed_runbook
                && a.target.eq_ignore_ascii_case(&req.target)
        });
        if already_failed {
            return RalphVerdict {
                decision_id,
                action: RalphAction::BlockedLoopDetected,
                runbook_name: req.proposed_runbook.clone(),
                verified_sha256: None,
                wasi_fuel_budget: 0,
                risk_class: None,
                reason: format!(
                    "RALPH anti-loop blocked repeated failed runbook '{}' on '{}'",
                    req.proposed_runbook, req.target
                ),
                next_state_hint: "Select an alternate SOP step or escalate to operator."
                    .to_string(),
            };
        }

        // 2. Signed Code-as-Data lookup & cryptographic SHA-256 verification
        let maybe_rb = self
            .runbooks
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&req.proposed_runbook)
            .cloned();

        let Some(rb) = maybe_rb else {
            return RalphVerdict {
                decision_id,
                action: RalphAction::BlockedTamperedRunbook,
                runbook_name: req.proposed_runbook.clone(),
                verified_sha256: None,
                wasi_fuel_budget: 0,
                risk_class: None,
                reason: format!(
                    "Unregistered runbook '{}' denied (zero arbitrary exec allowed)",
                    req.proposed_runbook
                ),
                next_state_hint: hint,
            };
        };

        let digest_ok = rb.verify_integrity()
            && req
                .expected_sha256
                .as_deref()
                .is_none_or(|exp| exp == rb.sha256_digest);
        if !digest_ok {
            return RalphVerdict {
                decision_id,
                action: RalphAction::BlockedTamperedRunbook,
                runbook_name: rb.name,
                verified_sha256: None,
                wasi_fuel_budget: 0,
                risk_class: Some(rb.risk_class),
                reason: "runbook_sha256_integrity_mismatch".to_string(),
                next_state_hint: "Quarantine runbook and inspect audit trail.".to_string(),
            };
        }

        // 3. Hard R5 invariant
        if rb.risk_class == RiskClass::R5 {
            return RalphVerdict {
                decision_id,
                action: RalphAction::BlockedForbiddenRisk,
                runbook_name: rb.name,
                verified_sha256: Some(rb.sha256_digest),
                wasi_fuel_budget: 0,
                risk_class: Some(rb.risk_class),
                reason: "risk_class_r5_never_autonomous".to_string(),
                next_state_hint: "Requires explicit administrator execution.".to_string(),
            };
        }

        // 4. High-risk confidence gate (R3 / R4 require >= 0.90 confidence)
        let high_risk = matches!(rb.risk_class, RiskClass::R3 | RiskClass::R4);
        if high_risk && req.confidence_score < self.high_risk_confidence_floor {
            return RalphVerdict {
                decision_id,
                action: RalphAction::EscalateHuman,
                runbook_name: rb.name,
                verified_sha256: Some(rb.sha256_digest),
                wasi_fuel_budget: rb.wasi_fuel_budget,
                risk_class: Some(rb.risk_class),
                reason: format!(
                    "Confidence {:.2} below {:.2} gate for {:?}; escalating to operator",
                    req.confidence_score, self.high_risk_confidence_floor, rb.risk_class
                ),
                next_state_hint: "Collect additional read-only diagnostics or await approval."
                    .to_string(),
            };
        }

        RalphVerdict {
            decision_id,
            action: RalphAction::ExecuteSignedRunbook,
            runbook_name: rb.name,
            verified_sha256: Some(rb.sha256_digest),
            wasi_fuel_budget: rb.wasi_fuel_budget,
            risk_class: Some(rb.risk_class),
            reason: format!(
                "Signed runbook verified (fuel={}): {}",
                rb.wasi_fuel_budget, req.rationale
            ),
            next_state_hint: hint,
        }
    }

    /// Crystallizes a verified successful remediation into a Skill Factory candidate.
    pub fn crystallize_skill(
        &self,
        incident_id: &str,
        runbook_name: &str,
        summary: &str,
    ) -> Result<CrystallizedSkillCandidate, RalphError> {
        let rb = self
            .runbooks
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(runbook_name)
            .cloned()
            .ok_or_else(|| RalphError::UnknownRunbook(runbook_name.to_string()))?;
        if !rb.verify_integrity() {
            return Err(RalphError::DigestMismatch(rb.name));
        }
        Ok(CrystallizedSkillCandidate {
            skill_id: Uuid::new_v4().to_string(),
            name: format!("crystallized-{}-remediation", rb.name.replace('_', "-")),
            source_incident_id: incident_id.to_string(),
            verified_runbook: rb.name,
            sha256_digest: rb.sha256_digest,
            summary: summary.to_string(),
            crystallized_at: Timestamp::now(),
        })
    }
}

impl Default for RalphEngine {
    fn default() -> Self {
        Self::new(0.90)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ralph_enforces_confidence_gate_anti_loop_and_digest_pinning() {
        let ralph = RalphEngine::default();

        // Low confidence on R3 -> EscalateHuman
        let esc = ralph.decide(&RalphDecisionRequest {
            incident_id: "inc-1".to_string(),
            target: "pg18-lab".to_string(),
            proposed_runbook: "terminate_idle_blocker".to_string(),
            expected_sha256: None,
            confidence_score: 0.72,
            rationale: "Blocking PID detected".to_string(),
            past_attempts: vec![],
            next_state_hint: None,
        });
        assert_eq!(esc.action, RalphAction::EscalateHuman);

        // High confidence on R3 -> ExecuteSignedRunbook
        let ok = ralph.decide(&RalphDecisionRequest {
            incident_id: "inc-1".to_string(),
            target: "pg18-lab".to_string(),
            proposed_runbook: "terminate_idle_blocker".to_string(),
            expected_sha256: None,
            confidence_score: 0.96,
            rationale: "Confirmed idle blocker via lock tree".to_string(),
            past_attempts: vec![],
            next_state_hint: None,
        });
        assert_eq!(ok.action, RalphAction::ExecuteSignedRunbook);
        assert!(ok.verified_sha256.is_some());

        // Repeated failed attempt -> BlockedLoopDetected
        let loop_blk = ralph.decide(&RalphDecisionRequest {
            incident_id: "inc-1".to_string(),
            target: "pg18-lab".to_string(),
            proposed_runbook: "terminate_idle_blocker".to_string(),
            expected_sha256: None,
            confidence_score: 0.99,
            rationale: "Retry same script".to_string(),
            past_attempts: vec![PastAttempt {
                runbook_name: "terminate_idle_blocker".to_string(),
                target: "pg18-lab".to_string(),
                succeeded: false,
                note: "PID already exited".to_string(),
            }],
            next_state_hint: None,
        });
        assert_eq!(loop_blk.action, RalphAction::BlockedLoopDetected);

        // Tampered expected SHA-256 -> BlockedTamperedRunbook
        let tamper = ralph.decide(&RalphDecisionRequest {
            incident_id: "inc-2".to_string(),
            target: "pg18-lab".to_string(),
            proposed_runbook: "gather_diagnostics".to_string(),
            expected_sha256: Some("0000deadbeef".to_string()),
            confidence_score: 0.99,
            rationale: "Collect snapshot".to_string(),
            past_attempts: vec![],
            next_state_hint: None,
        });
        assert_eq!(tamper.action, RalphAction::BlockedTamperedRunbook);

        // Active Skill Crystallization
        let skill = ralph
            .crystallize_skill("inc-1", "gather_diagnostics", "Fast lock snapshot")
            .expect("crystallize");
        assert!(skill.name.starts_with("crystallized-"));
    }
}
