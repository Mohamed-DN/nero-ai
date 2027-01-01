"""Run with NERO_CONSOLE_TEST_IMAGE set to a locally built image and Playwright installed.

No published ports or host data mounts. The browser uses the actual packaged HTML.
The model is simulated and unrelated API endpoints return 503. curl buffers the Rust SSE
response before browser delivery.
"""

import json
import os
import subprocess
import time
import unittest
from pathlib import Path
from urllib.parse import urlsplit
from uuid import uuid4

try:
    from playwright.sync_api import sync_playwright
except ImportError:
    sync_playwright = None


ROOT = Path(__file__).resolve().parents[1]
IMAGE = os.environ.get("NERO_CONSOLE_TEST_IMAGE")
MODEL = """
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != '/v1/chat/completions':
            self.send_error(404)
            return
        data = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        messages = data['messages']
        restored = any(m.get('role')=='assistant' and m.get('content')=='first answer' for m in messages)
        reply = 'restored answer' if restored else 'first answer'
        result = {'choices':[{'message':{'role':'assistant','content':reply},'finish_reason':'stop'}],
                  'usage':{'prompt_tokens':14,'completion_tokens':2,'total_tokens':16}}
        self.send_response(200)
        self.send_header('Content-Type','application/json')
        self.end_headers()
        self.wfile.write(json.dumps(result).encode())
HTTPServer(('127.0.0.1',18765),Handler).serve_forever()
"""


def pod(*args, data=None):
    return subprocess.check_output(["podman", *args], input=data, timeout=60)


def remove(name):
    pod("rm", "--ignore", "-f", "-t", "1", name)


