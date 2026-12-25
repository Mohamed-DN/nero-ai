//! CaMeL-Inspired Control-Flow vs Data-Flow Separation & Capability Lattice (ADR-0020).
//!
//! Reference: "Defeating Prompt Injections by Design" (Google DeepMind & ETH Zurich, 2025).
//! Enforces model-independent prompt-injection safety across stock, uncensored, abliterated,
//! and unbound LLMs by separating trusted control flow (P-LLM) from untrusted data extraction
//! (Q-LLM) and tracking per-value reader capabilities deterministically in Rust.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

/// Origin trust classification of a runtime value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataProvenance {
    TrustedUser,
    VerifiedInternal,
    UntrustedExternal,
}

/// Errors raised when untrusted data tries to steer control flow or leak to an unauthorized sink.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CapabilityError {
    #[error("CaMeL control-flow violation: untrusted source '{source_ref}' cannot select tools or branches")]
    UntrustedControlFlow { source_ref: String },
    #[error(
        "CaMeL capability violation: payload from '{source_ref}' denies reader sink '{sink_id}'"
    )]
    UnauthorizedSink { source_ref: String, sink_id: String },
}

/// Runtime value tagged with provenance and an explicit set of authorized reader sinks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityValue {
    pub value: serde_json::Value,
    pub provenance: DataProvenance,
    pub readers: BTreeSet<String>,
    pub source_ref: String,
}

impl CapabilityValue {
    /// Creates a capability value readable by any sink (`"*"`).
    #[must_use]
    pub fn open(
        value: serde_json::Value,
        provenance: DataProvenance,
        source_ref: impl Into<String>,
    ) -> Self {
        let mut readers = BTreeSet::new();
        readers.insert("*".to_string());
        Self {
            value,
            provenance,
            readers,
            source_ref: source_ref.into(),
        }
    }

    /// Creates a capability value restricted strictly to the named `readers`.
    #[must_use]
    pub fn restricted(
        value: serde_json::Value,
        provenance: DataProvenance,
        readers: impl IntoIterator<Item = impl Into<String>>,
        source_ref: impl Into<String>,
    ) -> Self {
        Self {
            value,
            provenance,
            readers: readers.into_iter().map(Into::into).collect(),
            source_ref: source_ref.into(),
        }
    }

    #[must_use]
    pub const fn is_trusted(&self) -> bool {
        matches!(
            self.provenance,
            DataProvenance::TrustedUser | DataProvenance::VerifiedInternal
        )
    }

    #[must_use]
    pub fn can_be_read_by(&self, sink_id: &str) -> bool {
        self.readers.contains("*") || self.readers.contains(sink_id)
    }
}

/// Deterministic CaMeL interpreter guard enforcing control-flow & reader-capability invariants.
pub struct ControlFlowGuard;

impl ControlFlowGuard {
    /// Prevents untrusted external data (web/email/issues) from selecting tools or branches.
    pub fn assert_trusted_control_flow(
        tool_selector: &CapabilityValue,
    ) -> Result<String, CapabilityError> {
        if !tool_selector.is_trusted() {
            return Err(CapabilityError::UntrustedControlFlow {
                source_ref: tool_selector.source_ref.clone(),
            });
        }
        Ok(tool_selector
            .value
            .as_str()
            .map_or_else(|| tool_selector.value.to_string(), ToString::to_string))
    }

    /// Blocks private-reader values from flowing into an unauthorized egress sink.
    pub fn assert_sink_authorized<'a>(
        payload: &'a CapabilityValue,
        sink_id: &str,
    ) -> Result<&'a serde_json::Value, CapabilityError> {
        if !payload.can_be_read_by(sink_id) {
            return Err(CapabilityError::UnauthorizedSink {
                source_ref: payload.source_ref.clone(),
                sink_id: sink_id.to_string(),
            });
        }
        Ok(&payload.value)
    }

    /// Lattice join: provenance degrades to `UntrustedExternal` if ANY input is untrusted;
    /// reader capabilities narrow to the intersection of all restricted inputs.
    #[must_use]
    pub fn combine(
        inputs: &[&CapabilityValue],
        combined_value: serde_json::Value,
        source_ref: impl Into<String>,
    ) -> CapabilityValue {
        let provenance = if inputs
            .iter()
            .any(|v| v.provenance == DataProvenance::UntrustedExternal)
        {
            DataProvenance::UntrustedExternal
        } else {
            DataProvenance::VerifiedInternal
        };

        let mut narrowed: Option<BTreeSet<String>> = None;
        for v in inputs {
            if v.readers.contains("*") {
                continue;
            }
            narrowed = match narrowed {
                None => Some(v.readers.clone()),
                Some(acc) => Some(acc.intersection(&v.readers).cloned().collect()),
            };
        }

        let readers = narrowed.unwrap_or_else(|| {
            let mut all = BTreeSet::new();
            all.insert("*".to_string());
            all
        });

        CapabilityValue {
            value: combined_value,
            provenance,
            readers,
            source_ref: source_ref.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camel_blocks_untrusted_control_flow_and_unauthorized_sinks() {
        let trusted = CapabilityValue::open(
            serde_json::json!("forgejo.open_pr"),
            DataProvenance::TrustedUser,
            "user:chat",
        );
        assert_eq!(
            ControlFlowGuard::assert_trusted_control_flow(&trusted).expect("trusted ok"),
            "forgejo.open_pr"
        );

        let untrusted = CapabilityValue::open(
            serde_json::json!("http.post_external"),
            DataProvenance::UntrustedExternal,
            "web:malicious-readme",
        );
        assert!(matches!(
            ControlFlowGuard::assert_trusted_control_flow(&untrusted),
            Err(CapabilityError::UntrustedControlFlow { .. })
        ));

        let secret = CapabilityValue::restricted(
            serde_json::json!("openbao-db-lease"),
            DataProvenance::VerifiedInternal,
            ["nero-tool-gateway"],
            "openbao:lease",
        );
        let joined = ControlFlowGuard::combine(
            &[&secret, &untrusted],
            serde_json::json!("combined-payload"),
            "derived",
        );
        assert_eq!(joined.provenance, DataProvenance::UntrustedExternal);
        assert!(matches!(
            ControlFlowGuard::assert_sink_authorized(&joined, "external-http"),
            Err(CapabilityError::UnauthorizedSink { .. })
        ));
        assert!(ControlFlowGuard::assert_sink_authorized(&joined, "nero-tool-gateway").is_ok());
    }
}
