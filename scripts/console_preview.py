"""Start or stop an authenticated, network-sandboxed local console preview.

Defaults to a Podman `--internal` network (zero Internet/LAN egress), dropped Linux
capabilities (`--cap-drop=ALL`, `no-new-privileges`), and an ephemeral per-pod access
token enforced by Caddy (1-click tokenized URL -> HttpOnly SameSite=Strict cookie).
Pass `--allow-models` to `start` only when you explicitly want the preview pod to reach
host Basalt/Ollama model bridges instead of running air-gapped.
"""

import argparse
import json
import os
import secrets
import subprocess
import time
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener

ROOT = Path(__file__).resolve().parents[1]
POD = "nero-console-preview"
NET_INTERNAL = "nero-console-preview-internal"
OWNER = "io.nero.console.preview"
LABEL = OWNER + "=v2"
URL = "http://127.0.0.1:8792"
IMAGES = {
    "pg": "docker.io/pgvector/pgvector:pg19",
    "cache": "docker.io/valkey/valkey:9.1-alpine",
    "policy": "docker.io/openpolicyagent/opa:1.23.3-static",
    "api": os.environ.get("NERO_PREVIEW_IMAGE", "localhost/nero-os:1.1.0"),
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


def _pod_info():
    info = json.loads(pod("pod", "inspect", POD))
    if isinstance(info, list):
        (info,) = info
    return info


def _container_info(name):
    info = json.loads(pod("inspect", name))
    if isinstance(info, list):
        (info,) = info
    return info


def owned(require_v2=True):
    if not exists("pod", POD):
        return False
    info = _pod_info()
    version = info.get("Labels", {}).get(OWNER)
    if version not in ("v1", "v2"):
        raise RuntimeError("Pod name already in use by another application")
    if require_v2 and version != "v2":
        raise RuntimeError(
            "Existing preview pod uses legacy unhardened v1 layout. "
            "Run 'python scripts/console_preview.py destroy' then 'start'."
        )
    ports = info["InfraConfig"]["PortBindings"]
    if ports != {"8080/tcp": [{"HostIp": "127.0.0.1", "HostPort": "8792"}]}:
        raise RuntimeError("Unexpected port mapping on preview pod")
    members = {c["Name"] for c in info["Containers"] if c["Id"] != info["InfraContainerID"]}
    if members != {POD + "-" + key for key in IMAGES}:
        raise RuntimeError("Unexpected pod membership. Inspect the preview before continuing.")
    if require_v2:
        for key in ("policy", "api", "web"):
            hc = _container_info(POD + "-" + key).get("HostConfig", {})
            sec = hc.get("SecurityOpt") or []
            caps = hc.get("CapDrop") or []
            if "no-new-privileges:true" not in sec and "no-new-privileges" not in sec:
                raise RuntimeError(f"Preview container {key} missing no-new-privileges hardening")
            if not caps:
                raise RuntimeError(f"Preview container {key} missing dropped Linux capabilities")
    return True


def inspect_network_sandbox():
    """Returns (is_sandboxed_internal, network_names) by inspecting live Podman network config."""
    info = _pod_info()
    infra_id = info.get("InfraContainerID")
    if not infra_id:
        return False, []
    infra = _container_info(infra_id)
    nets = list((infra.get("NetworkSettings", {}).get("Networks") or {}).keys())
    if not nets:
        return False, []
    all_internal = True
    for net_name in nets:
        net_data = json.loads(pod("network", "inspect", net_name))
        if isinstance(net_data, list):
            (net_data,) = net_data
        if net_data.get("internal") is not True and net_data.get("Internal") is not True:
            all_internal = False
    return all_internal and nets == [NET_INTERNAL], nets


def has_host_model_env():
    env = _container_info(POD + "-api").get("Config", {}).get("Env") or []
    return any(
        e.startswith("NERO_BASALT_BASE_URL=") or e.startswith("NERO_LLM_BASE_URL=") for e in env
    )


def preview_token():
    env = _container_info(POD + "-web").get("Config", {}).get("Env") or []
    for entry in env:
        if entry.startswith("NERO_PREVIEW_TOKEN="):
            return entry.split("=", 1)[1]
    return ""


def create(allow_models=False):
    for image in IMAGES.values():
        if not exists("image", image):
            raise RuntimeError(f"Missing local image {image}")
    for key in IMAGES:
        if exists("container", POD + "-" + key):
            raise RuntimeError(f"Name conflict for preview {key}")

    pod_net_args = []
    if not allow_models:
        if not exists("network", NET_INTERNAL):
            pod("network", "create", "--internal", "--label", LABEL, NET_INTERNAL)
        pod_net_args = ["--network", NET_INTERNAL]

    preview_id = pod(
        "pod",
        "create",
        "--name",
        POD,
        "--label",
        LABEL,
        "--share",
        "net",
        *pod_net_args,
        "-p",
        "127.0.0.1:8792:8080",
    )
    token = secrets.token_hex(24)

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
        add(
            "cache",
            "--security-opt=no-new-privileges:true",
            command=("valkey-server", "--bind", "127.0.0.1", "--appendonly", "yes"),
        )
        add(
            "policy",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges:true",
            "--read-only",
            "-v",
            f"{ROOT / 'policies/tools.rego'}:/policies/tools.rego:ro",
            command=("run", "--server", "--addr=127.0.0.1:8181", "/policies"),
        )
        api_env = [
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges:true",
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
        ]
        if allow_models:
            api_env.extend(
                [
                    "-e",
                    "NERO_BASALT_BASE_URL=http://host.containers.internal:8081/v1",
                    "-e",
                    "NERO_LLM_BASE_URL=http://host.containers.internal:11435/v1",
                ]
            )
        add(
            "api",
            *api_env,
            command=(
                "-ec",
                "read -r NERO_ADMIN_TOKEN < /proc/sys/kernel/random/uuid && export NERO_ADMIN_TOKEN; exec nero-apid",
            ),
        )
        add(
            "web",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges:true",
            "-e",
            f"NERO_PREVIEW_TOKEN={token}",
            "-v",
            f"{ROOT / 'infrastructure/podman/preview.Caddyfile'}:/etc/caddy/Caddyfile:ro",
        )
    except Exception:
        pod("pod", "rm", "--force", preview_id)
        raise


def ready():
    token = preview_token()
    if not token:
        raise RuntimeError("Preview pod is missing NERO_PREVIEW_TOKEN (recreate with destroy + start)")

    # Verify fail-closed 401 when unauthenticated
    try:
        with http.open(URL + "/", timeout=4):
            raise RuntimeError("Preview allowed unauthenticated GET / (expected 401)")
    except HTTPError as exc:
        if exc.code != 401:
            raise RuntimeError(f"Expected 401 unauthenticated, got HTTP {exc.code}") from exc

    auth_headers = {"Authorization": f"Bearer {token}"}
    with http.open(Request(URL + "/api/v1/persistence/status", headers=auth_headers), timeout=4) as response:
        status = json.load(response)
    if not status.get("connected") or status.get("write_errors_total") != 0:
        raise RuntimeError("Preview storage unhealthy")
    with http.open(Request(URL + "/api/v1/overview", headers=auth_headers), timeout=5) as response:
        overview = json.load(response)
    if not all(
        overview["governance"].get(k)
        for k in ("postgres_connected", "valkey_connected", "opa_connected", "admin_auth_enabled")
    ):
        raise RuntimeError("Check preview dependencies")
    with http.open(Request(URL + "/", headers=auth_headers), timeout=4) as response:
        source = (ROOT / "crates/nero-control-plane/src/static/index.html").read_bytes()
        if response.read().replace(b"\r\n", b"\n") != source.replace(b"\r\n", b"\n"):
            raise RuntimeError("Preview HTML differs from this checkout")

    sandboxed, nets = inspect_network_sandbox()
    if sandboxed:
        mode_desc = f"authenticated + network-sandboxed --internal ({','.join(nets)})"
    else:
        mode_desc = f"authenticated + host-egress enabled, NOT network-sandboxed ({','.join(nets) or 'default'})"
    print(f"Preview ready ({mode_desc}): {URL}/?preview_token={token}")


def start(allow_models=False):
    if owned():
        sandboxed, nets = inspect_network_sandbox()
        models_env = has_host_model_env()
        if not allow_models and (not sandboxed or models_env):
            raise RuntimeError(
                f"Existing preview pod has outbound/host-model egress enabled (networks={nets}, "
                "allow_models=True), conflicting with default sandboxed start. "
                "Run 'python scripts/console_preview.py destroy' first, or pass '--allow-models'."
            )
        if allow_models and (sandboxed or not models_env):
            raise RuntimeError(
                f"Existing preview pod is air-gapped on --internal network (networks={nets}), "
                "conflicting with '--allow-models'. "
                "Run 'python scripts/console_preview.py destroy' then 'start --allow-models'."
            )
    else:
        create(allow_models=allow_models)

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
    parser.add_argument("action", choices=["start", "stop", "status", "destroy"])
    parser.add_argument(
        "--allow-models",
        action="store_true",
        help="Connect preview pod to host model bridges instead of air-gapped --internal network.",
    )
    args = parser.parse_args()
    if args.action == "start":
        start(allow_models=args.allow_models)
    elif args.action == "destroy":
        if owned(require_v2=False):
            pod("pod", "rm", "--force", POD)
        if exists("network", NET_INTERNAL):
            pod("network", "rm", "--force", NET_INTERNAL)
        print("Preview pod and internal network removed.")
    elif not owned():
        raise SystemExit("Preview pod not created")
    elif args.action == "stop":
        pod("pod", "stop", "--time", "10", POD)
        print("Preview stopped. Containers and data retained.")
    else:
        ready()