@unittest.skipUnless(IMAGE and sync_playwright, "requires local console image and Playwright")
class RestartTest(unittest.TestCase):
    def test_chat_restart(self):
        pg = "nero-test-" + uuid4().hex[:12]
        api = pg + "-api"
        model = pg + "-model"
        net = "--network=container:" + pg
        pod(
            "run",
            "--pull=never",
            "-d",
            "--name",
            pg,
            "--network=none",
            "-e",
            "POSTGRES_DB=nero",
            "-e",
            "POSTGRES_HOST_AUTH_METHOD=trust",
            "docker.io/pgvector/pgvector:pg19",
        )
        self.addCleanup(remove, pg)
        pod("exec", pg, "sh", "-ec", "until pg_isready -h 127.0.0.1 -U postgres -d nero; do sleep 1; done")
        psql = ("exec", "-i", pg, "psql", "-XqAt", "-v", "ON_ERROR_STOP=1", "-U", "postgres", "-d", "nero")
        self.assertTrue(pod(*psql, "-c", "show server_version").startswith(b"19"))
        for path in sorted((ROOT / "database/migrations").glob("*.sql")):
            pod(*psql, "-f", "-", data=path.read_bytes())
        pod(
            "run",
            "--pull=never",
            "-d",
            "--name",
            model,
            net,
            "docker.io/library/python:3.13-slim",
            "python",
            "-c",
            MODEL,
        )
        self.addCleanup(remove, model)

        def start():
            pod(
                "run",
                "--pull=never",
                "-d",
                "--name",
                api,
                net,
                "-e",
                "NERO_DATABASE_URL=postgres://nero_runtime@127.0.0.1:5432/nero",
                "-e",
                "NERO_BASALT_BASE_URL=http://127.0.0.1:18765/v1",
                IMAGE,
            )
            self.addCleanup(remove, api)
            for _ in range(20):
                try:
                    html = http("/")
                    break
                except subprocess.CalledProcessError:
                    time.sleep(0.25)
            else:
                self.fail("console startup timeout")
            source = (ROOT / "crates/nero-control-plane/src/static/index.html").read_bytes()
            self.assertEqual(
                html.replace(b"\r\n", b"\n") == source.replace(b"\r\n", b"\n"), True, "wrong console build"
            )

        def http(path, body=None, key=None):
            args = ["exec", "-i", api, "curl", "-fsS", "--max-time", "20"]
            if key:
                args.extend(["-H", "Idempotency-Key: " + key])
            if body is not None:
                args.extend(["-H", "Content-Type: application/json", "--data-binary", "@-"])
            return pod(*args, "http://127.0.0.1:8000" + path, data=body)

        created = []

        def route_request(route):
            request = route.request
            url = urlsplit(request.url)
            if url.hostname != "localhost":
                route.abort()
                return
            if url.path == "/":
                route.fulfill(body=http("/"), content_type="text/html")
            elif url.path.startswith("/api/v1/harness/sessions") or url.path == "/api/v1/chat/stream":
                key = request.headers.get("idempotency-key")
                data = http(url.path, request.post_data_buffer, key)
                if url.path == "/api/v1/harness/sessions" and request.method == "POST":
                    created.append((key, json.loads(data)["id"]))
                    if len(created) == 1:
                        # Lose the first response only after the actual API has committed it.
                        route.abort()
                        return
                route.fulfill(
                    body=data,
                    content_type="text/event-stream" if url.path.endswith("/stream") else "application/json",
                )
            else:
                route.fulfill(status=503, json={})

        start()
        query = "SELECT events FROM tasks.harness_sessions"
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            for index in range(2):
                page = browser.new_page(locale="it-IT")
                page.set_default_timeout(20000)
                page.route("**/*", route_request)
                page.goto("http://localhost/")
                if index:
                    page.click("#recents button")
                    page.wait_for_selector("#chatLog .assistant:has-text('first answer')")
                page.select_option("#chatProfile", "general")
                page.click("#options")
                page.uncheck("#chatToolsToggle")
                page.fill("#chatInput", ["first message", "continue"][index])
                page.click("#send")
                page.wait_for_selector("#send:enabled")
                if not index:
                    self.assertEqual(len(created), 1)
                    self.assertTrue(created[0][0])
                    self.assertEqual(page.input_value("#chatInput"), "first message")
                    self.assertEqual(json.loads(pod(*psql, "-c", query)), [])
                    page.click("#send")
                    page.wait_for_selector("#send:enabled")
                    self.assertEqual(created, [created[0], created[0]])
                    self.assertEqual(
                        pod(*psql, "-c", "SELECT count(*) FROM tasks.harness_sessions").strip(), b"1"
                    )
                expected = ["first answer", "restored answer"][index]
                self.assertEqual(page.locator("#chatLog .assistant .msg-body").last.inner_text(), expected)
                self.assertIn("Sessione salvata", page.locator("#chatLog .m-stat").last.inner_text())
                events = json.loads(pod(*psql, "-c", query))
                self.assertEqual([event["role"] for event in events], ["user", "assistant"] * (index + 1))
                self.assertEqual(events[-1]["content"], expected)
                if index:
                    # Restrict only this throwaway database. The reply should stay readable,
                    # but the UI must not claim that a failed session write was durable.
                    pod(*psql, "-c", "REVOKE UPDATE ON tasks.harness_sessions FROM nero_runtime")
                    page.fill("#chatInput", "write failure fixture")
                    page.click("#send")
                    page.wait_for_selector("#chatLog .save-warning")
                    self.assertIn("Sessione non salvata", page.inner_text("#chatLog .save-warning"))
                    self.assertEqual(json.loads(pod(*psql, "-c", query)), events)
                    status = json.loads(http("/api/v1/persistence/status"))
                    self.assertEqual(status["write_errors_total"], 1)
                    for mode in ("secret_readonly", "detached"):
                        payload = {
                            "message": "private fixture",
                            "profile": "general",
                            "memory_mode": mode,
                            "session_id": json.loads(http("/api/v1/harness/sessions"))[0]["id"],
                            "enable_tools": False,
                        }
                        stream = http("/api/v1/chat/stream", json.dumps(payload).encode()).decode()
                        self.assertIn("event: done", stream)
                        result = json.loads(
                            stream.split("event: done")[-1].split("data: ", 1)[1].splitlines()[0]
                        )
                        self.assertFalse(result["memory_persisted"])
                        self.assertIsNone(result["session_id"])
                        self.assertEqual(result["session_storage"], "not_requested")
                    after = json.loads(http("/api/v1/persistence/status"))
                    for field in ("write_errors_total", "memory_items_pg", "sessions_pg", "audit_events_pg"):
                        self.assertEqual(status[field], after[field], field)
                    self.assertEqual(json.loads(pod(*psql, "-c", query)), events)
                    original = json.loads(http("/api/v1/harness/sessions"))[0]["id"]
                    failed = pod(
                        "exec",
                        "-i",
                        api,
                        "curl",
                        "-sS",
                        "--max-time",
                        "8",
                        "-o",
                        "/dev/null",
                        "-w",
                        "%{http_code}",
                        "-H",
                        "Content-Type: application/json",
                        "--data-binary",
                        "@-",
                        f"http://127.0.0.1:8000/api/v1/harness/sessions/{original}/fork",
                        data=b"{}",
                    )
                    self.assertEqual(failed, b"503")
                    self.assertEqual(json.loads(http("/api/v1/persistence/status"))["write_errors_total"], 2)
                    # Atomic RAM rollback: failed stream write & failed 503 fork must leave ZERO drift in RAM!
                    ram_sessions = json.loads(http("/api/v1/harness/sessions"))
                    self.assertEqual(len(ram_sessions), 1)
                    ram_orig = json.loads(http(f"/api/v1/harness/sessions/{original}"))
                    self.assertEqual(len(ram_orig["events"]), 4)
                    # Also verify failed 503 compact rolls back RAM cleanly without leaving compacted state!
                    compact_503 = pod(
                        "exec",
                        "-i",
                        api,
                        "curl",
                        "-sS",
                        "--max-time",
                        "8",
                        "-o",
                        "/dev/null",
                        "-w",
                        "%{http_code}",
                        "-H",
                        "Content-Type: application/json",
                        "--data-binary",
                        "@-",
                        f"http://127.0.0.1:8000/api/v1/harness/sessions/{original}/compact",
                        data=b'{"keep_tail":2}',
                    )
                    self.assertEqual(compact_503, b"503")
                    ram_after_compact = json.loads(http(f"/api/v1/harness/sessions/{original}"))
                    self.assertEqual(len(ram_after_compact["events"]), 4)
                    self.assertIsNone(ram_after_compact.get("compacted_summary"))
                    pod(*psql, "-c", "GRANT UPDATE ON tasks.harness_sessions TO nero_runtime")
                    # No restart needed: RAM stayed 100% consistent with PostgreSQL across all 503 rollbacks!
                    message = {
                        "message": "third turn",
                        "profile": "general",
                        "session_id": original,
                        "enable_tools": False,
                    }
                    http("/api/v1/chat/stream", json.dumps(message).encode())
                    full = json.loads(pod(*psql, "-c", query))
                    self.assertEqual(len(full), 6)
                    page.reload()
                    page.click(".library-link")
                    page.once("dialog", lambda d: d.accept())
                    page.get_by_text("Compatta copia", exact=True).click()
                    page.wait_for_selector("#chatLog .prior-context")
                    self.assertEqual(page.locator("#chatLog .msg").count(), 4)
                    self.assertEqual(
                        json.loads(pod(*psql, "-c", query + " WHERE parent_session_id IS NULL")), full
                    )
                    reduced = json.loads(pod(*psql, "-c", query + " WHERE parent_session_id IS NOT NULL"))
                    self.assertEqual(reduced, full[-4:])
                page.close()
                if not index:
                    remove(api)
                    start()
            browser.close()


if __name__ == "__main__":
    unittest.main()
