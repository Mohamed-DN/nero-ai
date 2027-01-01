"""Local, single-operator Nero AI console with an opt-in Nero Hub mailbox."""

import argparse
import hashlib
import http.client
import json
import os
import re
import secrets
import socket
import sqlite3
import subprocess
import sys
import threading
import time
import uuid
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HTML = Path(__file__).resolve().parents[1] / "crates/nero-control-plane/src/static/index.html"
ACTOR = "nero-ai"
LOOP = "127.0.0.1"
APP = "http://127.0.0.1:8000"


# Only protocol constants cross the protected mailbox. Never interpolate a draft or file.
ADVICE = {
    topic: f"Plan only. No tools or data access. For {label}, reply to nero-ai on this ticket with exactly CHECK missing, CHECK duplicates or CHECK numbers."
    for topic, label in (("quality", "record quality"), ("import", "import validation"), ("stats", "numeric analysis"))
}


def opaque(*parts):
    return hashlib.sha256(json.dumps(parts).encode()).hexdigest()[:32]


# Only installed NERO services are managed. No command, path or container name comes from HTTP.
GROUPS = (
    {"postgres": 5432, "valkey": 6379, "opa": 8181, "qdrant": 6333},
    {"victoriametrics": 8428, "phoenix": 6006, "grafana": 3000, "searxng": 8888},
    {"basalt-bridge": 0, "ollama-bridge": 0, "gpu-managerd": 8091, "model-routerd": 8090, "tool-gatewayd": 8092},
    {"apid": 8000, "proxy": 8080, "playwright-mcp": 0},
)
LABELS = {
    "postgres": "PostgreSQL", "valkey": "Valkey", "opa": "OPA", "qdrant": "Qdrant",
    "victoriametrics": "VictoriaMetrics", "phoenix": "Phoenix", "grafana": "Grafana",
    "searxng": "SearXNG", "gpu-managerd": "GPU", "model-routerd": "Model Router",
    "tool-gatewayd": "Tool Gateway", "apid": "NERO API", "proxy": "Proxy",
    "basalt-bridge": "Basalt Bridge", "ollama-bridge": "Ollama Bridge", "playwright-mcp": "Playwright",
}


def local_command(*args, timeout=30):
    return subprocess.run(
        args, stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout, check=True,
        encoding="utf-8", errors="replace", creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    ).stdout


def containers():
    rows = local_command("podman", "ps", "-a", "--filter", "name=nero-", "--format", "{{.Names}} {{.State}}")
    return dict(line.split(maxsplit=1) for line in rows.splitlines() if " " in line)


def listening(port):
    try:
        with socket.create_connection((LOOP, port), timeout=.4):
            return True
    except OSError:
        return False


def native_ready(port):
    endpoints = {8088: "/v1/models", 11434: "/api/tags", 8093: "/health", 8000: "/api/v1/health"}
    if port not in endpoints:
        return listening(port)
    try:
        with closing(http.client.HTTPConnection(LOOP, port, timeout=2)) as conn:
            conn.request("GET", endpoints[port])
            response = conn.getresponse()
            return response.status == 200 and isinstance(json.loads(response.read(1048576)), dict)
    except (OSError, ValueError, http.client.HTTPException):
        return False


def bridge_ready(name):
    endpoint = {"basalt-bridge": "8081/v1/models", "ollama-bridge": "11435/api/tags"}[name]
    try:
        code = local_command("podman", "exec", "nero-apid", "curl", "--max-time", "3",
                             "-s", "-o", "/dev/null", "-w", "%{http_code}",
                             "http://host.containers.internal:" + endpoint, timeout=6)
        return code.strip() == "200"
    except (OSError, subprocess.SubprocessError):
        return False


