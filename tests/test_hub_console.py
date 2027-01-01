"""Exercise the local Hub console without sending anything to a live agent."""

import json
import os
import sqlite3
import sys
import tempfile
import threading
import time
import unittest
from contextlib import closing
from pathlib import Path
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.request import Request, urlopen

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import hub_console as hc

try:
    from playwright.sync_api import sync_playwright
except ImportError:
    sync_playwright = None


class ConsoleTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home = Path(tmp.name)
        db = home / "test.db"
        db.touch()
        self.hub = hc.Hub(home, db)
        self.server = hc.ThreadingHTTPServer((hc.LOOP, 0), hc.Handler)
        self.server.hub = self.hub
        self.server.access = "a" * 43
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def test_advice_rejects_text_extra_fields_and_session_routes(self):
        plan = {"advice": "quality", "route": "safe", "key": "f" * 32}
        routes = [{"mode": "mail", "id": "safe", "actor": "codex"}, {"mode": "desktop", "id": "other"}]
        with patch.object(self.hub, "snapshot", return_value={"routes": routes}), patch.object(self.hub, "command") as run:
            for changes in [{"message": "sample"}, {"services": "start"}, {"route": "other"},
                            {"advice": "read file"}, {"key": "key"}]:
                with self.assertRaises(ValueError):
                    self.hub.advise({**plan, **changes})
            run.assert_not_called()

    def test_denies_foreign_origin_and_host(self):
        for headers in [{"Origin": "https://example.invalid"}, {"Host": "example.invalid"}, {}]:
            with self.assertRaises(HTTPError) as caught:
                urlopen(Request(self.url + "/hub", headers=headers), timeout=2)
            self.assertEqual(caught.exception.code, 403)

    def test_deny_unavailable(self):
        with (
            patch.object(self.hub, "snapshot", return_value={"routes": [{"mode": "history", "id": "old"}]}),
            patch.object(self.hub, "command") as run,
        ):
            for dest, msg in [("old", "hello"), ("unknown", "hello"), ("old", "a" * 241), ("old", "\n")]:
                with self.assertRaises(ValueError):
                    self.hub.send(dict(route=dest, message=msg, key="a" * 32))
            run.assert_not_called()

    def test_api_origin_only_for_authenticated_mail(self):
        headers = {"Origin": hc.APP, "Sec-Fetch-Site": "same-site", "X-Nero-Hub": "1"}
        for path, code in [("/hub", 401), ("/api/v1/test", 403)]:
            with self.assertRaises(HTTPError) as caught:
                urlopen(Request(self.url + path, headers=headers), timeout=2)
            self.assertEqual(caught.exception.code, code)
        headers["X-Console-Key"] = self.server.access
        with patch.object(self.hub, "snapshot", return_value={"routes": []}):
            with urlopen(Request(self.url + "/hub", headers=headers), timeout=2) as res:
                self.assertEqual(res.headers["Access-Control-Allow-Origin"], hc.APP)

    def test_service_actions_require_session_and_exact_allowlist(self):
        headers = {"Origin": hc.APP, "Sec-Fetch-Site": "same-site", "X-Nero-Hub": "1",
                   "Content-Type": "application/json"}

        def post(data):
            return urlopen(Request(self.url + "/hub", headers=headers, data=json.dumps(data).encode()), timeout=3)

        with patch.object(self.hub.services, "request", return_value={"busy": True, "items": []}) as start:
            with self.assertRaises(HTTPError) as err:
                post({"services": "start"})
            self.assertEqual(err.exception.code, 401)
            headers["X-Console-Key"] = self.server.access
            for body in [{"services": "stop"}, {"services": "start", "container": "external"}]:
                with self.assertRaises(HTTPError) as err:
                    post(body)
                self.assertEqual(err.exception.code, 400)
            start.assert_not_called()
            with post({"services": "start"}) as response:
                self.assertTrue(json.load(response)["busy"])
            start.assert_called_once_with("start")

    def test_service_start_is_single_and_scoped(self):
        services = self.hub.services
        with patch.object(hc.threading, "Thread") as thread:
            self.assertTrue(services.request("start")["busy"])
            self.assertTrue(services.request("start")["busy"])
            thread.assert_called_once()
        inventory = {"nero-apid":"exited", "nero-apid-before":"exited", "nero-postgres":"running",
                     "other":"exited", "nero-core-build":"exited"}
        with (
            patch.object(hc.sys, "platform", "linux"),
            patch.object(hc, "containers", return_value=inventory),
            patch.object(hc, "local_command") as run,
            patch.object(hc, "native_ready", return_value=True),
        ):
            services.start()
            run.assert_called_once_with("podman", "start", "nero-apid", timeout=60)
            status = services.request("status")
            self.assertFalse(status["busy"])
            self.assertIn({"name":"NERO API", "state":"failed"}, status["items"])

    def test_partial_run_never_replayed(self):
        plan = dict(mode="master", members=["claude", "codex"], key="d" * 32, message="x" * 140)
        routes = [dict(actor=name, mode="mail") for name in plan["members"]]
        with (
            patch.object(self.hub, "snapshot", return_value={"routes": routes}),
            patch.object(self.hub, "command", side_effect=["claude#12", OSError()]) as run,
        ):
            first = self.hub.team(plan)
            self.assertEqual(first["receipts"], {"claude": 12, "codex": None})
            self.assertEqual(first, self.hub.team(plan))
            self.assertEqual(run.call_count, 2)

    def test_denies_unauthenticated_local_request(self):
        with self.assertRaises(HTTPError) as caught:
            urlopen(
                Request(self.url + "/hub", headers={"Sec-Fetch-Site": "same-origin", "X-Nero-Hub": "1"}),
                timeout=2,
            )
        self.assertEqual(caught.exception.code, 401)

    @unittest.skipUnless(
        sync_playwright and os.environ.get("TEST_HUB_BINARY"), "optional real Hub and Chromium"
    )
    def test_real_mailbox(self):
        self.hub.binary = Path(os.environ["TEST_HUB_BINARY"]).resolve(strict=True)
        for actor in ["nero-ai", "codex", "antigravity", "claude"]:
            self.hub.command("join", actor)
        handle = self.hub.command("session", "codex", "demo", "new", "idle", "normal")
        (self.hub.home / "desktop.local.json").write_text(
            json.dumps({"projects": {"DEMO": "00000000-0000-4000-8000-000000000001"}, "senders": ["nero-ai"]})
        )
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 390, "height": 820})
            page.set_default_timeout(4000)
            page.route("https://**/*", lambda r: r.abort())
            page.route("**/api/**", lambda r: r.fulfill(status=503, json={}))
            entry = hc.write_entry(self.hub.home, self.server.access, self.server.server_port)
            page.goto(entry.as_uri())
            page.wait_for_url(self.url + "/")
            self.assertNotIn(self.server.access, page.url)
            page.route("**/api/v1/chat", lambda r: r.fulfill(json={
                "reply": "## 1. Aereo\n| Tipo | Livello |\n|---|---:|\n| **A** | 2 |\n- **Prova**\n- <img src=x>\n\n```txt\n**literal**\n```",
                "routed_agent": "test", "latency_ms": 8, "tokens_per_sec": 3,
            }))
            for mode in ("ghost", "blackbox"):
                page.evaluate("openPrivate", mode)
                for turn in range(2):
                    page.fill(f"#{mode}Input", "sample")
                    page.click(f"#{mode}Send")
                    root = page.locator(f"#{mode}Log .formatted").nth(turn)
                    self.assertEqual(root.locator("h3").inner_text(), "1. Aereo")
                    self.assertEqual(root.locator("table td strong").inner_text(), "A")
                    self.assertEqual(root.locator("th").count(), 2)
                    self.assertEqual(root.locator("li strong").inner_text(), "Prova")
                    self.assertEqual(root.locator("li").count(), 2)
                    self.assertEqual(root.locator("img").count(), 0)
                    self.assertIn("**literal**", root.locator("pre").inner_text())
            page.evaluate("switchView('console')")
            page.fill("#chatInput", "/privato")
            page.click("#send")
            page.wait_for_selector("#adviceTarget option:has-text('claude')", state="attached")
            page.select_option("#adviceTarget", label="claude")
            self.assertTrue(page.is_hidden("#teamPanel"))
            self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            requests = []
            page.on("request", lambda r: requests.append((r.url, r.post_data or "")))
            page.click("#policyLocal")
            frame = page.frame_locator("#localCheck")
            frame.locator("#file").set_input_files({
                "name": "sensitive.json", "mimeType": "application/json",
                "buffer": b'[{"name":"PRIVATE_SAMPLE","score":2},{"score":4}]',
            })
            frame.locator("#run").click()
            frame.locator("output").filter(has_text="mancanti 1").wait_for()
            frame.locator("#check").select_option("numbers")
            frame.locator("#run").click()
            frame.locator("output").filter(has_text="score = 3").wait_for()
            page.click("#policyAdvice")
            page.click("#askPlan")
            page.wait_for_selector("#planStatus:has-text('#')")
            self.assertNotIn("PRIVATE_SAMPLE", str(requests))
            self.assertNotIn("sensitive.json", str(requests))
            outbound = [json.loads(body) for url, body in requests if url.endswith("/hub") and body]
            self.assertEqual(set(outbound[0]), {"route", "key", "advice"})
            sent = next(r for r in self.hub.snapshot()["history"] if r["ticket"].startswith("NA-PRIVATE-"))
            self.assertEqual(sent["note"], hc.ADVICE["quality"])
            self.hub.command("tell", "codex", sent["ticket"], "nero-ai", "wrong-actor", "CHECK numbers")
            self.assertNotIn("check", self.hub.snapshot()["history"][0])
            self.hub.command("tell", "claude", sent["ticket"], "nero-ai", "reply-test", "CHECK duplicates")
            page.wait_for_function("!teamLoading")
            page.evaluate("loadAgents()")
            apply = page.locator("#agentHistory button")
            apply.scroll_into_view_if_needed()
            apply.click()
            frame.locator("#check:has(option[value=duplicates]:checked)").wait_for()
            self.assertEqual(frame.locator("#file").input_value(), "")
            self.assertEqual(frame.locator("output").inner_text(), "")
            page.evaluate("switchView('console')")
            page.fill("#chatInput", "draft")
            page.click("#hubLaunch")
            page.wait_for_selector("#hubTarget")
            self.assertEqual(page.input_value("#hubOrder"), "")
            page.click("#hubCopy")
            self.assertEqual(page.input_value("#hubOrder"), "draft")
            self.assertNotIn(handle, page.inner_text("#hubTarget"))
            self.assertFalse(page.evaluate("hubRoutes.some(r=>r.handle)"))
            page.select_option("#hubTarget", page.evaluate("hubRoutes.find(r=>r.mode==='knock').id"))
            page.click("#hubSubmit")
            page.wait_for_selector("#hubLog article:has-text('draft')")
            self.assertIn("In coda", page.inner_text("#hubLog"))
            with closing(sqlite3.connect(self.hub.db)) as db:
                n = db.execute("select id from mail where recipient='codex'").fetchone()[0]
            self.assertIn(handle, self.hub.command("target", "codex", str(n)))
            self.hub.command("ack", "codex", str(n))
            self.hub.command("tell", "codex", "reply", "nero-ai", "abc", "<b>received</b>")
            page.click("#hubDialog header button")
            page.wait_for_selector("#hubLog article:has-text('Ricezione confermata')")
            self.assertIn("<b>received</b>", page.inner_text("#hubLog"))
            self.assertEqual(page.locator("#hubLog b").count(), 0)
            self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.keyboard.press("Escape")
            self.assertEqual(page.input_value("#chatInput"), "draft")
            for mode in ["team", "master", "orchestra"]:
                page.fill("#chatInput", "/" + mode + " review")
                page.click("#send")
                page.wait_for_selector("#agentMembers input")
                self.assertEqual(page.input_value("#agentTask"), "review")
                for name in ("claude", "codex"):
                    page.check(f'#agentMembers input[value="{name}"]')
                if mode == "orchestra":
                    page.select_option("#agentLead", "codex")
                page.click("#agentSend")
                page.wait_for_selector("#agentOutcome:has-text('NA-" + mode.upper() + "-')")
                self.assertEqual(page.inner_text("#agentOutcome").count("#"), 2)
                self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
                page.evaluate("switchView('console')")
            self.assertNotIn("note", self.hub.snapshot()["edges"][0])
            self.assertTrue(
                any(
                    "Lead. Collect from claude" in r["note"] and r["recipient"] == "codex"
                    for r in self.hub.snapshot()["history"]
                )
            )
            plan = dict(mode="team", members=["claude", "codex"], key="e" * 32, message="check")
            first = self.hub.team(plan)
            self.assertEqual(self.hub.team(plan), first)
            for changes in [
                dict(message="changed"),
                dict(members=["claude", "claude"]),
                dict(members=["unknown", "codex"]),
            ]:
                with self.assertRaises(ValueError):
                    self.hub.team({**plan, **changes})
            browser.close()
        (self.hub.home / "runners.local.json").write_text(
            json.dumps(
                {
                    "demo": {
                        "codex": {
                            "helpers": ["nero-ai"],
                            "bindings": {handle: "00000000-0000-4000-8000-000000000002"},
                        }
                    }
                }
            )
        )
        (self.hub.home / "wake.py").write_text(
            "import sys\nassert sys.argv[1:3]==['nero-ai','demo']\nprint('fixture review')\n"
        )
        route = next(r for r in self.hub.snapshot()["routes"] if r["mode"] == "resume")
        n = self.hub.send(dict(route=route["id"], message="review", key="c" * 32))["id"]
        for _ in range(50):
            event = next(e for e in self.hub.snapshot()["history"] if e["id"] == n)
            if event["phase"] != "sending":
                break
            time.sleep(0.05)
        self.assertEqual(event["answer"], "fixture review")
        route = next(
            r for r in self.hub.snapshot()["routes"] if r["mode"] == "mail" and r["actor"] == "claude"
        )
        body = dict(route=route["id"], message="demo", key="f" * 32)
        self.assertEqual(self.hub.send(body), self.hub.send(body))
        route = next(r for r in self.hub.snapshot()["routes"] if r["mode"] == "desktop")
        with (
            patch.object(self.hub, "command", return_value="antigravity#99") as command,
            patch.object(hc.subprocess, "run") as queue,
        ):
            queue.return_value.returncode = 0
            self.assertEqual(self.hub.send(dict(route=route["id"], message="test", key="b" * 32)), {"id": 99})
            self.assertTrue(command.call_args.args[2].startswith("PROJECT-DEMO-"))
            self.assertEqual(queue.call_args.args[0][-3:], ["queue", "nero-ai", "99"])


if __name__ == "__main__":
    unittest.main()
