<#
.SYNOPSIS
  Idempotent, standalone Windows workstation launcher for NERO AI v1.0.0.
.DESCRIPTION
  Runs Basalt v0.12.0 (RTX 5070 Ti), SSH Podman loopback bridges, and optional NERO Voice
  as independent detached Windows OS background processes (survives closing any IDE/chat!),
  writes logs to `%USERPROFILE%\.nero\logs\`, and mounts WSL2 `/dev/dxg` + `/usr/lib/wsl`
  so `nero-apid` & Grafana display real physical RTX 5070 Ti hardware telemetry.
.EXAMPLE
  .\scripts\start-nero.ps1 -WithBasalt -WithVoice
  .\scripts\start-nero.ps1 -WithBasalt
#>
[CmdletBinding()]
param(
    [switch]$WithBasalt,
    [switch]$WithVoice,
    [switch]$SkipCompose,
    [string]$BasaltExe = "$env:USERPROFILE\.local\bin\basalt\basalt-v0.12.0-windows-x64\bin\basalt.exe",
    [string]$BasaltConfig = "$env:USERPROFILE\.nero\models\basalt.nero.json",
    [string]$ImageTag = "localhost/nero-os:1.0.0"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$LogDir = Join-Path $env:USERPROFILE ".nero\logs"
$PidFile = Join-Path $env:TEMP "nero-ai-launcher-pids.json"
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

function Test-LocalPort([int]$Port) {
    $c = New-Object System.Net.Sockets.TcpClient
    try {
        $ar = $c.BeginConnect("127.0.0.1", $Port, $null, $null)
        if ($ar.AsyncWaitHandle.WaitOne(250, $false)) { $c.EndConnect($ar); return $true }
        return $false
    } catch { return $false } finally { $c.Close() }
}

Write-Host "`n=== NERO AI v1.0.0 — Standalone Windows Workstation Launcher ===" -ForegroundColor Cyan

# 1. Host RAM check (Basalt enforces 1024 MiB hard floor)
$os = Get-CimInstance Win32_OperatingSystem
$freeRamGb = [math]::Round($os.FreePhysicalMemory / 1MB, 2)
$totalRamGb = [math]::Round($os.TotalVisibleMemorySize / 1MB, 2)
Write-Host ("Host RAM: {0} GiB free / {1} GiB total" -f $freeRamGb, $totalRamGb)
if ($freeRamGb -lt 4.0) {
    Write-Warning "Low free host RAM ($freeRamGb GiB < 4.0 GiB). Consider omitting -WithVoice to leave extra RAM for Basalt."
}

# 2. Ensure Podman machine is up
$pm = podman machine list --format json | ConvertFrom-Json
if (-not ($pm | Where-Object { $_.Running })) {
    Write-Host "Starting Podman machine..."
    podman machine start
}

# 3. Start Podman stack (with automatic WSL2 physical GPU telemetry overlay when /dev/dxg exists)
if (-not $SkipCompose) {
    Push-Location $RepoRoot
    try {
        podman image exists $ImageTag
        if ($LASTEXITCODE -ne 0) {
            Write-Host "Building $ImageTag from Containerfile..."
            podman build --network=host -t $ImageTag -f Containerfile .
        }
        $composeArgs = @(
            "compose",
            "-f", "infrastructure/podman/podman-compose.yml",
            "-f", "infrastructure/podman/podman-compose.observability.yml"
        )
        $hasWslGpu = podman machine ssh "test -e /dev/dxg -a -x /usr/lib/wsl/lib/nvidia-smi && echo yes || echo no" 2>$null
        if ($hasWslGpu -match "yes") {
            Write-Host "Detected WSL2 /dev/dxg + nvidia-smi: enabling live RTX 5070 Ti container telemetry." -ForegroundColor Green
            $composeArgs += @("-f", "infrastructure/podman/podman-compose.windows-gpu.yml")
        }
        $composeArgs += @("up", "-d")
        & podman @composeArgs
    } finally {
        Pop-Location
    }
}

