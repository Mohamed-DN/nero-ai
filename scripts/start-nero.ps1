<#
.SYNOPSIS
  One-click Windows workstation launcher for NERO AI v0.10.0.
.DESCRIPTION
  Checks free system RAM (warns before Basalt OOM/RAM-floor risk), verifies Podman machine,
  brings up core + observability containers (PG 19.0, Valkey 9, OPA v1, SearXNG, Caddy *.darknero.com,
  VictoriaMetrics, Grafana 13, Phoenix, Qdrant, 4 Pure-Rust daemons), starts SSH loopback tunnels
  for Windows Basalt (:8088) & Ollama (:11434), and optionally starts Basalt and NERO Voice.
.EXAMPLE
  .\scripts\start-nero.ps1
  .\scripts\start-nero.ps1 -WithBasalt -WithVoice
#>
[CmdletBinding()]
param(
    [switch]$WithBasalt,
    [switch]$WithVoice,
    [string]$BasaltExe = "$env:USERPROFILE\.local\bin\basalt\basalt-v0.12.0-windows-x64\bin\basalt.exe",
    [string]$BasaltConfig = "$env:USERPROFILE\.nero\models\basalt.nero.json",
    [string]$ImageTag = "localhost/nero-os:0.10.0"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$PidFile = Join-Path $env:TEMP "nero-ai-launcher-pids.json"

Write-Host "`n=== NERO AI v0.10.0 — Workstation Launcher ===" -ForegroundColor Cyan

# 1. Host RAM health check (prevents Basalt 1024 MiB RAM-critical aborts)
$os = Get-CimInstance Win32_OperatingSystem
$freeRamGb = [math]::Round($os.FreePhysicalMemory / 1MB, 2)
$totalRamGb = [math]::Round($os.TotalVisibleMemorySize / 1MB, 2)
Write-Host ("Host RAM: {0} GiB free / {1} GiB total" -f $freeRamGb, $totalRamGb)
if ($freeRamGb -lt 4.0) {
    Write-Warning "Low free host RAM ($freeRamGb GiB < 4.0 GiB). Basalt enforces a 1024 MiB hard floor; consider running without -WithVoice or freeing RAM."
}

# 2. Ensure Podman machine is running
$pm = podman machine list --format json | ConvertFrom-Json
if (-not ($pm | Where-Object { $_.Running })) {
    Write-Host "Starting Podman machine..."
    podman machine start
}

# 3. Start core + observability containers
Push-Location $RepoRoot
try {
    $hasImg = podman image exists $ImageTag
    if ($LASTEXITCODE -ne 0) {
        Write-Host "Building $ImageTag from Containerfile..."
        podman build --network=host -t $ImageTag -f Containerfile .
    }
    Write-Host "Starting core + observability Podman stack..."
    podman compose `
        -f infrastructure/podman/podman-compose.yml `
        -f infrastructure/podman/podman-compose.observability.yml `
        up -d
} finally {
    Pop-Location
}

# 4. Ensure SSH reverse tunnels from Windows host into Podman WSL2 VM
$pids = @()
$cfg = (podman machine inspect | ConvertFrom-Json)[0].SSHConfig
$gitSsh = "C:\Program Files\Git\usr\bin\ssh.exe"
if ((Test-Path $gitSsh) -and $cfg) {
    $idPath = $cfg.IdentityPath.Replace("\", "/")
    foreach ($t in @(
        @{ Name = "basalt-tunnel"; Spec = "127.0.0.1:8088:127.0.0.1:8088" },
        @{ Name = "ollama-tunnel"; Spec = "127.0.0.1:11434:[::1]:11434" }
    )) {
        $p = Start-Process -FilePath $gitSsh -WindowStyle Hidden -PassThru -ArgumentList @(
            "-N", "-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=30",
            "-o", "StrictHostKeyChecking=no", "-i", $idPath, "-p", "$($cfg.Port)",
            "-R", $t.Spec, "$($cfg.RemoteUsername)@127.0.0.1"
        )
        $pids += @{ name = $t.Name; pid = $p.Id }
    }
}

# 5. Optional native Windows Basalt v0.12.0 (RTX 5070 Ti 16 GB Blackwell)
if ($WithBasalt) {
    if ((Test-Path $BasaltExe) -and (Test-Path $BasaltConfig)) {
        Write-Host "Starting Basalt v0.12.0 on 127.0.0.1:8088..."
        $bp = Start-Process -FilePath $BasaltExe -WindowStyle Minimized -PassThru -ArgumentList @(
            "serve", "--config", $BasaltConfig, "--port", "8088",
            "--allowed-host", "host.containers.internal",
            "--reasoning-budget-tokens", "2048", "--thinking-loop-tokens", "48",
            "--thinking-max-codeblocks", "6", "--answer-room", "auto", "--force-call-on-reopen"
        )
        $pids += @{ name = "basalt"; pid = $bp.Id }
    } else {
        Write-Warning "Basalt binary or config not found ($BasaltExe / $BasaltConfig). Skipping."
    }
}

# 6. Optional local CPU Voice sidecar (Qwen3-TTS + Faster Whisper)
if ($WithVoice) {
    $voicePy = Join-Path $RepoRoot "services\nero-voice\.venv\Scripts\python.exe"
    if (Test-Path $voicePy) {
        Write-Host "Starting NERO Voice on 127.0.0.1:8093 (CPU, 0 MiB VRAM)..."
        $vp = Start-Process -FilePath $voicePy -WorkingDirectory (Join-Path $RepoRoot "services\nero-voice") `
            -WindowStyle Minimized -PassThru -ArgumentList @("-m", "uvicorn", "server:app", "--host", "127.0.0.1", "--port", "8093")
        $pids += @{ name = "nero-voice"; pid = $vp.Id }
    } else {
        Write-Warning "NERO Voice venv not found at $voicePy. Run: cd services/nero-voice; uv sync --extra qwen-tts"
    }
}

$pids | ConvertTo-Json | Set-Content -Path $PidFile -Encoding UTF8

# 7. Probe live health & print portal map
Start-Sleep -Seconds 2
try {
    $h = Invoke-RestMethod http://127.0.0.1:8000/api/v1/health -TimeoutSec 5
    $pg = Invoke-RestMethod http://127.0.0.1:8000/api/v1/persistence/status -TimeoutSec 5
    Write-Host "`nNERO AI v$($h.version) LIVE | PG19=$($pg.connected) (mem=$($pg.memory_items_pg) mis=$($pg.missions_pg) sess=$($pg.sessions_pg) goals=$($pg.goal_runs_pg) sched=$($pg.schedules_pg)) | Valkey9=$($h.valkey_connected) | OPA=$($h.opa_connected)" -ForegroundColor Green
} catch {
    Write-Warning "Control plane still booting; check http://127.0.0.1:8000/api/v1/health in a few seconds."
}

Write-Host @"

Local Portals (127.0.0.1 loopback only):
  Mission Control : http://app.darknero.com:8080/       (or http://127.0.0.1:8000/)
  Public Site     : http://darknero.com:8080/           (or http://127.0.0.1:8000/site)
  Agent Index     : http://api.darknero.com:8080/llms.txt
  Grafana 13 OSS  : http://grafana.darknero.com:8080/   (or http://127.0.0.1:3000/)
  VictoriaMetrics : http://metrics.darknero.com:8080/vmui
  Arize Phoenix   : http://traces.darknero.com:8080/    (or http://127.0.0.1:6006/)
  Qdrant Rust     : http://vector.darknero.com:8080/dashboard
  SearXNG Search  : http://search.darknero.com:8080/    (or http://127.0.0.1:8888/)
"@
