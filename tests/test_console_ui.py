"""Offline browser contract. Run python tests/test_console_ui.py with Playwright Chromium installed."""

import json
import unittest
from pathlib import Path
from urllib.parse import urlsplit

try:
    from playwright.sync_api import sync_playwright
except ImportError:
    sync_playwright = None

HTML = Path(__file__).resolve().parents[1] / "crates/nero-control-plane/src/static/index.html"


@unittest.skipIf(sync_playwright is None, "optional Playwright browser checks")
class ConsoleTests(unittest.TestCase):
    def test_goal_workflow(self):
        requests = []
        runs = []
        errors = []

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/goals") and req.method == "GET":
                route.fulfill(json=runs)
            elif req.method == "POST":
                payload = req.post_data_json
                requests.append(payload)
                if len(requests) == 1:
                    route.fulfill(status=503, json={"error": "test"})
                    return
                if path.endswith("/goals"):
                    runs.append(
                        {
                            **payload,
                            "id": "a",
                            "status": "running",
                            "current_iteration": 0,
                            "criteria": [{"id": "c1", "description": "check <b>a</b>", "satisfied": False}],
                        }
                    )
                elif path.endswith("/a/step"):
                    runs[0].update(current_iteration=1, checkpoints=[{"summary": "result <i>ok</i>"}])
                    if payload["operator_signoff"]:
                        runs[0].update(status="completed")
                        runs[0]["criteria"][0]["satisfied"] = True
                else:
                    raise AssertionError(path)
                route.fulfill(json=runs[0])
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 390, "height": 844})
            page.set_default_timeout(3500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.fill("#chatInput", "Review change")
            page.select_option("#chatProfile", "coder")
            page.click(".suggest button:nth-child(2)")
            self.assertEqual(page.input_value("#goalObjInput"), "Review change")
            page.fill("#goalLimit", "3")
            page.fill("#goalChecks", "check <b>a</b>\n\n")
            page.uncheck("#goalTools")
            page.click("#goalForm .primary")
            page.wait_for_selector("#goalNotice:has-text('non confermata')")
            self.assertEqual(page.input_value("#goalObjInput"), "Review change")
            page.click("#goalForm .primary")
            page.wait_for_selector(".goal-entry[open]")
            self.assertEqual(requests[1]["profile"], "coder")
            self.assertFalse(requests[1]["enable_tools"])
            self.assertEqual(requests[1]["max_iterations"], 3)
            self.assertEqual(requests[1]["acceptance_criteria"], ["check <b>a</b>"])
            page.click(".goal-entry .primary")
            page.wait_for_selector(".goal-entry li")
            self.assertFalse(requests[-1]["operator_signoff"])
            self.assertEqual(page.locator(".goal-entry b, .goal-entry i").count(), 0)
            page.check(".goal-entry input")
            page.once("dialog", lambda d: d.dismiss())
            page.click(".goal-entry .primary")
            self.assertEqual(len(requests), 3)
            page.once("dialog", lambda d: d.accept())
            page.click(".goal-entry .primary")
            page.wait_for_selector(".goal-entry summary:has-text('Completato')")
            self.assertEqual(requests[-1], {"satisfied_criterion_ids": ["c1"], "operator_signoff": True})
            self.assertEqual(page.locator(".goal-entry button").count(), 0)
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.click("#goalForm button[type=button]")
            self.assertEqual(page.input_value("#chatInput"), "Review change")
            self.assertEqual(errors, [])
            browser.close()

    def test_workspace(self):
        requests = []
        errors = []
        session = {"id": "test", "title": "L'API <em>test</em>", "profile": "coder", "event_count": 2}
        events = [
            {"role": "user", "content": "first"},
            {"role": "assistant", "content": "**answer**", "reasoning_content": "private reasoning"},
            {"role": "tool", "content": "private metadata"},
        ]

        def respond(route):
            req = route.request
            url = urlsplit(req.url)
            if url.hostname != "localhost":
                route.abort()
                return
            path = url.path
            requests.append((path, req.post_data_json if req.post_data else None))
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/sessions"):
                route.fulfill(json=[session] if req.method == "GET" else {"id": "fresh", "title": "New"})
            elif path.endswith("/sessions/test"):
                route.fulfill(json={**session, "events": events})
            elif path.endswith("/chat/stream"):
                payload = {
                    "reply": "```rust\nlet a = 1;\n```",
                    "memory_citations": ["[mem:abcd1234|trust:user|src:<b>fixture</b>]"],
                    "profile": "coder",
                    "routed_agent": "agent",
                    "tokens_per_sec": 12,
                    "latency_ms": 32,
                }
                route.fulfill(
                    content_type="text/event-stream",
                    body='event: delta\ndata: {"text":"Hi"}\n\nevent: done\ndata: '
                    + json.dumps(payload)
                    + "\n\n",
                )
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT")
            page.set_default_timeout(3500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.fill("#chatInput", "pending draft")
            page.click("#recents button")
            page.wait_for_selector("#chatLog strong")
            self.assertNotIn("private", page.inner_text("#chatLog"))
            self.assertEqual(page.locator("#activeSessionBar em").count(), 0)
            page.fill("#chatInput", "continue")
            page.press("#chatInput", "Shift+Enter")
            self.assertEqual(page.input_value("#chatInput"), "continue\n")
            page.press("#chatInput", "Enter")
            page.wait_for_selector("#chatLog pre")
            page.click("#chatLog .memory-refs summary")
            self.assertIn("<b>fixture</b>", page.inner_text("#chatLog .memory-refs"))
            self.assertEqual(page.locator("#chatLog .memory-refs b").count(), 0)
            self.assertNotIn("abcd1234", page.locator("#chatLog .msg-body").last.inner_text())
            page.evaluate(
                "Object.defineProperty(navigator,'clipboard',{value:{writeText:async text=>window.testCopy=text}})"
            )
            page.locator("#chatLog .copy").last.click()
            self.assertEqual(page.evaluate("window.testCopy"), "```rust\nlet a = 1;\n```")
            page.click(".new-chat")
            self.assertEqual(page.inner_text("#chatLog"), "")
            self.assertEqual(page.input_value("#chatInput"), "pending draft")
            page.fill("#chatInput", "")
            page.click(".suggest button:first-child")
            page.click("#options")
            page.uncheck("#chatToolsToggle")
            page.click("#send")
            page.wait_for_selector("#chatLog pre")
            calls = [body for path, body in requests if path.endswith("/chat/stream")]
            self.assertEqual([body["session_id"] for body in calls], ["test", "fresh"])
            self.assertFalse(calls[-1]["enable_tools"])
            self.assertEqual(calls[-1]["profile"], "coder")
            page.evaluate("""() => {
                const original=window.fetch;
                window.fetch=(url,options)=>url.endsWith('/stream')
                    ? new Promise((_,reject)=>options.signal.onabort=()=>reject(options.signal.reason))
                    : original(url,options);
            }""")
            page.fill("#chatInput", "hold")
            page.click("#send")
            page.click("#disconnect")
            page.wait_for_selector("#send:enabled")
            self.assertIn("interrotta", page.inner_text("#chatMeta"))
            self.assertEqual(page.input_value("#chatInput"), "hold")
            page.click(".new-chat")
            page.click(".suggest button:nth-child(2)")
            self.assertTrue(page.locator("#goalObjInput").is_visible())
            self.assertFalse(page.locator("#toolExecArgs").is_visible())
            page.click("#langEn")
            page.click("#themeBtn")
            page.keyboard.press("Control+k")
            page.fill("#paletteQuery", "dashboard")
            page.keyboard.press("ArrowDown")
            page.keyboard.press("Enter")
            page.wait_for_selector("#view-dashboard.active")
            self.assertIn("Offline", page.inner_text("#syncState"))
            page.evaluate("""() => renderGpu({nvidia_smi_available:true,stale:false,
                temperature_c:36,memory_used_mb:400,memory_total_mb:1000})""")
            self.assertEqual(page.inner_text("#gpuState"), "40% VRAM")
            self.assertIn("36 °C", page.inner_text("#gpuDetails"))
            for flags in [{"stale": True}, {"sample_age_secs": 46}, {"nvidia_smi_available": False}]:
                page.evaluate(
                    """flags=>renderGpu({nvidia_smi_available:true, temperature_c:42,
                    memory_used_mb:400,memory_total_mb:1000,...flags})""",
                    flags,
                )
                self.assertEqual(page.inner_text("#gpuState"), "—")
                self.assertEqual(page.inner_text("#gpuDetails"), "")
                self.assertFalse(page.locator("#vramBar").is_visible())
            for width in (320, 390, 768, 1360):
                page.set_viewport_size({"width": width, "height": 820})
                for view in ("console", "dashboard", "vault", "harness", "observability", "governance"):
                    page.evaluate("name=>switchView(name)", view)
                    self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth"), width, view)
            self.assertFalse(any("proxmox" in path for path, _ in requests))
            self.assertEqual(errors, [])
            browser.close()


if __name__ == "__main__":
    unittest.main()
