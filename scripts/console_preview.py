"""Start or stop a standalone local console preview. Requires Podman and cached images."""

import argparse
import json
import os
import subprocess
import time
from pathlib import Path
from urllib.request import ProxyHandler, build_opener

ROOT = Path(__file__).resolve().parents[1]
POD = "nero-console-preview"
OWNER = "io.nero.console.preview"
LABEL = OWNER + "=v1"
URL = "http://127.0.0.1:8792"
IMAGES = {
    "pg": "docker.io/pgvector/pgvector:pg19",
    "cache": "docker.io/valkey/valkey:9.1-alpine",
    "policy": "docker.io/openpolicyagent/opa:1.23.3-static",
    "api": os.environ.get("NERO_PREVIEW_IMAGE", "localhost/nero-os:1.0.0"),
    "web": "docker.io/library/caddy:2-alpine",
}
http = build_opener(ProxyHandler({}))


def pod(*args):
    return subprocess.check_output(["podman", *args], timeout=90, text=True).strip()


def exists(kind, name):
    rc = subprocess.run(["podman", kind, "exists", name], timeout=15).returncode
    if rc not in (0, 1):
        raise RuntimeError(f"Cannot check {kind} {name}")
    return rc == 0


def owned():
    if not exists("pod", POD):
        return False
    info = json.loads(pod("pod", "inspect", POD))
    if isinstance(info, list):
        (info,) = info
    if info.get("Labels", {}).get(OWNER) != "v1":
        raise RuntimeError("Pod name already in use by another application")
    ports = info["InfraConfig"]["PortBindings"]
    if ports != {"8080/tcp": [{"HostIp": "127.0.0.1", "HostPort": "8792"}]}:
        raise RuntimeError("Unexpected port mapping on preview pod")
    members = {c["Name"] for c in info["Containers"] if c["Id"] != info["InfraContainerID"]}
    if members != {POD + "-" + key for key in IMAGES}:
        raise RuntimeError("Unexpected pod membership. Inspect the preview before continuing.")
    return True


def create():
    for image in IMAGES.values():
        if not exists("image", image):
            raise RuntimeError(f"Missing local image {image}")
    for key in IMAGES:
        if exists("container", POD + "-" + key):
            raise RuntimeError(f"Name conflict for preview {key}")
    preview_id = pod(
        "pod", "create", "--name", POD, "--label", LABEL, "--share", "net", "-p", "127.0.0.1:8792:8080"
    )

    def add(key, *opts, command=()):
        pod(
            "create",
            "--pull=never",
            "--pod",
            preview_id,
            "--label",
            LABEL,
            "--name",
            POD + "-" + key,
            *opts,
            IMAGES[key],
            *command,
        )

    try:
        # Pod-private loopback. Keep the image's anonymous PG volume across stop/start.
        add(
            "pg",
            "-e",
            "POSTGRES_DB=nero",
            "-e",
            "POSTGRES_HOST_AUTH_METHOD=trust",
            "-v",
            f"{ROOT / 'database/migrations'}:/docker-entrypoint-initdb.d:ro",
            command=("postgres", "-c", "listen_addresses=127.0.0.1"),
        )
        add("cache", command=("valkey-server", "--bind", "127.0.0.1", "--appendonly", "yes"))
        add(
            "policy",
            "-v",
            f"{ROOT / 'policies/tools.rego'}:/policies/tools.rego:ro",
            command=("run", "--server", "--addr=127.0.0.1:8181", "/policies"),
        )
        # No production token enters this pod. Protect admin-only routes even in local previews.
        add(
            "api",
            "--entrypoint",
            "/bin/sh",
            "-e",
            "NERO_ENV=production",
            "-e",
            "NERO_API_BIND=127.0.0.1:8000",
            "-e",
            "NERO_DATABASE_URL=postgres://nero_runtime@127.0.0.1:5432/nero",
            "-e",
            "NERO_VALKEY_ADDR=valkey://127.0.0.1:6379/0",
            "-e",
            "NERO_OPA_URL=http://127.0.0.1:8181/v1/data/nero/tools",
            "-e",
            "NERO_BASALT_BASE_URL=http://host.containers.internal:8081/v1",
            "-e",
            "NERO_LLM_BASE_URL=http://host.containers.internal:11435/v1",
            command=(
                "-ec",
                "read -r NERO_ADMIN_TOKEN < /proc/sys/kernel/random/uuid && export NERO_ADMIN_TOKEN; exec nero-apid",
            ),
        )
        add("web", "-v", f"{ROOT / 'infrastructure/podman/preview.Caddyfile'}:/etc/caddy/Caddyfile:ro")
    except Exception:
        # No member has been started or accepted data at this stage.
        pod("pod", "rm", "--force", preview_id)
        raise


def ready():
    with http.open(URL + "/api/v1/persistence/status", timeout=4) as response:
        status = json.load(response)
    if not status.get("connected") or status.get("write_errors_total") != 0:
        raise RuntimeError("Preview storage unhealthy")
    with http.open(URL + "/api/v1/overview", timeout=5) as response:
        overview = json.load(response)
    if not all(
        overview["governance"].get(k)
        for k in ("postgres_connected", "valkey_connected", "opa_connected", "admin_auth_enabled")
    ):
        raise RuntimeError("Check preview dependencies")
    with http.open(URL + "/", timeout=4) as response:
        source = (ROOT / "crates/nero-control-plane/src/static/index.html").read_bytes()
        if response.read().replace(b"\r\n", b"\n") != source.replace(b"\r\n", b"\n"):
            raise RuntimeError("Preview HTML differs from this checkout")
    print("Preview ready", URL)


def start():
    if not owned():
        create()
    for key in IMAGES:
        name = POD + "-" + key
        if pod("inspect", "--format", "{{.State.Running}}", name) != "true":
            pod("start", name)
        if key == "pg":
            pod(
                "exec",
                name,
                "sh",
                "-ec",
                "until pg_isready -h 127.0.0.1 -U postgres -d nero; do sleep 1; done",
            )
            tables = pod(
                "exec",
                name,
                "psql",
                "-XqAt",
                "-U",
                "postgres",
                "-d",
                "nero",
                "-c",
                "SELECT count(*) FROM tasks.harness_sessions",
            )
            if not tables.isdigit():
                raise RuntimeError("Missing session table")
    for attempt in range(12):
        try:
            ready()
            return
        except OSError:
            if attempt == 11:
                raise
            time.sleep(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["start", "stop", "status"])
    action = parser.parse_args().action
    if action == "start":
        start()
    elif not owned():
        raise SystemExit("Preview pod not created")
    elif action == "stop":
        pod("pod", "stop", "--time", "10", POD)
        print("Preview stopped. Containers and data retained.")
    else:
        ready()
