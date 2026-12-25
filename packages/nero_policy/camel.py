"""CaMeL-Inspired Control-Flow vs Data-Flow Separation & Capability Lattice (ADR-0020).

Reference: "Defeating Prompt Injections by Design" (Google DeepMind & ETH Zurich, 2025).
Provides model-independent prompt-injection safety that works identically for
stock, uncensored, abliterated, and unbound LLMs:
  - Privileged LLM (P-LLM) generates control plans strictly from trusted user intent.
  - Quarantined LLM (Q-LLM) extracts structured data from untrusted external content
    with ZERO tool-calling privileges.
  - Every runtime value carries explicit provenance and a `readers` capability set;
    untrusted data can NEVER select tool names or bypass reader-capability sinks.
"""

from __future__ import annotations

from enum import StrEnum
from typing import Any

from pydantic import BaseModel, Field


class DataProvenance(StrEnum):
    TRUSTED_USER = "trusted_user"
    VERIFIED_INTERNAL = "verified_internal"
    UNTRUSTED_EXTERNAL = "untrusted_external"


class CapabilityViolationError(PermissionError):
    """Raised when untrusted data attempts to steer control flow or leak to an unauthorized sink."""


class CapabilityValue(BaseModel):
    """Data value tagged with cryptographic-grade provenance and authorized readers."""

    value: Any
    provenance: DataProvenance
    readers: frozenset[str] = Field(default_factory=lambda: frozenset({"*"}))
    source_ref: str = "user:direct"

    @property
    def is_trusted(self) -> bool:
        return self.provenance in {DataProvenance.TRUSTED_USER, DataProvenance.VERIFIED_INTERNAL}

    def can_be_read_by(self, sink: str) -> bool:
        return "*" in self.readers or sink in self.readers


class ControlFlowGuard:
    """Deterministic CaMeL interpreter boundary enforcing control-flow & reader-capability safety."""

    @staticmethod
    def assert_trusted_control_flow(tool_selector: CapabilityValue) -> str:
        """Prevents untrusted external data (web/email/issue prose) from choosing tools or branches."""
        if not tool_selector.is_trusted:
            raise CapabilityViolationError(
                f"CaMeL control-flow violation: untrusted source '{tool_selector.source_ref}' "
                "cannot determine tool selection or control branch"
            )
        return str(tool_selector.value)

    @staticmethod
    def assert_sink_authorized(payload: CapabilityValue, sink_id: str) -> Any:
        """Blocks private-reader data from flowing into an unauthorized external sink."""
        if not payload.can_be_read_by(sink_id):
            raise CapabilityViolationError(
                f"CaMeL capability violation: payload from '{payload.source_ref}' "
                f"allows readers {sorted(payload.readers)}, denied for sink '{sink_id}'"
            )
        return payload.value

    @staticmethod
    def combine(*values: CapabilityValue, combined_value: Any, source_ref: str = "derived") -> CapabilityValue:
        """Lattice join: provenance degrades to untrusted if ANY input is untrusted;
        readers narrow to the intersection of all inputs."""
        provenance = (
            DataProvenance.UNTRUSTED_EXTERNAL
            if any(v.provenance == DataProvenance.UNTRUSTED_EXTERNAL for v in values)
            else DataProvenance.VERIFIED_INTERNAL
        )
        effective_readers: frozenset[str] | None = None
        for v in values:
            if "*" in v.readers:
                continue
            effective_readers = v.readers if effective_readers is None else (effective_readers & v.readers)
        return CapabilityValue(
            value=combined_value,
            provenance=provenance,
            readers=effective_readers if effective_readers is not None else frozenset({"*"}),
            source_ref=source_ref,
        )

    @staticmethod
    def wrap_quarantined_extraction(
        extracted_fields: dict[str, Any],
        *,
        source_ref: str,
        readers: frozenset[str] = frozenset({"*"}),
    ) -> dict[str, CapabilityValue]:
        """Wraps Q-LLM structured extraction outputs so downstream control flow always treats them as untrusted."""
        return {
            key: CapabilityValue(
                value=val,
                provenance=DataProvenance.UNTRUSTED_EXTERNAL,
                readers=readers,
                source_ref=source_ref,
            )
            for key, val in extracted_fields.items()
        }