function Start-DetachedCommand([string]$CommandLine, [string]$WorkingDirectory) {
    $startup = New-CimInstance -ClassName Win32_ProcessStartup -Property @{ ShowWindow = [uint16]0 } -ClientOnly
    $argsMap = @{
        CommandLine = "cmd.exe /d /s /c `"$CommandLine`""
        ProcessStartupInformation = $startup
    }
    if ($WorkingDirectory) { $argsMap["CurrentDirectory"] = $WorkingDirectory }
    $res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments $argsMap
    if ($res.ReturnValue -ne 0) {
        throw "Failed to spawn detached Windows process (Win32_Process code=$($res.ReturnValue))"
    }
    return [int]$res.ProcessId
}

# 4. Ensure detached Windows host processes via WMI Win32_Process (survives IDE/shell Job Objects!)
$pids = @()
if (Test-Path $PidFile) {
    try {
        $raw = Get-Content $PidFile -Raw | ConvertFrom-Json
        if ($raw -and $raw.PSObject.Properties.Name -contains "value") { $raw = $raw.value }
        $pids = @($raw | Where-Object { $_ -and $_.name -and $_.pid })
    } catch { $pids = @() }
}

# 4a. Basalt v0.12.0 (RTX 5070 Ti 16 GB Blackwell)
if ($WithBasalt) {
    if (Test-LocalPort 8088) {
        Write-Host "Basalt v0.12.0 already listening on 127.0.0.1:8088 (reusing)."
    } elseif ((Test-Path $BasaltExe) -and (Test-Path $BasaltConfig)) {
        Write-Host "Starting detached Basalt v0.12.0 on 127.0.0.1:8088..."
        $bOut = Join-Path $LogDir "basalt.out.log"
        $bErr = Join-Path $LogDir "basalt.err.log"
        $bCmd = "`"$BasaltExe`" serve --config `"$BasaltConfig`" --port 8088 --allowed-host host.containers.internal --reasoning-budget-tokens 2048 --thinking-loop-tokens 48 --thinking-max-codeblocks 6 --answer-room auto --force-call-on-reopen > `"$bOut`" 2> `"$bErr`""
        $bPid = Start-DetachedCommand -CommandLine $bCmd -WorkingDirectory (Split-Path $BasaltConfig -Parent)
        $pids = @($pids | Where-Object { $_.name -ne "basalt" }) + @{ name = "basalt"; pid = $bPid }
    } else {
        Write-Warning "Basalt binary or config not found ($BasaltExe / $BasaltConfig)."
    }
}

# 4b. NERO Voice (CPU Qwen3-TTS + Faster Whisper, 0 MiB VRAM)
if ($WithVoice) {
    if (Test-LocalPort 8093) {
        Write-Host "NERO Voice already listening on 127.0.0.1:8093 (reusing)."
    } else {
        $voiceDir = Join-Path $RepoRoot "services\nero-voice"
        $voicePy = Join-Path $voiceDir ".venv\Scripts\python.exe"
        if (Test-Path $voicePy) {
            Write-Host "Starting detached NERO Voice on 127.0.0.1:8093 (CPU, 0 MiB VRAM)..."
            $vOut = Join-Path $LogDir "voice.out.log"
            $vErr = Join-Path $LogDir "voice.err.log"
            $vCmd = "set NERO_WHISPER_MODEL=small&& set NERO_WHISPER_DEVICE=cpu&& set NERO_WHISPER_COMPUTE=int8&& set NERO_QWEN_TTS_MODEL=Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice&& set NERO_QWEN_TTS_DEVICE=cpu&& set NERO_API_URL=http://127.0.0.1:8000&& set NERO_BASALT_URL=http://127.0.0.1:8088&& `"$voicePy`" -m uvicorn server:app --host 127.0.0.1 --port 8093 > `"$vOut`" 2> `"$vErr`""
            $vPid = Start-DetachedCommand -CommandLine $vCmd -WorkingDirectory $voiceDir
            $pids = @($pids | Where-Object { $_.name -ne "nero-voice" }) + @{ name = "nero-voice"; pid = $vPid }
        } else {
            Write-Warning "NERO Voice venv not found at $voicePy."
        }
    }
}

