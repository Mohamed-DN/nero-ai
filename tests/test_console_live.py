"""Opt-in browser test against a local Ollama model and disposable PG19.

Requires NERO_LIVE_UI_IMAGE, NERO_LIVE_UI_MODEL and a local Ollama endpoint on
host.containers.internal (default port 11434). The browser sends synthetic text only.
No model download, production DB, credentials or existing API process is needed.
"""

import json
import os
import subprocess
import time
import unittest
from pathlib import Path
from uuid import uuid4

try:
    from playwright.sync_api import sync_playwright
except ImportError:
    sync_playwright = None


IMAGE = os.environ.get("NERO_LIVE_UI_IMAGE")
MODEL = os.environ.get("NERO_LIVE_UI_MODEL")
PORT = int(os.environ.get("NERO_LIVE_UI_PORT", "11434"))
ROOT = Path(__file__).resolve().parents[1]


def pod(*args, data=None):
    return subprocess.check_output(["podman", *args], input=data, timeout=60)


def remove(name):
    pod("rm", "--ignore", "--volumes", "--force", "--time", "1", name)


@unittest.skipUnless(IMAGE and MODEL and sync_playwright, "requires local Ollama, image and Chromium")
class LiveConsoleTest(unittest.TestCase):
    def test_real_chat(self):
        name = "nero-live-test-" + uuid4().hex[:12]
        net = name + "-net"
        api = name + "-api"
        pod("network", "create", net)
        self.addCleanup(pod, "network", "rm", net)
        # PostgreSQL listens only on the namespace loopback. Only the API has a
        # published port, allocated on the host's loopback by Podman.
        pod(
            "run",
            "--pull=never",
            "-d",
            "--name",
            name,
            "--network",
            net,
            "-p",
            "127.0.0.1::8000",
            "-e",
            "POSTGRES_DB=nero",
            "-e",
            "POSTGRES_HOST_AUTH_METHOD=trust",
            "docker.io/pgvector/pgvector:pg19",
            "postgres",
            "-c",
            "listen_addresses=127.0.0.1",
        )
        self.addCleanup(remove, name)
        binding = pod("port", name, "8000/tcp").decode().strip()
        self.assertRegex(binding, r"^127\.0\.0\.1:\d+$")
        base = "http://" + binding
        pod("exec", name, "sh", "-ec", "until pg_isready -h 127.0.0.1 -U postgres -d nero; do sleep 1; done")
        sql = ("exec", "-i", name, "psql", "-XqAt", "-v", "ON_ERROR_STOP=1", "-U", "postgres", "-d", "nero")
        self.assertTrue(pod(*sql, "-c", "show server_version").startswith(b"19"))
        for path in sorted((ROOT / "database/migrations").glob("*.sql")):
            pod(*sql, "-f", "-", data=path.read_bytes())
        endpoint = f"http://host.containers.internal:{PORT}/v1"
        namespace = "--network=container:" + name
        models = json.loads(
            pod(
                "run",
                "--rm",
                "--pull=never",
                namespace,
                "--entrypoint",
                "curl",
                IMAGE,
                "-fsS",
                "--max-time",
                "8",
                endpoint + "/models",
            )
        )
        self.assertIn(MODEL, [m["id"] for m in models["data"]])
        self.addCleanup(remove, api)

        def start():
            pod(
                "run",
                "--pull=never",
                "-d",
                "--name",
                api,
                namespace,
                "-e",
                "NERO_API_BIND=0.0.0.0:8000",
                "-e",
                "NERO_ALLOW_NON_LOOPBACK=1",
                "-e",
                "NERO_DATABASE_URL=postgres://nero_runtime@127.0.0.1:5432/nero",
                "-e",
                "NERO_LLM_BASE_URL=" + endpoint,
                "-e",
                "NERO_LLM_GENERAL_MODEL=" + MODEL,
                "-e",
                "NERO_LLM_CODER_MODEL=" + MODEL,
                "-e",
                "NERO_LLM_REFLEX_MODEL=" + MODEL,
                IMAGE,
            )
            for _ in range(40):
                if (
                    subprocess.run(
                        ["podman", "exec", api, "curl", "-fs", "--max-time", "2", "http://127.0.0.1:8000/"],
                        stdout=subprocess.DEVNULL,
                        timeout=8,
                    ).returncode
                    == 0
                ):
                    return
                time.sleep(0.25)
            self.fail("API did not start")

        errors = []
        start()
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            previous = ""
            previous_refs = []
            for turn in range(2):
                page = browser.new_page(locale="it-IT", viewport={"width": 1280, "height": 820})
                page.set_default_timeout(60000)
                page.on("pageerror", lambda e: errors.append(str(e)))
                page.route(
                    "**/*",
                    lambda route: (
                        route.continue_() if route.request.url.startswith(base + "/") else route.abort()
                    ),
                )
                response = page.goto(base + "/")
                self.assertEqual(response.status, 200)
                source = (ROOT / "crates/nero-control-plane/src/static/index.html").read_bytes()
                self.assertTrue(response.body().replace(b"\r\n", b"\n") == source.replace(b"\r\n", b"\n"))
                page.wait_for_function(
                    "model=>document.querySelector('#chatProfile option[value=reflex]').textContent.includes(model)",
                    arg=MODEL,
                )
                for selector in ("#chatProfile", "#ghostProfile", "#blackboxProfile", "#goalModel"):
                    self.assertIn(MODEL, page.locator(selector + " option[value=reflex]").text_content())
                if turn:
                    page.click("#recents button")
                    page.wait_for_selector("#chatLog .assistant")
                    self.assertEqual(page.locator("#chatLog .assistant .msg-body").inner_text(), previous)
                    self.assertEqual(
                        page.locator("#chatLog .memory-refs li").all_text_contents(), previous_refs
                    )
                page.select_option("#chatProfile", "reflex")
                page.click("#options")
                page.uncheck("#chatToolsToggle")
                page.fill(
                    "#chatInput", ["Reply only with the word LEMON.", "Reply only with the word LIME."][turn]
                )
                with page.expect_response("**/api/v1/chat/stream") as stream:
                    page.click("#send")
                self.assertIn("text/event-stream", stream.value.headers["content-type"])
                page.wait_for_selector("#send:enabled")
                self.assertIn("Sessione salvata", page.locator("#chatLog .m-stat").last.inner_text())
                previous = page.locator("#chatLog .assistant .msg-body").last.inner_text().strip()
                self.assertTrue(previous)
                events = json.loads(pod(*sql, "-c", "SELECT events FROM tasks.harness_sessions"))
                self.assertEqual(len(events), 2 * (turn + 1))
                self.assertEqual(previous, events[-1]["content"].strip())
                previous_refs = events[-1].get("memory_refs", [])
                self.assertTrue(previous_refs)
                for ref in previous_refs:
                    self.assertRegex(ref, r"^[0-9a-fA-F]{8}$")
                self.assertNotIn("src:", json.dumps(events))
                self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 1280)
                page.close()
                if not turn:
                    remove(api)
                    start()
            browser.close()
        self.assertEqual(errors, [])


if __name__ == "__main__":
    unittest.main()
