"""Offline browser contract. Run python tests/test_console_ui.py with Playwright Chromium installed."""

import json
import unittest
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

try:
    from playwright.sync_api import sync_playwright
except ImportError:
    sync_playwright = None

HTML = Path(__file__).resolve().parents[1] / "crates/nero-control-plane/src/static/index.html"


@unittest.skipIf(sync_playwright is None, "optional Playwright browser checks")
class ConsoleTests(unittest.TestCase):
    def test_file_entry(self):
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 360, "height": 720})
            page.route("https://**/*", lambda route: route.abort())
            page.goto(HTML.as_uri())
            self.assertFalse(page.locator(".shell").is_visible())
            self.assertTrue(page.get_by_role("link", name="Apri Nero AI").is_visible())
            self.assertEqual(page.locator("#localConsole").get_attribute("href"), "http://127.0.0.1:8000/")
            browser.close()

    def test_retry_after_lost_create_and_incomplete_stream(self):
        keys = []

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/sessions") and req.method == "POST":
                keys.append(req.headers.get("idempotency-key"))
                if len(keys) == 1:
                    route.abort()
                else:
                    route.fulfill(json={"id": "test", "title": "Retry"})
            elif path.endswith("/chat/stream"):
                route.fulfill(
                    content_type="text/event-stream", body='event: delta\ndata: {"text":"Partial"}\n\n'
                )
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page()
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.fill("#chatInput", "Hello")
            for _ in range(2):
                page.click("#send")
                page.wait_for_function("!document.querySelector('#chatInput').readOnly")
                self.assertEqual(page.input_value("#chatInput"), "Hello")
            self.assertTrue(keys[0])
            self.assertEqual(keys, [keys[0], keys[0]])
            self.assertIn("Partial", page.inner_text("#chatLog"))
            browser.close()

    def test_create_timeout_unlocks_draft(self):
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page()
            page.route("**/*", lambda route: route.fulfill(status=503, json={}))
            page.route("http://localhost/", lambda route: route.fulfill(path=HTML, content_type="text/html"))
            page.goto("http://localhost/")
            page.evaluate("""() => {
                const timeout = AbortSignal.timeout.bind(AbortSignal);
                AbortSignal.timeout = ms => timeout(ms === 15000 ? 20 : ms);
                window.keys = [];
                window.fetch = (_, opts) => new Promise((resolve, reject) => {
                    keys.push(opts.headers['Idempotency-Key']);
                    opts.signal?.addEventListener('abort', () => reject(opts.signal.reason));
                });
            }""")
            for draft in ["Hello", "Changed"]:
                page.fill("#chatInput", draft)
                page.click("#send")
                page.wait_for_function("!document.querySelector('#chatInput').readOnly", timeout=2000)
                self.assertEqual(page.input_value("#chatInput"), draft)
            self.assertEqual(len(set(page.evaluate("window.keys"))), 2)
            browser.close()

    def test_library(self):
        sessions = [
            {"id": str(i), "title": f"Chat {i}", "profile": "general", "event_count": 6} for i in range(25)
        ]
        sessions[-1]["title"] = "L'ultima <b>chat</b>"
        events = [
            {"role": "assistant", "content": f"answer {i}", "reasoning_content": "hidden"} for i in range(6)
        ]
        writes = []
        errors = []

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if req.method == "POST":
                writes.append(path)
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/sessions") and req.method == "GET":
                route.fulfill(json=sessions)
            elif path.endswith("/sessions/24/fork"):
                sessions.insert(
                    0,
                    {
                        "id": "child",
                        "parent_session_id": "24",
                        "profile": "general",
                        "title": req.post_data_json["title"],
                        "event_count": 6,
                    },
                )
                route.fulfill(json=sessions[0])
            elif path.endswith("/sessions/child/compact"):
                sessions[0]["event_count"] = 4
                route.fulfill(json={"session_id": "child"})
            elif path.endswith("/sessions/child"):
                route.fulfill(
                    json={**sessions[0], "compacted_summary": "early context", "events": events[-4:]}
                )
            elif path.endswith("/sessions/24"):
                route.fulfill(json={**sessions[-1], "events": events})
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 390, "height": 840})
            page.set_default_timeout(4500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.click('[aria-label="Menu"]')
            page.click(".library-link")
            page.wait_for_selector("#moreSessions")
            self.assertEqual(page.locator(".session-open").count(), 20)
            page.click("#moreSessions")
            self.assertEqual(page.locator(".session-open").count(), 25)
            page.fill("#sessionSearch", "ULTIMA")
            self.assertEqual(page.locator(".session-open").count(), 1)
            self.assertEqual(page.locator("#sessionsList b").count(), 0)
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.once("dialog", lambda dialog: dialog.accept())
            with page.expect_download() as download:
                page.get_by_text("Scarica chat", exact=True).click()
            payload = json.loads(download.value.path().read_text(encoding="utf-8"))
            self.assertEqual(len(payload["conversations"]), 6)
            self.assertNotIn("hidden", json.dumps(payload))
            page.once("dialog", lambda dialog: dialog.dismiss())
            page.get_by_text("Compatta copia", exact=True).click()
            self.assertEqual(writes, [])
            page.once("dialog", lambda dialog: dialog.accept())
            page.get_by_text("Compatta copia", exact=True).click()
            page.wait_for_selector(".prior-context")
            self.assertEqual(
                writes, ["/api/v1/harness/sessions/24/fork", "/api/v1/harness/sessions/child/compact"]
            )
            self.assertEqual(page.locator("#chatLog .assistant").count(), 4)
            page.click('[aria-label="Menu"]')
            page.click(".library-link")
            page.fill("#sessionTitleInput", "Retry")
            page.click("#createSession")
            page.wait_for_selector("#sessionOut:has-text('non confermata')")
            self.assertEqual(page.input_value("#sessionTitleInput"), "Retry")
            self.assertEqual(errors, [])
            browser.close()

    def test_vault_burn_cancels_inflight_response(self):
        errors = []

        def respond(route):
            req = route.request
            if urlsplit(req.url).path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="en-US", viewport={"width": 1280, "height": 820})
            page.set_default_timeout(4000)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.evaluate("switchView('vault')")
            # Simulate an in-flight /api/v1/chat whose response arrives AFTER Burn RAM is clicked,
            # verifying BOTH AbortSignal firing AND epoch guard discarding a late-resolving payload.
            page.evaluate("""() => {
                window.__vaultAborted = false;
                window.__resolveLate = null;
                window.fetch = (url, opts) => {
                    if (url === '/api/v1/chat') {
                        opts?.signal?.addEventListener('abort', () => { window.__vaultAborted = true; });
                        return new Promise((resolve) => {
                            window.__resolveLate = () => resolve({
                                ok: true,
                                headers: new Headers({
                                    'x-nero-memory-mode': 'secret_readonly',
                                    'x-nero-memory-read': 'true',
                                    'x-nero-memory-persisted': 'false'
                                }),
                                json: async () => ({
                                    reply: 'LATE_SECRET_LEAK',
                                    routed_agent: 'nero-core',
                                    tokens_per_sec: 100,
                                    latency_ms: 50,
                                    memory_citations: [],
                                    tool_traces: [],
                                    memory_count_after: 1
                                })
                            });
                        });
                    }
                    return Promise.resolve({ ok: false, json: async () => ({}) });
                };
            }""")
            page.fill("#ghostInput", "top secret prompt")
            page.click("#ghostSend")
            page.wait_for_selector("#ghostLog:has-text('top secret prompt')")
            page.click("#ghostPane button.danger")
            self.assertTrue(page.evaluate("window.__vaultAborted"))
            page.evaluate("window.__resolveLate && window.__resolveLate()")
            page.wait_for_timeout(150)
            self.assertNotIn("top secret prompt", page.inner_text("#ghostLog"))
            self.assertNotIn("LATE_SECRET_LEAK", page.inner_text("#ghostLog"))
            self.assertEqual(page.evaluate("ghostHistory.length"), 0)
            self.assertEqual(page.input_value("#ghostInput"), "")
            self.assertEqual(errors, [])
            browser.close()

    def test_private_modes_use_separate_history_and_drafts(self):
        requests = []

        def respond(route):
            path = urlsplit(route.request.url).path
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path == "/api/v1/chat":
                data = route.request.post_data_json
                requests.append(data)
                route.fulfill(
                    json={
                        "reply": "reply-" + data["memory_mode"],
                        "routed_agent": "local",
                        "tool_traces": [],
                    },
                    headers={"x-nero-memory-persisted": "false", "x-nero-memory-mode": data["memory_mode"]},
                )
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 360, "height": 740})
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.fill("#chatInput", "ordinary")
            self.assertFalse(page.inner_text("#openNormal"))
            self.assertTrue(page.get_attribute("#openNormal", "aria-label"))
            self.assertTrue(page.is_visible("#openNormal svg"))
            for mode in ("Ghost", "Blackbox"):
                page.hover("#open" + mode)
                self.assertTrue(page.is_visible("#" + mode.lower() + "Tip"))
                page.keyboard.press("Escape")
                self.assertFalse(page.is_visible("#" + mode.lower() + "Tip"))
            self.assertTrue(page.is_visible("#openGhost"))
            self.assertTrue(page.is_visible("#openBlackbox"))
            page.click("#openBlackbox")
            self.assertTrue(page.is_visible("#blackboxInput"))
            self.assertFalse(page.is_visible("#ghostInput"))
            page.click("#openNormal")
            self.assertEqual(page.get_attribute("#openNormal", "aria-pressed"), "true")
            self.assertEqual(page.input_value("#chatInput"), "ordinary")
            page.click("#openGhost")
            self.assertEqual(page.get_attribute("#openGhost", "aria-pressed"), "true")
            page.fill("#ghostInput", "private")
            page.press("#ghostInput", "Shift+Enter")
            self.assertEqual(page.input_value("#ghostInput"), "private\n")
            page.press("#ghostInput", "Enter")
            page.wait_for_selector("#ghostLog .assistant")
            page.fill("#ghostInput", "private draft")
            page.get_by_role("button", name="Scollegata").click()
            self.assertFalse(page.is_visible("#ghostLog"))
            self.assertFalse(page.is_visible("#hubLaunch"))
            page.fill("#blackboxInput", "isolated")
            page.click("#blackboxSend")
            page.wait_for_selector("#blackboxLog .assistant")
            self.assertNotIn("private", page.inner_text("#blackboxLog"))
            self.assertEqual([x["memory_mode"] for x in requests], ["secret_readonly", "detached"])
            self.assertTrue(all(x["history"] == [] and not x["enable_tools"] for x in requests))
            page.click("#blackboxPane button.danger")
            page.get_by_role("button", name="Nascosta").click()
            self.assertEqual(page.input_value("#ghostInput"), "private draft")
            self.assertEqual(page.input_value("#chatInput"), "ordinary")
            self.assertNotIn("private", page.evaluate("JSON.stringify(localStorage)"))
            browser.close()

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
            page.click('.suggest button:has([data-i18n="goal"])')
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
            page.wait_for_selector("#chatLog h3:has-text('answer')")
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
            page.click('.suggest button:has([data-i18n="code"])')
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
            page.click('.suggest button:has([data-i18n="goal"])')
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
            # A reading still on its way would replace the one that is tested here.
            page.evaluate("""() => { sensorRequest++; renderGpu({nvidia_smi_available:true,stale:false,
                temperature_c:36,memory_used_mb:400,memory_total_mb:1000}); }""")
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
            answers = [
                {"configured": False, "nodes": [], "guests": []},
                {"configured": True, "problem": "the key was refused", "nodes": [], "guests": []},
                {
                    "configured": True,
                    "nodes": [{"type": "node", "node": "one", "status": "online"}],
                    "guests": [
                        {
                            "type": "qemu",
                            "vmid": 201,
                            "name": "<b>db</b>",
                            "status": "running",
                            "cpu": 0.25,
                            "maxcpu": 4,
                            "mem": 2**30,
                            "maxmem": 2**32,
                        }
                    ],
                },
            ]
            page.route("**/sentinel/proxmox/status", lambda route: route.fulfill(json=answers.pop(0)))
            for expected in (
                "Not connected",
                "the key was refused",
                "one\nonline\n201 <b>db</b>\nCPU 25% · RAM 1.0 / 4.0 GiB\nrunning",
            ):
                page.evaluate("probePve()")
                self.assertEqual(page.locator("#pveOut").evaluate("e=>e.textContent.length>0"), True)
                text = page.evaluate("document.getElementById('pveOut').textContent")
                self.assertEqual(text, expected.replace("\n", ""))
            self.assertEqual(errors, [])
            browser.close()

    def test_memory_choice(self):
        state = {"memory_area": "all"}
        items = [
            {
                "id": str(i),
                "subject": f"Memory {i} <b>x</b>",
                "content": "text",
                "status": "superseded" if i == 59 else "active",
                "area": "personal" if i == 58 else "unsorted",
                "recorded_at": f"2027-01-01T00:00:{i:02}Z",
            }
            for i in range(60)
        ]
        session = {"id": "old", "title": "At home", "profile": "general", "event_count": 2}
        events = [{"role": "user", "content": "hello"}, {"role": "assistant", "content": "marmalade"}]
        created, sent, errors = [], [], []
        broken = {"choice": False}

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/memory/choice") and not broken["choice"]:
                if req.method == "PUT":
                    state.update(req.post_data_json)
                    route.fulfill(status=204)
                else:
                    route.fulfill(json=state)
            elif path.endswith("/memory/items"):
                area = req.url.partition("memory_area=")[2]
                route.fulfill(json=[i for i in items if area in ("all", i["area"])])
            elif path.endswith("/memory/sort"):
                for item in items:
                    if item["id"] in req.post_data_json["ids"]:
                        item["area"] = req.post_data_json["area"]
                route.fulfill(json={"moved": 1})
            elif path.endswith("/sessions") and req.method == "POST":
                created.append(req.post_data_json)
                route.fulfill(
                    json={"id": "new", "title": "New", "memory_area": req.post_data_json["memory_area"]}
                )
            elif path.endswith("/sessions"):
                route.fulfill(json=[session])
            elif path.endswith("/sessions/old"):
                route.fulfill(json={**session, "memory_area": "personal", "events": events})
            elif path.endswith("/chat") and req.method == "POST":
                sent.append(req.post_data_json)
                route.fulfill(json={"reply": "ok", "memory_area": state["memory_area"]})
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 1280, "height": 820})
            page.set_default_timeout(4500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            chosen = "#view-console .memory-choice .active"
            page.wait_for_selector(chosen)
            self.assertEqual(page.inner_text(chosen), "Tutta")

            # An open chat shows its own memory. Another choice leaves it, and keeps the draft.
            page.click("#recents button")
            page.wait_for_selector("#chatLog .msg")
            self.assertEqual(page.inner_text(chosen), "Personale")
            page.fill("#chatInput", "for later")
            page.click("#view-console [data-area=work]")
            page.wait_for_selector("#view-console.empty")
            self.assertEqual(page.inner_text(chosen), "Lavoro")
            self.assertEqual(state["memory_area"], "work")
            self.assertEqual(page.input_value("#chatInput"), "for later")
            self.assertNotIn("marmalade", page.inner_text("body"))
            page.click("#send")
            page.wait_for_selector("#send:enabled")
            self.assertEqual(created[-1]["memory_area"], "work")

            # Only work: the page names nothing of the other areas.
            page.click("[data-view=memory]")
            page.wait_for_function("document.querySelector('#memoryList').textContent==='Nessun ricordo'")
            self.assertEqual(page.inner_text("#memoryTabs"), "Lavoro · 0")
            page.click("#view-memory [data-area=all]")
            page.wait_for_selector("#memoryList label")
            self.assertEqual(page.locator("#memoryTabs button").count(), 3)
            self.assertEqual(page.locator("#memoryList label").count(), 50)
            self.assertEqual(page.locator("#memoryList b").count(), 0)
            self.assertIn("Memory 57", page.locator("#memoryList label").first.inner_text())
            page.click("#memoryMore")
            self.assertEqual(page.locator("#memoryList label").count(), 58)
            page.locator("#memoryList input").first.check()
            page.click("[data-move=personal]")
            page.wait_for_function("document.querySelectorAll('#memoryList label').length===57")
            self.assertEqual(items[57]["area"], "personal")
            page.check("#memoryEvery")
            self.assertEqual(page.inner_text("#memoryPicked"), "57 selezionati")
            page.click("[data-move=work]")
            page.wait_for_function("document.querySelector('#memoryList').textContent==='Nessun ricordo'")
            self.assertEqual(sum(i["area"] == "work" for i in items), 57)
            for width in (320, 390, 1360):
                page.set_viewport_size({"width": width, "height": 820})
                for view in ("console", "memory"):
                    page.evaluate("name=>switchView(name)", view)
                    self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth"), width, view)

            # A private chat says under which memory each turn was said.
            page.evaluate("switchView('vault')")
            for word in ("one", "two"):
                page.fill("#ghostInput", word)
                page.press("#ghostInput", "Enter")
                page.wait_for_function(
                    "n=>document.querySelectorAll('#ghostLog .assistant').length===n", arg=len(sent) or 1
                )
            self.assertEqual([turn["memory_area"] for turn in sent[1]["history"]], ["all", "all"])

            # Unknown choice: nothing is shown as chosen.
            broken["choice"] = True
            page.evaluate("loadMemoryChoice()")
            page.wait_for_function("document.querySelectorAll('.memory-choice .active').length===0")
            self.assertEqual(errors, [])
            browser.close()

    def test_knowledge(self):
        def line(source, title, kind="procedure", only_reads=None, area="work"):
            return {
                "source": source, "title": title, "kind": kind, "engine": "postgresql",
                "only_reads": only_reads, "area": area,
            }  # fmt: skip

        guide = line("ops/guide.md", "Locks <b>x</b>")
        waits = line("ops/sql/waits.sql", "Who waits", "script", True)
        grow = line("ops/sql/grow.sql", "Grow", "script", False)
        diary = line("home/diary.md", "Diary", area="personal")
        documents = [diary, guide, grow, waits]
        ask = {"name": "secs", "about": "How many seconds?", "default": "5", "is_name": False}
        rest = {"licensed": False, "hides_a_password": False, "missing": [], "runs": [], "named_by": []}
        text = (
            "# Locks\n## Look\nRun [who waits](sql/waits.sql) and [[lost note]].\n"
            "- <img src=x onerror=alert(1)>\n- [bad](javascript:alert(1)) [site](https://example.org/a)\n"
            "\n|a|b|\n|---|---|\n|1|`2`|\n\n```sql\nSELECT '<i>';\n```\n"
        )
        full = {
            "home/diary.md": {**rest, **diary, "text": "Diary", "links": [], "script": None},
            "ops/guide.md": {**rest, **guide, "text": text, "links": [waits], "missing": ["lost note"], "script": None},
            "ops/sql/waits.sql": {
                **rest, **waits, "text": "SELECT 1;", "links": [], "named_by": [guide],
                "script": {"asks": [ask], "statements": [], "not_run_because": None},
            },
            "ops/sql/grow.sql": {
                **rest, **grow, "text": "CREATE TABLE t ();", "links": [],
                "script": {"asks": [], "statements": [], "not_run_because": "not_only_reads"},
            },
        }  # fmt: skip
        table = {"columns": ["pid", "who"], "rows": [["7", "<b>x</b>"], [None, "y"]], "more": True, "error": None}
        fleet = [
            {"name": "sales", "engine": "oracle"},
            {"name": "orders", "engine": "postgresql"},
            {"name": "grown", "engine": "postgresql", "change_username": "owner"},
        ]
        waiting, ran, errors = [], [], []
        state = {"memory_area": "all"}

        def respond(route):
            req = route.request
            url = urlsplit(req.url)
            path = url.path
            query = parse_qs(url.query)
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/memory/choice"):
                if req.method == "PUT":
                    state.update(req.post_data_json)
                    route.fulfill(status=204)
                else:
                    route.fulfill(json=state)
            elif path.endswith("/knowledge"):
                work = query["memory_area"] == ["work"]
                shown = documents[1:] if work else documents
                links = [[0, 2]] if work else [[1, 3]]
                route.fulfill(
                    json={"memory_area": state["memory_area"], "documents": shown, "links": links, "missing": 1}
                )
            elif path.endswith("/knowledge/document"):
                route.fulfill(json=full[query["source"][0]])
            elif path.endswith("/knowledge/run"):
                ran.append(req.post_data_json)
                if ran[-1]["source"] == waits["source"]:
                    route.fulfill(json={"tables": [table]})
                else:
                    statement = {"sql": "CREATE TABLE t ()", "values": ["<u>"]}
                    change = {"action": "run_script", "source": grow["source"], "statements": [statement]}
                    waiting.append(
                        {
                            "id": "r1", "status": "pending", "change": change, "subject": "ops/sql/grow.sql (grown)",
                            "tainted": False, "expires_at": "2999-01-01T00:00:00Z",
                        }  # fmt: skip
                    )
                    route.fulfill(json={"waits": waiting[-1]})
            elif path.endswith("/approvals"):
                route.fulfill(json=waiting)
            elif path.endswith("/sentinel/fleet"):
                route.fulfill(json={"items": fleet, "total_fleet": 3, "matched_count": 3, "alphabet_counts": {}})
            elif path.endswith("/library/search"):
                route.fulfill(json={"parts": [waits, waits], "linked": [guide], "by_meaning": True, "far": False})
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 1280, "height": 820})
            page.set_default_timeout(4500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.on("dialog", lambda d: errors.append(d.message))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.click("[data-view=knowledge]")
            page.click("#knowTree [data-source='ops/guide.md']")
            page.wait_for_selector("#knowNote h1")
            self.assertEqual(page.inner_text("#knowNote h1"), "Locks <b>x</b>")
            self.assertEqual(page.locator("#knowNote img, #knowNote b, #knowNote i").count(), 0)
            self.assertEqual(page.locator("#knowNote a").count(), 1)
            self.assertEqual(page.locator("#knowNote .know-table td").count(), 2)
            self.assertIn("lost note", page.inner_text("#knowNote"))

            # A link opens the script, which runs with the values of the form.
            page.click("#knowNote p .know-link")
            page.wait_for_selector("#knowRun")
            self.assertEqual(page.locator("#knowRun option").all_inner_texts(), ["orders", "grown"])
            self.assertEqual(page.input_value("[data-value=secs]"), "5")
            page.fill("[data-value=secs]", "9")
            page.click("#knowRun .primary")
            page.wait_for_selector(".know-answer td")
            self.assertEqual(ran[-1]["values"], {"secs": "9"})
            self.assertEqual(ran[-1]["database"], "orders")
            self.assertEqual(page.locator(".know-answer td.none").count(), 1)
            self.assertEqual(page.locator(".know-answer b").count(), 0)
            self.assertEqual(page.input_value("[data-value=secs]"), "9")

            # One that changes something waits, with its exact text.
            page.click("#knowTree [data-source='ops/sql/grow.sql']")
            page.wait_for_function("document.querySelector('#knowNote h1').textContent==='Grow'")
            page.click("#knowRun .primary")
            page.wait_for_function("document.querySelector('#knowMessage').textContent.includes('Sentinel DBA')")
            self.assertEqual(len(ran), 1)
            page.select_option("#knowRun select", "grown")
            page.click("#knowRun .primary")
            page.wait_for_selector("#view-knowledge .approvals pre")
            self.assertIn("1 = <u>", page.inner_text("#view-knowledge .approvals pre"))

            page.fill("#knowQuery", "sessions that wait")
            page.press("#knowQuery", "Enter")
            page.wait_for_function("document.querySelectorAll('#knowTree .know-file').length===2")
            page.fill("#knowQuery", "")

            # The cloud draws something, and a click on a point opens its document.
            page.click("[data-shape=cloud]")
            page.wait_for_function("know.places && document.querySelector('#knowCanvas').width>300")
            spot = page.evaluate(
                "(()=>{const c=el('knowCanvas').getBoundingClientRect(),n=know.places.nodes[1];"
                "return [c.left+c.width/2+(n.x+know.x)*know.zoom,c.top+c.height/2+(n.y+know.y)*know.zoom]})()"
            )
            page.mouse.click(*spot)
            page.wait_for_function("know.open.source==='ops/guide.md'")
            for width in (320, 390, 1360):
                page.set_viewport_size({"width": width, "height": 820})
                for shape in ("folders", "cloud"):
                    page.click(f"[data-shape={shape}]")
                    self.assertLessEqual(page.evaluate("document.documentElement.scrollWidth"), width, shape)

            page.click("[data-shape=folders]")
            # A personal document already in flight must not reopen in Work.
            page.evaluate("""() => {
                const original = window.fetch;
                window.fetch = async (...args) => {
                    const response = await original(...args);
                    if (String(args[0]).includes('/knowledge/document')) {
                        await new Promise(resolve => window.resumeDiary = resolve);
                    }
                    if (String(args[0]).includes('/library/search')) {
                        await new Promise(resolve => window.resumeSearch = resolve);
                    }
                    return response;
                };
                window.pendingDiary = openDocument('home/diary.md');
            }""")
            page.fill("#knowQuery", "diary")
            page.press("#knowQuery", "Enter")
            page.wait_for_function("!!window.resumeDiary && !!window.resumeSearch")
            page.click("#view-knowledge [data-area=work]")
            page.wait_for_function("know.view?.documents.length===3")
            page.fill("#knowQuery", "diary")
            page.evaluate("() => { resumeSearch(); resumeDiary(); return pendingDiary; }")
            self.assertIsNone(page.evaluate("know.found"))
            page.fill("#knowQuery", "")
            self.assertNotIn("Diary", page.inner_text("#knowNote"))
            self.assertNotIn("home", page.inner_text("#knowTree"))
            self.assertEqual(errors, [])
            browser.close()

    def test_alerts(self):
        base = {
            "target": "orders",
            "message": "",
            "value": None,
            "context": [],
            "occurrences": 1,
            "status": "open",
            "opened_at": "2027-01-01T08:00:00Z",
            "resolved_at": None,
        }
        active = [
            {
                **base,
                "id": "a1",
                "source": "check",
                "code": "connections",
                "value": 96.2,
                "severity": "critical",
            },
            {
                **base,
                "id": "a2",
                "source": "log",
                "code": "ORA-04031",
                "severity": "critical",
                "occurrences": 3,
                "context": ["<img src=x onerror=alert(1)>"],
            },
        ]
        resolved = []
        errors = []
        calls = []

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path == "/api/v1/sentinel/alerts":
                status = {"telegram": False, "daily_report": False, "last_error": None}
                route.fulfill(json={"active": active, "resolved": resolved, "notifications": status})
            elif path.startswith("/api/v1/sentinel/alerts/"):
                calls.append(path)
                if path.endswith("/acknowledge"):
                    active[0]["status"] = "acknowledged"
                else:
                    resolved.append(
                        {**active.pop(), "status": "resolved", "resolved_at": "2027-01-01T09:00:00Z"}
                    )
                route.fulfill(json={})
            elif path.endswith("/notifications/test"):
                route.fulfill(status=204)
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 390, "height": 840})
            page.set_default_timeout(4500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.evaluate("setLang('it'); switchView('sentinel')")
            page.evaluate("document.getElementById('adminTokenInput').value = 'secret'")
            page.wait_for_selector("text=Connessioni al 96%")
            page.wait_for_selector("text=Telegram non è configurato.")
            self.assertEqual(page.locator("[data-alert-action=resolve]").count(), 1)
            page.click("#alertList summary")
            page.wait_for_selector("pre:has-text('<img src=x')")
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.click("[data-alert=a1][data-alert-action=acknowledge]")
            page.wait_for_selector("text=Preso in carico")
            page.click("[data-alert=a2][data-alert-action=resolve]")
            page.wait_for_selector("#alertHistory:not([hidden])")
            self.assertEqual(page.inner_text("#alertCount"), "1")
            page.click("text=Messaggio di prova")
            page.wait_for_selector("text=Messaggio inviato")
            self.assertEqual(
                calls, ["/api/v1/sentinel/alerts/a1/acknowledge", "/api/v1/sentinel/alerts/a2/resolve"]
            )
            self.assertEqual(errors, [])
            browser.close()

    def test_diagnosis_notes_and_approvals(self):
        alert = {
            "id": "a1",
            "target": "orders",
            "source": "check",
            "code": "connections",
            "message": "",
            "value": 96,
            "context": [],
            "occurrences": 1,
            "severity": "critical",
            "status": "open",
            "opened_at": "2027-01-01T08:00:00Z",
            "resolved_at": None,
        }
        builtin = {
            "name": "connections",
            "title": "Connections running out",
            "engine": "any",
            "codes": ["connections"],
            "sources": ["https://www.postgresql.org/docs/", "javascript:alert(1)"],
            "body": "## Check\nLook:\n\n```sql\nSELECT 1\n```\n\n<img src=x onerror=alert(1)>",
            "builtin": True,
            "found_by": "meaning",
        }
        notes = [builtin]
        diagnosis = {
            "id": "d1",
            "alert_id": "a1",
            "target": "orders",
            "code": "connections",
            "made_at": "2027-01-01T08:05:00Z",
            "verdict": "real",
            "decided_by": "rules",
            "recheck": "still_there",
            "reason": "<b>pool</b>",
            "cause": "Un pool troppo grande",
            "steps": [
                {"text": "Guarda", "sql": "SELECT 1", "only_reads": True, "from_note": True},
                {"text": "Chiudi", "sql": "SELECT pg_terminate_backend(1)", "only_reads": False},
            ],
            "facts": [{"id": "F1", "text": "96%"}, {"id": "F2", "text": "PostgreSQL 19"}],
            "cited": ["F1"],
            "notes": ["connections"],
            "scripts": [
                {"source": "lab/pool.sql", "title": "<i>Pool</i>", "first_line": 7, "only_reads": True, "licensed": False}
            ],
            "model": "m",
            "problem": None,
        }
        approval = {
            "id": "p1",
            "run_id": "r",
            "agent": "nero",
            "change": {"action": "remove_database", "name": "orders"},
            "subject": "orders",
            "tainted": True,
            "status": "pending",
            "requested_at": "2027-01-01T08:00:00Z",
            "expires_at": "2099-01-01T08:00:00Z",
            "decided_at": None,
            "outcome": None,
        }
        saved = []
        errors = []
        calls = []

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if req.method != "GET":
                calls.append((req.method, path, req.headers.get("x-nero-admin-token")))
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path == "/api/v1/sentinel/alerts":
                status = {"telegram": True, "daily_report": False, "last_error": None}
                route.fulfill(json={"active": [alert], "resolved": [], "notifications": status})
            elif path.endswith("/diagnoses"):
                route.fulfill(json=saved)
            elif path.endswith("/diagnose"):
                self.assertIn("lang=it", req.url)
                saved.insert(0, diagnosis)
                route.fulfill(json=diagnosis)
            elif path == "/api/v1/sentinel/notes" and req.method == "PUT":
                note = req.post_data_json
                notes.append({**note, "builtin": False, "found_by": "words"})
                route.fulfill(json=note)
            elif path == "/api/v1/sentinel/notes":
                route.fulfill(json={"notes": notes, "by_meaning": True})
            elif path.startswith("/api/v1/sentinel/notes/"):
                notes.pop()
                route.fulfill(status=204)
            elif path == "/api/v1/library":
                folder = {"name": "lab", "area": "work", "files": 1200, "parts": 10, "with_vector": 4, "error": None}
                route.fulfill(json={"folders": [folder], "error": None})
            elif path == "/api/v1/library/search":
                found = {
                    "source": "lab/kill.sql",
                    "title": "Kill",
                    "first_line": 1,
                    "last_line": 9,
                    "only_reads": False,
                    "licensed": True,
                    "text": "<img src=x onerror=alert(1)>",
                }
                route.fulfill(json={"parts": [found], "by_meaning": True, "far": True})
            elif path == "/api/v1/approvals":
                route.fulfill(json=[approval])
            elif path.startswith("/api/v1/approvals/"):
                approval.update(status="approved", outcome="done")
                route.fulfill(json=approval)
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 390, "height": 840})
            page.set_default_timeout(4500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.on("dialog", lambda d: d.accept())
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.evaluate("setLang('it'); switchView('sentinel')")
            page.evaluate("document.getElementById('adminTokenInput').value = 'secret'")

            page.click("[data-alert-action=diagnose]")
            page.wait_for_selector(".diagnosis >> text=Problema reale")
            page.wait_for_selector("text=Verificato ora: il problema c’è ancora.")
            self.assertEqual(page.locator(".diagnosis b").count(), 0)
            self.assertEqual(page.locator(".diagnosis >> text=modifica il database").count(), 1)
            self.assertEqual(page.locator(".diagnosis >> text=sola lettura").count(), 2)
            self.assertEqual(page.locator(".diagnosis >> text=scritto dal modello").count(), 1)
            page.click(".diagnosis summary:has-text('Fatti (2)')")
            self.assertEqual(page.inner_text(".diagnosis li strong"), "96%")
            page.click(".diagnosis .note-text summary")
            self.assertEqual(page.locator(".diagnosis .note-text a").count(), 1)
            self.assertEqual(page.locator(".note-text img").count(), 0)
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            self.assertIn("lab/pool.sql:7", page.inner_text(".diagnosis"))
            self.assertEqual(page.locator(".diagnosis i").count(), 0)
            page.wait_for_selector("#libraryFolders >> text=ricerca per significato pronta al 40%")
            page.fill("#librarySearch", "termina una sessione")
            page.press("#librarySearch", "Enter")
            page.click("#libraryList summary")
            self.assertIn("Niente è vicino", page.inner_text("#libraryMessage"))
            found = page.inner_text("#libraryList")
            for words in ("può modificare il database", "opzione Oracle a pagamento", "lab/kill.sql:1-9", "<img"):
                self.assertIn(words, found)
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            # A second press shows the saved one, without asking again.
            page.click("[data-alert-action=diagnose]")
            page.wait_for_selector("[data-alert-action=diagnose]:enabled")
            self.assertEqual(sum(path.endswith("/diagnose") for _, path, _ in calls), 1)

            page.click("#notePanel summary")
            page.fill("#noteForm [name=title]", "Perché è lento?")
            page.fill("#noteForm [name=codes]", "slow, ORA-00060")
            page.fill("#noteForm [name=body]", "Guarda il piano.")
            page.click("#noteForm button")
            page.wait_for_selector("#noteList >> text=Perché è lento?")
            self.assertEqual(notes[1]["name"], "perche-e-lento")
            self.assertEqual(notes[1]["codes"], ["slow", "ORA-00060"])
            page.click("#noteList summary:has-text('Perché')")
            page.click("[data-note-remove=perche-e-lento]")
            page.wait_for_selector("#noteList >> text=Perché è lento?", state="detached")

            waiting = page.locator("#view-sentinel .approvals")
            self.assertIn("Rimuovi il database e il suo storico", waiting.inner_text())
            self.assertIn("aveva letto testo esterno", waiting.inner_text())
            waiting.locator("[data-answer=approve]").click()
            page.wait_for_selector("#view-sentinel .approvals >> text=Eseguito")
            self.assertEqual(calls[-1], ("POST", "/api/v1/approvals/p1/approve", "secret"))
            self.assertEqual(errors, [])
            browser.close()

    def test_databases(self):
        targets = []
        errors = []
        requests = []

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/sentinel/fleet"):
                route.fulfill(
                    json={
                        "total_fleet": len(targets),
                        "matched_count": len(targets),
                        "alphabet_counts": {},
                        "gateway_rollups": [],
                        "items": targets,
                    }
                )
            elif path.endswith("/sentinel/discovery"):
                base = {"confirmed": True, "local_only": False, "tls": None, "open_access": False}
                base["registered_as"] = None
                found = [
                    {**base, "address": "192.0.2.7", "port": 5433, "engine": "postgresql", "tls": False},
                    {**base, "address": "192.0.2.8", "port": 6379, "engine": "valkey", "open_access": True},
                ]
                found.append({**found[0], "address": "192.0.2.9", "local_only": True, "confirmed": False})
                problems = [{"address": "192.0.2.9", "message": "<i>SSH</i>"}]
                last = {"addresses": 3, "interrupted": False, "found": found, "problems": problems}
                status = {"addresses": 3, "ssh": False, "running": False, "error": None, "last": None}
                route.fulfill(json=last if req.method == "POST" else status)
            elif path.endswith("/fleet/audit"):
                ok = {"status": "pass", "issues": [], "not_measured": []}
                found = [
                    {"code": "connections", "value": 91.4, "message": "Connections used: 91.4%"},
                    {"code": "future_check", "value": None, "message": "A newer check"},
                ]
                report = dict.fromkeys(("census", "performance", "replication", "best_practices"), ok)
                report["capacity"] = {**ok, "status": "warning", "issues": found}
                route.fulfill(json=[{"database": "orders", "overall": "warning", **report}])
            elif path.endswith("/orders/trend"):
                hours = int(urlsplit(req.url).query.removeprefix("hours="))
                step = hours * 25
                start = 1_798_000_000
                points = [{"at": start + i * step, "checks": 2, "offline": 0} for i in range(144)]
                for i, point in enumerate(points):
                    if 50 <= i < 60:
                        point["offline"] = 2
                    else:
                        point |= {"connections_used_percent": 10 + i / 2, "database_bytes": 5 * 1024**3}
                trend = {"from": start, "until": start + 144 * step, "step_seconds": step, "points": points}
                route.fulfill(json=trend)
            elif "/sentinel/targets" in path:
                requests.append((req.method, path, req.headers.get("x-nero-admin-token")))
                if not req.headers.get("x-nero-admin-token"):
                    route.fulfill(status=401, body="admin token required")
                elif req.method == "DELETE":
                    targets.clear()
                    route.fulfill(status=204)
                elif path.endswith("/check"):
                    targets[0].update(state="offline", error="<b>connection refused</b>")
                    route.fulfill(json=targets[0])
                else:
                    targets.append({**req.post_data_json, "state": "unknown", "error": None, "problems": []})
                    route.fulfill(status=201, json={"target": targets[0], "persisted": True})
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 390, "height": 840})
            page.set_default_timeout(4500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.evaluate("setLang('it'); switchView('sentinel')")
            page.wait_for_selector("text=Nessun database registrato")
            page.evaluate("document.getElementById('adminTokenInput').value = 'secret'")
            page.click("#discoveryPanel summary")
            page.click("#discoveryRun")
            page.wait_for_selector("#discoveryPanel >> text=Accesso senza password")
            page.wait_for_selector("#discoveryPanel >> text=<i>SSH</i>")
            self.assertEqual(page.locator("[data-found]").count(), 2)
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.click("[data-found] >> nth=0")
            self.assertEqual(page.input_value("#targetForm [name=host]"), "192.0.2.7")
            self.assertEqual(page.input_value("#targetForm [name=port]"), "5433")
            page.fill("#targetForm [name=port]", "5432")
            page.evaluate("document.getElementById('adminTokenInput').value = ''")
            page.fill("#targetForm [name=name]", "orders")
            page.fill("#targetForm [name=host]", "orders.example.com")
            page.fill("#targetForm [name=username]", "nero_monitor")
            page.fill("#targetForm [name=credential_ref]", "ORDERS_DB")
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.click("#targetForm button")
            page.wait_for_selector("text=Inserisci prima il token amministratore")
            page.evaluate("document.getElementById('adminTokenInput').value = 'secret'")
            page.click("#targetForm button")
            page.wait_for_selector("#fleetList >> text=Non verificato")
            self.assertEqual(targets[0]["port"], 5432)
            self.assertNotIn("database", targets[0])
            page.click("[data-target-action=check]")
            page.wait_for_selector("#fleetList >> text=<b>connection refused</b>")
            page.evaluate("runFleetAudit()")
            page.wait_for_selector("text=Capacità: Attenzione · Connessioni al 91% · A newer check")
            targets[0].update(
                engine="oracle",
                oracle={
                    "role": "PRIMARY",
                    "instances": [{"name": "FREE", "status": "OPEN"}],
                    "containers": [{"name": "FREEPDB1", "open_mode": "READ WRITE"}],
                    "waits": [{"event": "<i>enq: TX</i>", "wait_class": "Application", "sessions": 2}],
                    "sga_bytes": 1610612736,
                    "pga_bytes": None,
                },
            )
            page.evaluate("loadFleet()")
            page.evaluate("grafanaUrl = 'http://grafana.example.com'")
            page.click("[data-trend] > summary")
            page.wait_for_selector(".trend >> text=93,06%")
            self.assertEqual(page.locator(".trend").count(), 3)
            used = page.locator("[data-measure=connections_used_percent]")
            self.assertIn("max 81,5%", used.inner_text())
            self.assertEqual(used.locator(".trend-line").count(), 2)
            used.locator("svg").hover()
            self.assertRegex(used.locator(".trend-times").inner_text(), r"4[56](,5)?%")
            page.click("[data-trend-hours='168']")
            page.wait_for_selector("[data-trend-hours='168'][aria-pressed=true]")
            href = page.get_attribute("[data-trend] a", "href")
            self.assertEqual(href, "http://grafana.example.com/d/nero-databases-it?var-target=orders")
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.evaluate("loadFleet()")
            page.wait_for_selector("[data-trend][open] .trend")
            page.click("#fleetList .row summary")
            page.wait_for_selector("#fleetList >> text=Memoria: SGA 1,5 GiB")
            page.wait_for_selector("#fleetList >> text=Attese in corso: <i>enq: TX</i> ×2")
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.once("dialog", lambda dialog: dialog.accept())
            page.click("[data-target-action=remove]")
            page.wait_for_selector("text=Nessun database registrato")
            self.assertEqual(requests[-1], ("DELETE", "/api/v1/sentinel/targets/orders", "secret"))
            self.assertEqual(errors, [])
            browser.close()


    def test_monitors(self):
        monitors = []
        errors = []

        def respond(route):
            req = route.request
            path = urlsplit(req.url).path
            if path == "/":
                route.fulfill(body=HTML.read_text(encoding="utf-8"), content_type="text/html")
            elif path.endswith("/sentinel/monitors") and req.method == "POST":
                body = req.post_data_json
                monitors.append({**body, "state": "unknown", "error": None, "problems": [], "plain_text": False})
                route.fulfill(status=201, json=monitors[0])
            elif path.endswith("/sentinel/monitors"):
                route.fulfill(json=monitors)
            elif path.endswith("/office/check"):
                problem = {"object": "db-01", "severity": "critical", "since": None, "handled": False}
                disk = {**problem, "check": "Filesystem /", "message": "<b>93% used</b>"}
                down = {**problem, "object": "web-01", "check": "", "message": "no answer", "handled": True}
                monitors[0].update(state="online", objects=4, objects_down=1, truncated=False)
                monitors[0].update(problems=[disk, down], version="2.4.0p44", plain_text=True)
                route.fulfill(json=monitors[0])
            elif "/sentinel/monitors/office" in path and req.method == "DELETE":
                monitors.clear()
                route.fulfill(status=204)
            else:
                route.fulfill(status=503, json={})

        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=pw.chromium.executable_path)
            page = browser.new_page(locale="it-IT", viewport={"width": 390, "height": 840})
            page.set_default_timeout(4500)
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", respond)
            page.goto("http://localhost/")
            page.evaluate("setLang('it'); switchView('sentinel')")
            page.evaluate("document.getElementById('adminTokenInput').value = 'secret'")
            page.click("#monitorPanel > summary")
            page.fill("#monitorForm [name=name]", "office")
            page.fill("#monitorForm [name=address]", "https://monitoring.example.com/prod")
            page.click("#monitorForm button")
            page.wait_for_selector("#monitorList >> text=Non verificato")
            self.assertNotIn("username", monitors[0])
            page.click("[data-monitor-action=check]")
            page.wait_for_selector("#monitorList >> text=4 controllati, 1 non attivi")
            page.wait_for_selector("#monitorList >> text=Connessione non cifrata")
            page.click("#monitorList summary")
            page.wait_for_selector("#monitorList >> text=<b>93% used</b>")
            page.wait_for_selector("#monitorList >> text=Gestito")
            self.assertEqual(page.evaluate("document.documentElement.scrollWidth"), 390)
            page.once("dialog", lambda dialog: dialog.accept())
            page.click("[data-monitor-action=remove]")
            page.wait_for_function("!document.querySelector('[data-monitor]')")
            self.assertEqual(errors, [])
            browser.close()


if __name__ == "__main__":
    unittest.main()