class Services:
    def __init__(self):
        self.lock = threading.Lock()
        self.busy = False
        self.states = {}

    def request(self, action):
        with self.lock:
            if action == "start" and not self.busy:
                self.busy = True
                self.states = {"Podman": "waiting"}
                threading.Thread(target=self.start, daemon=True).start()
            return {"busy": self.busy, "items": [{"name": k, "state": v} for k, v in self.states.items()]}

    def mark(self, name, state):
        with self.lock:
            self.states[name] = state

    def start(self):
        try:
            self.resume()
        except (OSError, ValueError, subprocess.SubprocessError):
            self.mark("Podman", "failed")
        finally:
            with self.lock:
                for key in self.states:
                    if self.states[key] == "waiting":
                        self.states[key] = "failed"
                self.busy = False

    def resume(self):
        try:
            inventory = containers()
        except subprocess.CalledProcessError:
            if sys.platform not in ("win32", "darwin"):
                raise
            local_command("podman", "machine", "start", timeout=100)
            inventory = containers()
        self.mark("Podman", "running")
        installed = {}
        for group in GROUPS:
            stopped = []
            for name, port in group.items():
                container = "nero-" + name
                if container not in inventory:
                    if name in ("apid", "postgres", "valkey", "opa", "model-routerd", "gpu-managerd", "tool-gatewayd"):
                        self.mark(LABELS[name], "failed")
                    continue
                installed[name] = port
                self.mark(LABELS[name], "waiting")
                if inventory[container] != "running":
                    stopped.append(container)
            if stopped:
                try:
                    local_command("podman", "start", *stopped, timeout=60)
                except subprocess.SubprocessError:
                    pass  # Confirm individual outcomes below, including partial starts.
            for name, port in group.items():
                if name in installed and port and native_ready(port):
                    self.mark(LABELS[name], "running")
        native = {}
        if sys.platform == "win32":
            native = {"Basalt": 8088, "Ollama": 11434}
            root = HTML.parents[4]
            voice = "services/nero-voice/.venv/Scripts/python.exe"
            if (root / ".git").is_file() and not (root / voice).is_file():
                root = Path(local_command("git", "-C", str(root), "rev-parse", "--path-format=absolute",
                                          "--git-common-dir").strip()).parent
            if (root / voice).is_file():
                native["NERO Voice"] = 8093
            for name in native:
                self.mark(name, "waiting")
            try:
                local_command("powershell.exe", "-NoProfile", "-NonInteractive", "-File",
                              str(Path(__file__).with_name("start-nero.ps1")), "-SkipCompose",
                              "-WithBasalt", "-WithVoice", "-ResumeOnly", timeout=90)
            except (OSError, subprocess.SubprocessError):
                self.mark("NERO Launcher", "failed")
        verified = set()
        for attempt in range(25):
            current = containers()
            pending = False
            for name, port in installed.items():
                active = current.get("nero-" + name) == "running"
                ready = active and (not port or native_ready(port))
                if ready and name in ("basalt-bridge", "ollama-bridge") and name not in verified:
                    ready = bridge_ready(name)
                    if ready:
                        verified.add(name)
                self.mark(LABELS[name], "running" if ready else "waiting" if active else "failed")
                pending |= active and not ready
            for name, port in native.items():
                ready = native_ready(port)
                self.mark(name, "running" if ready else "waiting")
                pending |= not ready
            if not pending or attempt == 24:
                break
            time.sleep(2)