# 4c. Detached SSH loopback bridges into Podman WSL2 VM (idempotent: checks VM port first)
$cfg = (podman machine inspect | ConvertFrom-Json)[0].SSHConfig
$gitSsh = "C:\Program Files\Git\usr\bin\ssh.exe"
if ((Test-Path $gitSsh) -and $cfg) {
    $idPath = $cfg.IdentityPath.Replace("\", "/")
    foreach ($t in @(
        @{ Name = "basalt-tunnel"; VmPort = 8088; Spec = "127.0.0.1:8088:127.0.0.1:8088" },
        @{ Name = "ollama-tunnel"; VmPort = 11434; Spec = "127.0.0.1:11434:[::1]:11434" }
    )) {
        $vmListening = podman machine ssh "ss -tln 2>/dev/null | grep -q ':$($t.VmPort) ' && echo up || echo down" 2>$null
        if ($vmListening -match "up") {
            Write-Host "VM tunnel $($t.Name) (:$($t.VmPort)) already active."
            continue
        }
        Write-Host "Starting detached $($t.Name) (:$($t.VmPort))..."
        $tErr = Join-Path $LogDir "$($t.Name).err.log"
        $tCmd = "`"$gitSsh`" -n -N -o BatchMode=yes -o ExitOnForwardFailure=yes -o ServerAliveInterval=30 -o StrictHostKeyChecking=no -i `"$idPath`" -p $($cfg.Port) -R $($t.Spec) $($cfg.RemoteUsername)@127.0.0.1 2> `"$tErr`""
        $tPid = Start-DetachedCommand -CommandLine $tCmd -WorkingDirectory $LogDir
        $pids = @($pids | Where-Object { $_.name -ne $t.Name }) + @{ name = $t.Name; pid = $tPid }
    }
}

# 4d. Ensure host-network socat bridges exist for nero-net containers
foreach ($b in @(
    @{ Name = "nero-basalt-bridge"; Listen = 8081; Target = "127.0.0.1:8088" },
    @{ Name = "nero-ollama-bridge"; Listen = 11435; Target = "127.0.0.1:11434" }
)) {
    $running = podman ps --filter "name=^$($b.Name)$" --format "{{.Names}}"
    if (-not $running) {
        podman rm -f $b.Name 2>$null | Out-Null
        podman run -d --name $b.Name --network host --restart unless-stopped `
            docker.io/alpine/socat:1.8.0.1 "TCP-LISTEN:$($b.Listen),fork,reuseaddr" "TCP:$($b.Target)" | Out-Null
    }
}

$pids = @($pids | Where-Object { $_ -and $_.name -and $_.pid })
if ($pids.Count -eq 1) {
    "[$($pids[0] | ConvertTo-Json -Depth 4)]" | Set-Content -Path $PidFile -Encoding UTF8
} elseif ($pids.Count -gt 1) {
    $pids | ConvertTo-Json -Depth 4 | Set-Content -Path $PidFile -Encoding UTF8
} else {
    "[]" | Set-Content -Path $PidFile -Encoding UTF8
}

# 5. Live health & physical GPU probe
Start-Sleep -Seconds 2
try {
    $h = Invoke-RestMethod http://127.0.0.1:8000/api/v1/health -TimeoutSec 5
    $pg = Invoke-RestMethod http://127.0.0.1:8000/api/v1/persistence/status -TimeoutSec 5
    $gpu = Invoke-RestMethod http://127.0.0.1:8000/api/v1/gpu/hardware -TimeoutSec 5
    Write-Host "`nNERO AI v$($h.version) LIVE | PG19=$($pg.connected) (mem=$($pg.memory_items_pg) sess=$($pg.sessions_pg) goals=$($pg.goal_runs_pg)) | Valkey9=$($h.valkey_connected) | OPA=$($h.opa_connected)" -ForegroundColor Green
    Write-Host "RTX GPU: $($gpu.gpu_name) | $($gpu.memory_used_mb)/$($gpu.memory_total_mb) MiB | $($gpu.temperature_c)°C | $($gpu.power_watts)W | Driver $($gpu.driver_version) (live=$($gpu.nvidia_smi_available))" -ForegroundColor Cyan
} catch {
    Write-Warning "Control plane still booting; check http://127.0.0.1:8000/api/v1/health in a few seconds."
}

Write-Host @"

Logs directory  : $LogDir
PID manifest    : $PidFile
Graceful stop   : powershell -ExecutionPolicy Bypass -File scripts/stop-nero.ps1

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
