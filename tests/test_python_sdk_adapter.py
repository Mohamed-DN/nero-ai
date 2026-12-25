"""Tests for the thin optional Python AI-SDK adapter targeting NERO AI v4.0 Rust daemons."""

from __future__ import annotations

from nero_sdk import NeroRustClient, NeroRustEndpoints


def test_python_sdk_adapter_builds_expected_headers_and_endpoints() -> None:
    client = NeroRustClient(
        NeroRustEndpoints(
            control_plane_url="http://127.0.0.1:8000",
            tool_gateway_url="http://127.0.0.1:8092",
            gpu_manager_url="http://127.0.0.1:8091",
            model_router_url="http://127.0.0.1:8090",
        ),
        admin_token="secret-admin",
    )
    headers = client._headers()
    assert headers["X-Nero-Admin-Token"] == "secret-admin"
    assert headers["Content-Type"] == "application/json"
    assert client.endpoints.control_plane_url == "http://127.0.0.1:8000"
