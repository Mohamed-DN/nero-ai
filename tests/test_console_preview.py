"""Unit tests for preview pod reuse validation and truthful sandbox status reporting."""

import io
import json
import sys
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch
from urllib.error import HTTPError

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import console_preview  # noqa: E402


class PreviewHardeningTests(unittest.TestCase):
    def test_start_rejects_reused_egress_pod_when_sandboxed_requested(self):
        with (
            patch.object(console_preview, "owned", return_value=True),
            patch.object(console_preview, "inspect_network_sandbox", return_value=(False, ["podman"])),
            patch.object(console_preview, "has_host_model_env", return_value=True),
        ):
            with self.assertRaises(RuntimeError) as ctx:
                console_preview.start(allow_models=False)
            self.assertIn("destroy", str(ctx.exception))

    def test_start_rejects_reused_internal_pod_when_allow_models_requested(self):
        with (
            patch.object(console_preview, "owned", return_value=True),
            patch.object(
                console_preview,
                "inspect_network_sandbox",
                return_value=(True, [console_preview.NET_INTERNAL]),
            ),
            patch.object(console_preview, "has_host_model_env", return_value=False),
        ):
            with self.assertRaises(RuntimeError) as ctx:
                console_preview.start(allow_models=True)
            self.assertIn("--allow-models", str(ctx.exception))

    def test_ready_never_reports_sandboxed_when_network_has_egress(self):
        html_bytes = (ROOT / "crates/nero-control-plane/src/static/index.html").read_bytes()

        class FakeResp:
            def __init__(self, body: bytes):
                self._buf = io.BytesIO(body)

            def read(self):
                return self._buf.read()

            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

        def fake_open(req, timeout=4):
            if isinstance(req, str):
                raise HTTPError(req, 401, "Unauthorized", {}, None)
            url = req.full_url
            if url.endswith("/api/v1/persistence/status"):
                return FakeResp(json.dumps({"connected": True, "write_errors_total": 0}).encode())
            if url.endswith("/api/v1/overview"):
                return FakeResp(
                    json.dumps(
                        {
                            "governance": {
                                "postgres_connected": True,
                                "valkey_connected": True,
                                "opa_connected": True,
                                "admin_auth_enabled": True,
                            }
                        }
                    ).encode()
                )
            return FakeResp(html_bytes)

        buf = io.StringIO()
        with (
            patch.object(console_preview, "preview_token", return_value="tok123"),
            patch.object(console_preview.http, "open", side_effect=fake_open),
            patch.object(console_preview, "inspect_network_sandbox", return_value=(False, ["podman"])),
            redirect_stdout(buf),
        ):
            console_preview.ready()

        out = buf.getvalue()
        self.assertIn("NOT network-sandboxed", out)
        self.assertNotIn("authenticated + network-sandboxed", out)


if __name__ == "__main__":
    unittest.main()