class Hub:
    def __init__(self, directory, database):
        self.home = directory.resolve(strict=True)
        self.db = database.resolve(strict=True)
        self.results = {}
        self.services = Services()
        self.lock = threading.Lock()
        self.binary = self.home / ("nero-hub.exe" if os.name == "nt" else "nero-hub")

    def command(self, *args):
        return subprocess.check_output(
            [self.binary, *args],
            env=dict(os.environ, NERO_HUB_DB=str(self.db)),
            timeout=6,
            encoding="utf-8",
            stderr=subprocess.DEVNULL,
        ).strip()

    def read(self):
        db = sqlite3.connect(self.db.as_uri() + "?mode=ro", uri=True, timeout=2)
        db.row_factory = sqlite3.Row
        return db

    def snapshot(self):
        now = int(time.time())
        routes = []
        with closing(self.read()) as db:
            tables = {r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
            roster = dict(db.execute("SELECT actor,bucket FROM roster ORDER BY actor"))
            if ACTOR not in roster:
                raise ValueError("unregistered")
            for name, provider in roster.items():
                if name in (ACTOR, "desk") or name.startswith("linked-"):
                    continue
                routes.append(
                    dict(id=opaque("mail", name), actor=name, provider=provider, project="", mode="mail")
                )
            config = self.home / "runners.local.json"
            runners = json.loads(config.read_text(encoding="utf-8-sig")) if config.exists() else {}
            if "presence" in tables:
                for row in db.execute("SELECT * FROM presence ORDER BY updated DESC LIMIT 100"):
                    name = row["actor"]
                    if name == ACTOR or name not in roster:
                        continue
                    age = now - row["updated"]
                    live = 0 <= age < 1800 and row["state"] == "idle" and not name.startswith("linked-")
                    mode = "knock" if live else "history"
                    runner = runners.get(row["project"], {}).get(name, {})
                    binding = runner.get("bindings", {}).get(row["handle"])
                    if "deliveries" in tables:
                        saved = db.execute(
                            """SELECT session FROM deliveries WHERE actor=? AND project=? AND handle=?
                            AND phase='confirmed' ORDER BY updated DESC LIMIT 1""",
                            (name, row["project"], row["handle"]),
                        ).fetchone()
                        if saved:
                            binding = saved[0]
                    if (
                        live
                        and binding
                        and ACTOR in runner.get("helpers", [])
                        and (self.home / "wake.py").is_file()
                    ):
                        mode = "resume"
                    routes.append(
                        dict(
                            id=opaque(name, row["project"], row["handle"], mode, binding),
                            actor=name,
                            provider=roster[name],
                            project=row["project"],
                            mode=mode,
                            state=row["state"] if 0 <= age < 1800 else "stale",
                            updated=row["updated"],
                            load=row["load"],
                            handle=row["handle"],
                        )
                    )
            profile = self.home / "desktop.local.json"
            if profile.exists() and "antigravity" in roster:
                cfg = json.loads(profile.read_text(encoding="utf-8-sig"))
                for project, sid in cfg.get("projects", {}).items():
                    if re.fullmatch("[A-Z0-9_]{1,24}", project):
                        routes.insert(
                            0,
                            dict(
                                id=opaque("desktop", project, str(uuid.UUID(sid))),
                                actor="antigravity",
                                provider="gemini",
                                project=project,
                                mode="desktop" if ACTOR in cfg["senders"] else "history",
                            ),
                        )
            bridge = "desktop_queue" in tables
            phase = "q.phase" if bridge else "NULL"
            join = "LEFT JOIN desktop_queue q ON q.id=e.id" if bridge else ""
            history = [
                dict(r)
                for r in db.execute(
                    f"""SELECT e.id,e.ts,e.ticket,e.note,e.actor,m.recipient,
                m.seen,{phase} AS phase FROM events e JOIN mail m USING(id) {join}
                WHERE (e.actor=? OR m.recipient=?) AND e.kind IN ('tell','wake','route')
                ORDER BY e.id DESC LIMIT 60""",
                    (ACTOR, ACTOR),
                )
            ]
            requests = {(row["ticket"], row["recipient"]): row["id"] for row in history
                        if row["actor"] == ACTOR and row["note"] in ADVICE.values()
                        and re.fullmatch(r"NA-PRIVATE-[A-F0-9]{20}", row["ticket"])}
            with self.lock:
                for event in history:
                    prior = requests.get((event["ticket"], event["actor"]))
                    if prior and prior < event["id"] and event["recipient"] == ACTOR:
                        match = re.fullmatch(r"CHECK (missing|numbers|duplicates)", event["note"])
                        if match:
                            event["check"] = match[1]
                    if event["id"] in self.results:
                        event["phase"], event["answer"] = self.results[event["id"]]
            edges = [
                dict(r)
                for r in db.execute("""
                SELECT e.id,e.ts,e.actor,m.recipient,m.seen,e.kind
                FROM events e JOIN mail m USING(id)
                JOIN roster a ON a.actor=e.actor JOIN roster b ON b.actor=m.recipient
                WHERE e.kind IN ('tell','wake','route')
                AND e.actor NOT LIKE 'linked-%' AND m.recipient NOT LIKE 'linked-%'
                ORDER BY e.id DESC LIMIT 50""")
            ]
        return dict(routes=routes, history=history, edges=edges)

    def advise(self, data):
        if set(data) != {"advice", "route", "key"}:
            raise ValueError("unexpected field")
        key = data["key"]
        if not isinstance(key, str) or not re.fullmatch("[a-f0-9]{32}", key):
            raise ValueError("key")
        route = next((r for r in self.snapshot()["routes"]
                      if r["mode"] == "mail" and r["id"] == data["route"]), None)
        if not route or data["advice"] not in ADVICE:
            raise ValueError("advice")
        actor = route["actor"]
        ticket = "NA-PRIVATE-" + key[:20].upper()
        who, number = self.command("tell", ACTOR, ticket, actor, key, ADVICE[data["advice"]]).split("#")
        if who != actor or not number.isdigit():
            raise ValueError("receipt")
        return {"ticket": ticket, "id": int(number)}

    def team(self, data):
        key, mode, task, members = (data[k] for k in ("key", "mode", "message", "members"))
        if not re.fullmatch("[a-f0-9]{32}", key) or mode not in ("team", "orchestra", "master"):
            raise ValueError("team")
        allowed = {r["actor"] for r in self.snapshot()["routes"] if r["mode"] == "mail"}
        if (
            not isinstance(members, list)
            or not 2 <= len(members) <= 6
            or len(set(members)) != len(members)
            or not set(members) <= allowed
            or not isinstance(task, str)
            or not task.strip()
            or not task.isprintable()
        ):
            raise ValueError("members or task")
        lead = members[0]
        ticket = "NA-" + mode.upper() + "-" + key[:20]
        orders = {}
        for i, actor in enumerate(members):
            if mode == "team":
                role = "Independent review. Reply to nero-ai."
            elif mode == "orchestra":
                role = (
                    "Lead. Collect from " + ",".join(members[1:]) + " and synthesize to nero-ai."
                    if i == 0
                    else f"Worker. Report to {lead} and nero-ai."
                )
            else:
                peer = members[(i + 1) % len(members)]
                role = f"Peer lead. Compare with {peer}. Send verdict to nero-ai."
            orders[actor] = role + " Same ticket. " + task
        if max(map(len, orders.values())) > 240:
            raise ValueError("length")
        # Reserve the whole plan before delivery. A lost response must never replay a partial run.
        with closing(sqlite3.connect(self.db, timeout=3)) as db:
            db.execute(
                "CREATE TABLE IF NOT EXISTS console_runs(ticket TEXT PRIMARY KEY, digest TEXT, receipts TEXT)"
            )
            digest = opaque(key, mode, members, task)
            with db:
                inserted = db.execute("INSERT OR IGNORE INTO console_runs VALUES(?,?,NULL)", (ticket, digest))
            if not inserted.rowcount:
                prior, receipts = db.execute(
                    "SELECT digest,receipts FROM console_runs WHERE ticket=?", (ticket,)
                ).fetchone()
                if prior != digest or receipts is None:
                    raise ValueError("conflict or interrupted")
                return json.loads(receipts)
            result = dict(ticket=ticket, receipts={})
            for actor, order in orders.items():
                try:
                    who, number = self.command("tell", ACTOR, ticket, actor, opaque(key, actor), order).split(
                        "#"
                    )
                    if who != actor or not number.isdigit():
                        raise ValueError("receipt")
                    result["receipts"][actor] = int(number)
                except (ValueError, OSError, subprocess.SubprocessError):
                    result["receipts"][actor] = None
            with db:
                db.execute("UPDATE console_runs SET receipts=? WHERE ticket=?", (json.dumps(result), ticket))
            return result

    def run_review(self, project, number):
        # Only the existing local runner may resolve and resume a native conversation.
        try:
            reply = subprocess.check_output(
                [
                    sys.executable,
                    "-E",
                    "-s",
                    "-X",
                    "utf8",
                    self.home / "wake.py",
                    ACTOR,
                    project,
                    str(number),
                ],
                env=dict(os.environ, NERO_HUB_DB=str(self.db)),
                cwd=self.home,
                timeout=330,
                stderr=subprocess.DEVNULL,
                encoding="utf-8",
                errors="replace",
            ).strip()
            result = ("ack", reply[:4000]) if reply else ("review", "")
        except (OSError, subprocess.SubprocessError):
            result = ("review", "")
        with self.lock:
            self.results[number] = result

    def send(self, data):
        key, message = data["key"], data["message"]
        if not isinstance(key, str) or not re.fullmatch("[a-f0-9]{32}", key):
            raise ValueError("key")
        if (
            not isinstance(message, str)
            or not message.strip()
            or len(message) > 240
            or not message.isprintable()
        ):
            raise ValueError("text")
        route = next((r for r in self.snapshot()["routes"] if r["id"] == data["route"]), None)
        if not route or route["mode"] == "history":
            raise ValueError("unavailable")
        actor = route["actor"]
        ticket = "NA-" + key
        if route["mode"] == "desktop":
            ticket = "PROJECT-" + route["project"] + "-" + key[:24]
            receipt = self.command("wake", ACTOR, ticket, actor, key, message)
        elif route["mode"] in ("knock", "resume"):
            receipt = self.command(
                "knock", ACTOR, route["project"], ticket, actor, route["handle"], "same", key, message
            )
        else:
            receipt = self.command("tell", ACTOR, ticket, actor, key, message)
        who, number = receipt.split("#")
        if who != actor or not number.isdigit():
            raise ValueError("receipt")
        if route["mode"] == "resume":
            with self.lock:
                if int(number) not in self.results:
                    self.results[int(number)] = ("sending", "")
                    threading.Thread(
                        target=self.run_review, args=(route["project"], int(number)), daemon=True
                    ).start()
        if route["mode"] == "desktop":
            # The bridge rechecks the sender, project, unread receipt, locks and meter.
            result = subprocess.run(
                [sys.executable, "-I", self.home / "desktop_bridge.py", "queue", ACTOR, number],
                timeout=6,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            if result.returncode:
                return dict(id=int(number), review=True)
        return dict(id=int(number))


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, data):
        body = json.dumps(data).encode()
        self.headers_for(status, "application/json", len(body))
        self.wfile.write(body)

    def headers_for(self, status, mime, size=None):
        self.answered = True
        self.send_response(status)
        if self.path == "/hub" and self.headers.get("Origin") == APP:
            self.send_header("Access-Control-Allow-Origin", APP)
            self.send_header("Access-Control-Allow-Headers", "Content-Type, X-Console-Key, X-Nero-Hub")
            self.send_header("Access-Control-Allow-Methods", "GET, POST")
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        if size is not None:
            self.send_header("Content-Length", str(size))
        self.end_headers()

    def handle_request(self):
        origin = f"http://{LOOP}:{self.server.server_port}"
        app = (
            self.path == "/hub"
            and self.headers.get("Origin") == APP
            and self.headers.get("Sec-Fetch-Site") == "same-site"
        )
        if "http://" + self.headers.get("Host", "") != origin or (
            not app and self.headers.get("Origin", origin) != origin
        ):
            return self.reply(403, {})
        if app and self.command == "OPTIONS":
            return self.reply(200, {})
        if self.path == "/" and self.command == "GET":
            page = HTML.read_bytes().replace(
                b"<head>",
                b"""<head><script>
            if (!/^#hub=[A-Za-z0-9_-]{43}$/.test(location.hash) && !sessionStorage.getItem('nero-console-access')) {
              location.replace('/open');
            }
            </script>""",
                1,
            )
            self.headers_for(200, "text/html; charset=utf-8", len(page))
            self.wfile.write(page)
            return
        if self.path == "/open" and self.command == "GET":
            page = b"""<!doctype html><meta charset="utf-8"><title>Nero AI</title>
            <body style="background:#0e1012;color:#eceef2;font:17px system-ui;margin:12vw">
            <h1>Nero AI</h1><p>Apri il collegamento personale <b>Open Nero AI.html</b> nella cartella
            <code>.nero-console</code> del tuo profilo.</p>
            <p>Open your personal <b>Open Nero AI.html</b> file in the <code>.nero-console</code> folder.</p>"""
            self.headers_for(200, "text/html; charset=utf-8", len(page))
            self.wfile.write(page)
            return
        if (not app and self.headers.get("Sec-Fetch-Site") != "same-origin") or self.headers.get(
            "Transfer-Encoding"
        ):
            return self.reply(403, {})
        if not app and self.command != "GET" and self.headers.get("Origin") != origin:
            return self.reply(403, {})
        if not secrets.compare_digest(
            self.headers.get("X-Console-Key", "").encode(), self.server.access.encode()
        ):
            return self.reply(401, {})
        try:
            self.connection.settimeout(10)
            size = int(self.headers.get("Content-Length", 0))
            if not 0 <= size <= 1048576:
                return self.reply(413, {})
            body = self.rfile.read(size)
            if self.path == "/hub" and self.headers.get("X-Nero-Hub") == "1":
                if self.command == "GET":
                    snap = self.server.hub.snapshot()
                    for route in snap["routes"]:
                        route.pop("handle", None)
                    snap["advice"] = ADVICE
                    return self.reply(200, snap)
                if (
                    self.command == "POST"
                    and size <= 4096
                    and self.headers.get_content_type() == "application/json"
                ):
                    data = json.loads(body)
                    if not isinstance(data, dict):
                        return self.reply(400, {})
                    if "advice" in data:
                        try:
                            return self.reply(200, self.server.hub.advise(data))
                        except (TypeError, ValueError):
                            return self.reply(400, {})
                    if "services" in data:
                        if len(data) != 1 or data["services"] not in ("start", "status"):
                            return self.reply(400, {})
                        return self.reply(200, self.server.hub.services.request(data["services"]))
                    send = self.server.hub.team if "mode" in data else self.server.hub.send
                    return self.reply(200, send(data))
                return self.reply(400, {})
            if not self.path.startswith("/api/v1/") or ".." in self.path or "\\" in self.path:
                return self.reply(404, {})
            self.forward(body)
        except (
            ValueError,
            TypeError,
            KeyError,
            sqlite3.Error,
            subprocess.SubprocessError,
            OSError,
            http.client.HTTPException,
        ):
            if not getattr(self, "answered", False):
                self.reply(503, {})

    def forward(self, body):
        # Fixed local backend. Never forward cookies, redirects or user-selected hosts.
        allowed = ("Content-Type", "Idempotency-Key", "X-Nero-Admin-Token", "Accept")
        headers = {k: self.headers[k] for k in allowed if k in self.headers}
        with closing(http.client.HTTPConnection(LOOP, 8000, timeout=300)) as conn:
            conn.request(self.command, self.path, body or None, headers)
            res = conn.getresponse()
            self.answered = True
            self.send_response(res.status)
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("X-Frame-Options", "DENY")
            for name, value in res.getheaders():
                if name.lower() == "content-type" or name.lower().startswith("x-nero-memory-"):
                    self.send_header(name, value)
            self.end_headers()
            while chunk := res.read1(65536):
                self.wfile.write(chunk)

    do_GET = do_POST = do_DELETE = do_OPTIONS = handle_request


def write_entry(folder, access, port):
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    entry = folder / "Open Nero AI.html"
    temp = folder / (secrets.token_hex(12) + ".tmp")
    with os.fdopen(os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf-8") as out:
        out.write(f"""<!doctype html><meta name="referrer" content="no-referrer"><title>Nero AI</title>
        <script>location.replace("http://127.0.0.1:{port}/#hub={access}")</script>""")
    temp.replace(entry)
    return entry


def serve():
    parser = argparse.ArgumentParser()
    parser.add_argument("--hub", type=Path, required=True)
    parser.add_argument("--db", type=Path, required=True)
    args = parser.parse_args()
    with ThreadingHTTPServer((LOOP, 8786), Handler) as server:
        server.hub = Hub(args.hub, args.db)
        server.hub.command("join", ACTOR)
        server.access = secrets.token_urlsafe(32)
        print(write_entry(Path.home() / ".nero-console", server.access, server.server_port), flush=True)
        server.serve_forever()


if __name__ == "__main__":
    serve()
