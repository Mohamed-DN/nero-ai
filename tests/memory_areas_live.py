"""Work and personal memory across restarts, on a real PostgreSQL (ADR-0036).

    NERO_API_BIN=target/debug/nero-apid NERO_DATABASE_URL=postgres://... \
        python tests/memory_areas_live.py

The database needs all migrations. The model is a stand-in that stores one memory with a tool and
keeps every prompt it gets, so that the test reads what really reached it.
"""

import json
import os
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

API = "127.0.0.1:18071"
WORK = "The renewal meeting is on Tuesday with Acme Lathes"
HOME = "The renewal meeting is on Thursday with Doctor Quince"
LATER = "The renewal meeting moved to Monday at the lathe factory"
prompts = []


class Model(BaseHTTPRequestHandler):
    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if "messages" not in request:
            self.send_error(404)
            return
        prompts.append(json.dumps(request))
        message = {"role": "assistant", "content": "Noted."}
        told = request["messages"][-1]
        if told["role"] == "user" and "REMEMBER" in told["content"]:
            written = json.dumps({"subject": "tool note", "content": told["content"]})
            call = {"name": "memory_write", "arguments": written}
            message |= {
                "content": "",
                "tool_calls": [{"id": "1", "type": "function", "function": call}],
            }
        body = json.dumps({"choices": [{"message": message}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def call(method, path, body=None):
    request = urllib.request.Request(
        f"http://{API}/api/v1{path}",
        method=method,
        data=None if body is None else json.dumps(body).encode(),
        headers={"Content-Type": "application/json", "X-Nero-Admin-Token": "live-test"},
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return response.status, json.loads(response.read() or b"null")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode()


def start(model_port, skills):
    env = os.environ | {
        "NERO_API_BIND": API,
        "NERO_ADMIN_TOKEN": "live-test",
        "NERO_SKILLS_DIR": skills,
    }
    for name in ("LLM_BASE_URL", "BASALT_BASE_URL"):
        env["NERO_" + name] = f"http://127.0.0.1:{model_port}/v1"
    server = subprocess.Popen([os.environ["NERO_API_BIN"]], env=env)
    for _ in range(100):
        try:
            if call("GET", "/health")[0] == 200:
                return server
        except OSError:
            time.sleep(0.1)
    server.kill()
    raise SystemExit("nero-apid did not start")


def stop(server):
    server.terminate()
    server.wait(timeout=15)


def chat(message, **extra):
    """Sends a message, and returns the answer with all that the model was given."""
    prompts.clear()
    status, answer = call("POST", "/chat", {"message": message, "profile": "general", **extra})
    assert status == 200, (status, answer)
    return answer, "\n".join(prompts)


def remember(content, area):
    item = {
        "kind": "fact",
        "subject": "renewal",
        "content": content,
        "trust": "user",
        "area": area,
        "embedding": None,
    }
    status, saved = call("POST", "/memory/items", item)
    assert status == 201, (status, saved)
    return saved["id"]


def main():
    model = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=model.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory() as skills:
        server = start(model.server_port, skills)
        try:
            remember(WORK, "work")
            remember(HOME, "personal")
            assert call("GET", "/memory/choice")[1]["memory_area"] == "all"
            assert call("PUT", "/memory/choice", {"memory_area": "work"})[0] == 204
            chat("first question about kumquats")
            chat("second question about quinces")
            chat("REMEMBER the spare key is under the anvil")
            _, kept = call("POST", "/harness/sessions", {"title": "Plans", "memory_area": "personal"})
            chat("a word at home: marmalade", session_id=kept["id"])
            corrected = remember(LATER, "work")
        finally:
            stop(server)

        server = start(model.server_port, skills)
        try:
            state = call("GET", "/memory/choice")[1]
            assert state["memory_area"] == "work", "the choice survives a restart"

            _, given = chat("When is the renewal meeting?")
            assert LATER in given and HOME not in given, given
            assert WORK not in given, "the corrected memory stays replaced after a restart"
            _, given = chat("When is the renewal meeting?", memory_area="personal")
            assert HOME in given and LATER not in given and WORK not in given, given

            work = json.dumps(call("GET", "/memory/items")[1])
            for text in ("kumquats", "quinces", "under the anvil", corrected):
                assert text in work, f"lost after the restart: {text}"
            assert "marmalade" not in work
            home = json.dumps(call("GET", "/memory/items?memory_area=personal")[1])
            assert "marmalade" in home and "anvil" not in home

            fixed = {"session_id": kept["id"], "memory_area": "work", "message": "x"}
            assert call("POST", "/chat", fixed)[0] == 409, "a chat keeps its area after a restart"
            call("PUT", "/memory/choice", {"memory_area": "all"})
        finally:
            stop(server)
    print("Work and personal memory stay apart across restarts.")


if __name__ == "__main__":
    main()
