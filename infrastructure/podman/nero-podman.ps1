<#
.SYNOPSIS
    NERO AI v6.0 — Rootless Podman 7-Container Stack Orchestrator (Windows PowerShell 5.1)
.DESCRIPTION
    Builds the pure-Rust OCI image (`localhost/nero-os:0.6.0`) and manages the full
    7-container NERO stack on Podman 6+:
      1. nero-postgres      (pgvector/pgvector:pg19 — PostgreSQL 19.0 + auto migrations 000..006)
      2. nero-valkey        (valkey/valkey:9.1-alpine — zero Redis)
      3. nero-opa           (openpolicyagent/opa:1.23.3-static)
      4. nero-gpu-managerd  (:8091)
      5. nero-model-routerd (:8090 -> live RTX 5070 Ti Basalt Primary + Ollama Failover)
      6. nero-tool-gatewayd (:8092 -> live OPA + Valkey 9)
      7. nero-apid          (:8000 -> Mission Control v6.0 UI + Harness + Sentinel + Memory RAG Chat)
#>
param(
    [ValidateSet("up", "down", "status", "build", "verify")]
    [string]$Action = "up",
    [string]$BasaltBaseUrl = "http://host.containers.internal:8081/v1",
    [string]$LlmBaseUrl = "http://host.containers.internal:11435/v1",
    [string]$AdminToken = "nero-podman-admin-dev",
    [string]$PgPassword = "nero_local_dev_pg18",
    [string]$ImageTag = "localhost/nero-os:1.0.3"
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$NetName = "nero-net"
$Containers = @(
    "nero-apid",
    "nero-tool-gatewayd",
    "nero-model-routerd",
    "nero-gpu-managerd",
    "nero-opa",
    "nero-valkey",
    "nero-postgres"
)

function Build-Image {
    Write-Host "[NERO] Building pure-Rust OCI image $ImageTag from $RepoRoot..." -ForegroundColor Cyan
    podman build --network=host -t $ImageTag -f (Join-Path $RepoRoot "Containerfile") $RepoRoot
    if ($LASTEXITCODE -ne 0) { throw "podman build failed" }
}

function Stop-Stack {
    Write-Host "[NERO] Stopping & removing NERO Podman containers..." -ForegroundColor Yellow
    foreach ($c in $Containers) {
        podman rm -f $c 2>$null | Out-Null
    }
}

function Start-Stack {
    Stop-Stack

    $netExists = podman network ls --format "{{.Name}}" | Where-Object { $_ -eq $NetName }
    if (-not $netExists) {
        podman network create $NetName | Out-Null
    }
    podman volume create nero_pg19_data 2>$null | Out-Null
    podman volume create nero_valkey9_data 2>$null | Out-Null

    $migDir = (Join-Path $RepoRoot "database\migrations").Replace("\", "/")
    $polDir = (Join-Path $RepoRoot "policies").Replace("\", "/")

    Write-Host "[NERO] Starting PostgreSQL 19.0 + pgvector..." -ForegroundColor Cyan
    podman run -d --name nero-postgres --network $NetName `
        -e TZ=UTC -e POSTGRES_DB=nero -e POSTGRES_USER=postgres -e "POSTGRES_PASSWORD=$PgPassword" `
        -p 127.0.0.1:5432:5432 `
        -v "nero_pg19_data:/var/lib/postgresql" `
        -v "${migDir}:/docker-entrypoint-initdb.d:ro" `
        docker.io/pgvector/pgvector:pg19 | Out-Null

    Write-Host "[NERO] Starting Valkey 9 (Zero Redis)..." -ForegroundColor Cyan
    podman run -d --name nero-valkey --network $NetName `
        -p 127.0.0.1:6379:6379 `
        -v "nero_valkey9_data:/data" `
        docker.io/valkey/valkey:9.1-alpine valkey-server --appendonly yes | Out-Null

    Write-Host "[NERO] Starting OPA v1.23.3 Governance PDP..." -ForegroundColor Cyan
    podman run -d --name nero-opa --network $NetName `
        -p 127.0.0.1:8181:8181 `
        -v "${polDir}:/policies:ro" `
        docker.io/openpolicyagent/opa:1.23.3-static run --server --addr=0.0.0.0:8181 /policies | Out-Null

    Write-Host "[NERO] Waiting for PostgreSQL 18 & Valkey 9 readiness..." -ForegroundColor Cyan
    for ($i = 0; $i -lt 30; $i++) {
        $pgReady = podman exec nero-postgres pg_isready -U postgres -d nero 2>$null
        $vkReady = podman exec nero-valkey valkey-cli ping 2>$null
        if ($LASTEXITCODE -eq 0 -and $vkReady -eq "PONG") { break }
        Start-Sleep -Seconds 1
    }

    Write-Host "[NERO] Starting 4 Pure-Rust NERO Daemons..." -ForegroundColor Cyan
    podman run -d --name nero-gpu-managerd --network $NetName `
        --entrypoint /usr/local/bin/nero-gpu-managerd `
        -e NERO_GPU_MANAGER_BIND=0.0.0.0:8091 -e NERO_GPU_WOL_ENABLED=true `
        -p 127.0.0.1:8091:8091 $ImageTag | Out-Null

    podman run -d --name nero-model-routerd --network $NetName `
        --entrypoint /usr/local/bin/nero-model-routerd `
        -e NERO_MODEL_ROUTER_BIND=0.0.0.0:8090 `
        -e "NERO_BASALT_BASE_URL=$BasaltBaseUrl" `
        -e NERO_BASALT_CODER_MODEL=coder `
        -e NERO_BASALT_GENERAL_MODEL=general `
        -e "NERO_LLM_BASE_URL=$LlmBaseUrl" `
        -e NERO_LLM_GENERAL_MODEL=huihui_ai/qwen3-abliterated:14b `
        -e NERO_LLM_CODER_MODEL=qwen2.5-coder:14b `
        -e NERO_LLM_REFLEX_MODEL=qwen3:4b `
        -e NERO_LLM_EMBED_MODEL=bge-m3 `
        -e NERO_LLM_TIMEOUT_SECS=240 `
        -p 127.0.0.1:8090:8090 $ImageTag | Out-Null

    podman run -d --name nero-tool-gatewayd --network $NetName `
        --entrypoint /usr/local/bin/nero-tool-gatewayd `
        -e NERO_TOOL_GATEWAY_BIND=0.0.0.0:8092 `
        -e NERO_ALLOW_NON_LOOPBACK=1 `
        -e NERO_TRUSTED_LOOPBACK_PROXY=1 `
        -e "NERO_ADMIN_TOKEN=$AdminToken" `
        -e NERO_VALKEY_ADDR=valkey://nero-valkey:6379/0 `
        -e NERO_OPA_URL=http://nero-opa:8181/v1/data/nero/tools `
        -p 127.0.0.1:8092:8092 $ImageTag | Out-Null

    podman run -d --name nero-apid --network $NetName `
        --entrypoint /usr/local/bin/nero-apid `
        -e NERO_API_BIND=0.0.0.0:8000 `
        -e NERO_ALLOW_NON_LOOPBACK=1 `
        -e NERO_TRUSTED_LOOPBACK_PROXY=1 `
        -e "NERO_ADMIN_TOKEN=$AdminToken" `
        -e "NERO_DATABASE_URL=postgres://nero_runtime:nero_runtime_dev_only@nero-postgres:5432/nero" `
        -e NERO_VALKEY_ADDR=valkey://nero-valkey:6379/0 `
        -e NERO_OPA_URL=http://nero-opa:8181/v1/data/nero/tools `
        -e "NERO_BASALT_BASE_URL=$BasaltBaseUrl" `
        -e NERO_BASALT_CODER_MODEL=coder `
        -e NERO_BASALT_GENERAL_MODEL=general `
        -e "NERO_LLM_BASE_URL=$LlmBaseUrl" `
        -e NERO_LLM_GENERAL_MODEL=huihui_ai/qwen3-abliterated:14b `
        -e NERO_LLM_CODER_MODEL=qwen2.5-coder:14b `
        -e NERO_LLM_REFLEX_MODEL=qwen3:4b `
        -e NERO_LLM_EMBED_MODEL=bge-m3 `
        -e NERO_LLM_TIMEOUT_SECS=240 `
        -p 127.0.0.1:8000:8000 $ImageTag | Out-Null

    Write-Host "[NERO] Stack started! Mission Control UI: http://127.0.0.1:8000" -ForegroundColor Green
}

function Verify-Stack {
    Start-Sleep -Seconds 2
    foreach ($ep in @(
        "http://127.0.0.1:8181/health",
        "http://127.0.0.1:8091/health",
        "http://127.0.0.1:8090/health",
        "http://127.0.0.1:8092/health",
        "http://127.0.0.1:8000/api/v1/health"
    )) {
        $resp = Invoke-WebRequest -UseBasicParsing -Uri $ep -TimeoutSec 5
        Write-Host ("  OK [{0}] {1}" -f $resp.StatusCode, $ep) -ForegroundColor Green
    }
    podman ps --filter "name=nero-" --format "table {{.Names}}`t{{.Status}}`t{{.Ports}}"
}

switch ($Action) {
    "build"  { Build-Image }
    "down"   { Stop-Stack }
    "status" { podman ps -a --filter "name=nero-" --format "table {{.Names}}`t{{.Status}}`t{{.Ports}}" }
    "verify" { Verify-Stack }
    "up"     {
        $hasImg = podman images -q $ImageTag
        if (-not $hasImg) { Build-Image }
        Start-Stack
        Verify-Stack
    }
}
