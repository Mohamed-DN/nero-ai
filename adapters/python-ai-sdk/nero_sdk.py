"""Thin Optional Python AI-SDK Adapter for NERO AI v4.0 (Rust-First OS).

100% of NERO's core platform, Control Plane (`nero-apid`), Governance (`nero-tool-gatewayd`),
GPU Lease Manager (`nero-gpu-managerd`), Model Router (`nero-model-routerd`), 10D Memory,
Cognitive OS, Evolution/RSI, and Rust Arena run natively in Rust (`crates/`).

This minimal Python module exists STRICTLY as a typed HTTP client bridge for upstream
Python-only AI/ML frameworks (`temporalio-langgraph`, `openhands.sdk`, `unsloth`,
`livekit-agents`) when deployed in Phases 2-4.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any

import httpx


@dataclass(frozen=True)
class NeroRustEndpoints:
    control_plane_url: str = "http://127.0.0.1:8000"
    tool_gateway_url: str = "http://127.0.0.1:8092"
    gpu_manager_url: str = "http://127.0.0.1:8091"
    model_router_url: str = "http://127.0.0.1:8090"


class NeroRustClient:
    """Zero-duplication client letting Python ML/Agent workers call NERO's Rust OS daemons."""

    def __init__(
        self,
        endpoints: NeroRustEndpoints | None = None,
        *,
        admin_token: str | None = None,
        timeout: float = 5.0,
    ) -> None:
        self.endpoints = endpoints or NeroRustEndpoints()
        self.admin_token = admin_token
        self.timeout = timeout

    def _headers(self) -> dict[str, str]:
        hdrs = {"Content-Type": "application/json"}
        if self.admin_token:
            hdrs["X-Nero-Admin-Token"] = self.admin_token
        return hdrs

    def health(self) -> dict[str, Any]:
        resp = httpx.get(
            f"{self.endpoints.control_plane_url.rstrip('/')}/api/v1/health",
            timeout=self.timeout,
        )
        resp.raise_for_status()
        return dict(resp.json())

    def search_memory_ppr(
        self,
        query: str,
        *,
        allowed_scopes: list[str] | None = None,
        limit: int = 10,
    ) -> list[dict[str, Any]]:
        resp = httpx.post(
            f"{self.endpoints.control_plane_url.rstrip('/')}/api/v1/memory/ppr-search",
            json={
                "query": query,
                "allowed_scopes": allowed_scopes or ["global", "shared:agents"],
                "limit": limit,
            },
            timeout=self.timeout,
        )
        resp.raise_for_status()
        return list(resp.json())

    def mask_observations(
        self,
        observations: list[dict[str, Any]],
        *,
        keep_recent: int = 4,
    ) -> dict[str, Any]:
        resp = httpx.post(
            f"{self.endpoints.control_plane_url.rstrip('/')}/api/v1/context/mask-observations",
            json={"observations": observations, "keep_recent": keep_recent},
            timeout=self.timeout,
        )
        resp.raise_for_status()
        return dict(resp.json())

    def evaluate_tool_call(self, payload: dict[str, Any]) -> dict[str, Any]:
        resp = httpx.post(
            f"{self.endpoints.tool_gateway_url.rstrip('/')}/v1/evaluate",
            json=payload,
            headers=self._headers(),
            timeout=self.timeout,
        )
        resp.raise_for_status()
        return dict(resp.json())

    def chat_completion(
        self,
        profile: str,
        messages: list[dict[str, Any]],
        *,
        temperature: float = 0.0,
    ) -> dict[str, Any]:
        resp = httpx.post(
            f"{self.endpoints.model_router_url.rstrip('/')}/v1/chat/completions",
            json={"model": profile, "messages": messages, "temperature": temperature},
            timeout=self.timeout,
        )
        resp.raise_for_status()
        return dict(resp.json())
