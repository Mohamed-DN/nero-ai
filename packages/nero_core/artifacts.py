"""Temporal Claim-Check Artifact Store (ADR-0021).

Keeps Temporal workflow payloads and LangGraph state transitions far beneath
Temporal's hard 2 MiB payload / 4 MiB gRPC limits by transparently offloading
large blobs (>64 KiB) to SHA-256 content-addressed storage and passing only
tiny integrity-verified `ArtifactRef` pointers through workflow history.
"""

from __future__ import annotations

import hashlib
from datetime import datetime

from pydantic import BaseModel, Field

from .models import utc_now

DEFAULT_OFFLOAD_THRESHOLD_BYTES = 64 * 1024  # 64 KiB (well below Temporal's 2 MiB limit)
TEMPORAL_MAX_INLINE_BYTES = 2 * 1024 * 1024  # 2 MiB hard ceiling


class ArtifactIntegrityError(ValueError):
    """Raised when a dereferenced claim-check blob fails SHA-256 verification."""


class ArtifactRef(BaseModel):
    """Lightweight claim-check pointer safely passed across Temporal workflow boundaries."""

    uri: str
    sha256: str
    size_bytes: int = Field(ge=0)
    content_type: str = "application/octet-stream"
    created_at: datetime = Field(default_factory=utc_now)


class ClaimCheckStore:
    """Content-addressed artifact store backing Temporal & LangGraph claim-check offloading."""

    def __init__(self, threshold_bytes: int = DEFAULT_OFFLOAD_THRESHOLD_BYTES) -> None:
        self.threshold_bytes = threshold_bytes
        self._blobs: dict[str, bytes] = {}

    def put_bytes(
        self,
        data: bytes,
        *,
        content_type: str = "application/octet-stream",
    ) -> ArtifactRef:
        digest = hashlib.sha256(data).hexdigest()
        uri = f"nero-artifact://sha256/{digest}"
        self._blobs[uri] = data
        return ArtifactRef(
            uri=uri,
            sha256=digest,
            size_bytes=len(data),
            content_type=content_type,
        )

    def put_text(self, text: str, *, content_type: str = "text/plain; charset=utf-8") -> ArtifactRef:
        return self.put_bytes(text.encode("utf-8"), content_type=content_type)

    def pack_for_temporal(
        self,
        payload_text: str,
        *,
        content_type: str = "text/plain; charset=utf-8",
    ) -> str | ArtifactRef:
        """Returns inline text if small, or offloads to Claim-Check Ref if above threshold."""
        encoded = payload_text.encode("utf-8")
        if len(encoded) <= self.threshold_bytes:
            return payload_text
        return self.put_bytes(encoded, content_type=content_type)

    def fetch_bytes(self, ref: ArtifactRef) -> bytes:
        if ref.uri not in self._blobs:
            raise KeyError(f"Artifact not found: {ref.uri}")
        raw = self._blobs[ref.uri]
        actual_sha = hashlib.sha256(raw).hexdigest()
        if actual_sha != ref.sha256:
            raise ArtifactIntegrityError(
                f"Artifact SHA-256 mismatch for {ref.uri}: expected {ref.sha256}, got {actual_sha}"
            )
        return raw

    def fetch_text(self, ref: ArtifactRef) -> str:
        return self.fetch_bytes(ref).decode("utf-8")

    def resolve_from_temporal(self, item: str | ArtifactRef) -> str:
        if isinstance(item, ArtifactRef):
            return self.fetch_text(item)
        return item

    def count(self) -> int:
        return len(self._blobs)
