<#
.SYNOPSIS
  Idempotent, standalone Windows workstation launcher for NERO AI v1.0.3.
.DESCRIPTION
  Runs Basalt v0.12.0 (RTX 5070 Ti), SSH Podman loopback bridges, and optional NERO Voice
  as independent detached Windows OS background processes via WMI Win32_Process (survives
  closing any IDE/chat Job Object) using Base64-encoded PowerShell (ZERO cmd.exe quoting!),
  records CreationDate + command marker to prevent PID-reuse kills on shutdown, binds
  socat bridges strictly to the private Podman VM IP + /32 source range (never 0.0.0.0),
  and mounts WSL2 /dev/dxg + /usr/lib/wsl:ro EXCLUSIVELY into nero-gpu-managerd.
.EXAMPLE
  .\scripts\start-nero.ps1 -WithBasalt -WithVoice
  .\scripts\start-nero.ps1 -WithBasalt
#>
[CmdletBinding()]
param(
    [switch]$WithBasalt,
    [switch]$WithVoice,
    [switch]$SkipCompose,
    [switch]$ResumeOnly,
    [string]$BasaltExe = "$env:USERPROFILE\.local\bin\basalt\basalt-v0.12.0-windows-x64\bin\basalt.exe",
    [string]$BasaltConfig = "$env:USERPROFILE\.nero\models\basalt.nero.json",
    [string]$ImageTag = "localhost/nero-os:1.0.3"
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$LogDir = Join-Path $env:USERPROFILE ".nero\logs"
$PidFile = Join-Path $env:USERPROFILE ".nero\launcher-pids.json"
$LocalDomain = if ($env:NERO_LOCAL_DOMAIN) { $env:NERO_LOCAL_DOMAIN } else { "nero.localhost" }
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

function Test-LocalPort([int]$Port) {
    $c = New-Object System.Net.Sockets.TcpClient
    try {
        $ar = $c.BeginConnect("127.0.0.1", $Port, $null, $null)
        if ($ar.AsyncWaitHandle.WaitOne(250, $false)) { $c.EndConnect($ar); return $true }
        return $false
    } catch { return $false } finally { $c.Close() }
}

function Start-DetachedDaemon {
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$ExePath,
        [Parameter(Mandatory)][string[]]$Arguments,
        [Parameter(Mandatory)][string]$WorkingDirectory,
        [string]$OutLog,
        [string]$ErrLog,
        [hashtable]$EnvVars = @{}
    )
    # Pass all arguments via UTF-8 Base64 JSON -> ZERO cmd.exe or shell metacharacter quoting!
    $specObj = @{
        exe  = $ExePath
        args = $Arguments
        cwd  = $WorkingDirectory
        out  = $OutLog
        err  = $ErrLog
        env  = $EnvVars
    }
    $specB64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes(($specObj | ConvertTo-Json -Depth 5 -Compress)))
    $marker = "nero:$Name"
    $runnerScript = @"
# $marker
`$s = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('$specB64')) | ConvertFrom-Json
if (`$s.env) {
  foreach (`$p in `$s.env.PSObject.Properties) {
    [Environment]::SetEnvironmentVariable(`$p.Name, [string]`$p.Value, 'Process')
  }
}
Set-Location -LiteralPath `$s.cwd
`$argArr = @(`$s.args)
if (`$s.out -and `$s.err) {
  & `$s.exe @argArr 1> `$s.out 2> `$s.err
} elseif (`$s.err) {
  & `$s.exe @argArr 2> `$s.err
} else {
  & `$s.exe @argArr
}
"@
    $encodedCmd = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($runnerScript))
    $psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $cmdLine = "`"$psExe`" -NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand $encodedCmd"

    $startup = New-CimInstance -ClassName Win32_ProcessStartup -Property @{ ShowWindow = [uint16]0 } -ClientOnly
    $res = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
        CommandLine               = $cmdLine
        CurrentDirectory          = $WorkingDirectory
        ProcessStartupInformation = $startup
    }
    if ($res.ReturnValue -ne 0) {
        throw "Failed to spawn detached daemon '$Name' (Win32_Process code=$($res.ReturnValue))"
    }
    $procId = [int]$res.ProcessId
    $creationIso = ""
    try {
        $procInfo = Get-CimInstance Win32_Process -Filter "ProcessId=$procId" -ErrorAction SilentlyContinue
        if ($procInfo -and $procInfo.CreationDate) {
            $creationIso = $procInfo.CreationDate.ToUniversalTime().ToString("o")
        }
    } catch {}
    return @{
        name          = $Name
        pid           = $procId
        creation_date = $creationIso
        cmd_marker    = $encodedCmd.Substring(0, [Math]::Min(64, $encodedCmd.Length))
        exe           = (Split-Path $ExePath -Leaf)
    }
}

Write-Host "`n=== NERO AI v1.0.3 — Standalone Windows Workstation Launcher ===" -ForegroundColor Cyan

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

# 3. Start Podman stack (least-privilege WSL2 /dev/dxg mount ONLY on nero-gpu-managerd)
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
            Write-Host "Detected WSL2 /dev/dxg + nvidia-smi: enabling least-privilege RTX 5070 Ti telemetry on nero-gpu-managerd." -ForegroundColor Green
            $composeArgs += @("-f", "infrastructure/podman/podman-compose.windows-gpu.yml")
        }
        $composeArgs += @("up", "-d")
        & podman @composeArgs
    } finally {
        Pop-Location
    }
}

# 4. Ensure detached Windows host processes via WMI Win32_Process + Base64 PowerShell (zero cmd.exe!)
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
        $rec = Start-DetachedDaemon -Name "basalt" -ExePath $BasaltExe `
            -WorkingDirectory (Split-Path $BasaltConfig -Parent) `
            -OutLog (Join-Path $LogDir "basalt.out.log") `
            -ErrLog (Join-Path $LogDir "basalt.err.log") `
            -Arguments @(
                "serve", "--config", $BasaltConfig, "--port", "8088",
                "--allowed-host", "host.containers.internal",
                "--reasoning-budget-tokens", "2048", "--thinking-loop-tokens", "48",
                "--thinking-max-codeblocks", "6", "--answer-room", "auto", "--force-call-on-reopen"
            )
        $pids = @($pids | Where-Object { $_.name -ne "basalt" }) + $rec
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
        if (!(Test-Path $voicePy) -and (Test-Path (Join-Path $RepoRoot ".git") -PathType Leaf)) {
            $common = git -C $RepoRoot rev-parse --path-format=absolute --git-common-dir
            if ($common) {
                $voicePy = Join-Path (Split-Path -Parent $common) "services\nero-voice\.venv\Scripts\python.exe"
            }
        }
        if (Test-Path $voicePy) {
            Write-Host "Starting detached NERO Voice on 127.0.0.1:8093 (CPU, 0 MiB VRAM)..."
            $rec = Start-DetachedDaemon -Name "nero-voice" -ExePath $voicePy `
                -WorkingDirectory $voiceDir `
                -OutLog (Join-Path $LogDir "voice.out.log") `
                -ErrLog (Join-Path $LogDir "voice.err.log") `
                -EnvVars @{
                    NERO_WHISPER_MODEL  = "small"
                    NERO_WHISPER_DEVICE = "cpu"
                    NERO_WHISPER_COMPUTE = "int8"
                    NERO_QWEN_TTS_MODEL = "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice"
                    NERO_QWEN_TTS_DEVICE = "cpu"
                    NERO_TTS_ISOLATED    = "1"
                    NERO_API_URL        = "http://127.0.0.1:8000"
                    NERO_BASALT_URL     = "http://127.0.0.1:8088"
                } `
                -Arguments @("-m", "uvicorn", "server:app", "--host", "127.0.0.1", "--port", "8093")
            $pids = @($pids | Where-Object { $_.name -ne "nero-voice" }) + $rec
        } else {
            Write-Warning "NERO Voice venv not found at $voicePy."
        }
    }
}

if ($ResumeOnly -and !(Test-LocalPort 11434) -and (Get-Command ollama.exe -ErrorAction SilentlyContinue)) {
    $ollama = (Get-Command ollama.exe -CommandType Application | Select-Object -First 1).Source
    $rec = Start-DetachedDaemon -Name "ollama" -ExePath $ollama -Arguments @("serve") -WorkingDirectory $LogDir -OutLog (Join-Path $LogDir "ollama.out.log") -ErrLog (Join-Path $LogDir "ollama.err.log")
    $pids = @($pids | Where-Object { $_.name -ne "ollama" }) + $rec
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
        # WSL mirrors a reverse tunnel back onto Windows. Wait for the real listener first.
        if ($ResumeOnly) {
            for ($n=0; $n -lt 100 -and !(Test-LocalPort $t.VmPort); $n++) { Start-Sleep -Milliseconds 250 }
            if (!(Test-LocalPort $t.VmPort)) { continue }
        }
        $vmListening = podman machine ssh "ss -tln 2>/dev/null | grep -q ':$($t.VmPort) ' && echo up || echo down" 2>$null
        if ($vmListening -match "up") {
            Write-Host "VM tunnel $($t.Name) (:$($t.VmPort)) already active."
            continue
        }
        Write-Host "Starting detached $($t.Name) (:$($t.VmPort))..."
        $rec = Start-DetachedDaemon -Name $t.Name -ExePath $gitSsh `
            -WorkingDirectory $LogDir `
            -ErrLog (Join-Path $LogDir "$($t.Name).err.log") `
            -Arguments @(
                "-n", "-N", "-o", "BatchMode=yes",
                "-o", "ExitOnForwardFailure=yes", "-o", "ServerAliveInterval=30",
                "-o", "StrictHostKeyChecking=no", "-i", $idPath, "-p", "$($cfg.Port)",
                "-R", $t.Spec, "$($cfg.RemoteUsername)@127.0.0.1"
            )
        $pids = @($pids | Where-Object { $_.name -ne $t.Name }) + $rec
    }
}

# 4d. Ensure host-network socat bridges bind strictly to private Podman VM IP + /32 source range (never 0.0.0.0!)
$ethLine = (podman machine ssh "ip -4 -brief addr show dev eth0" 2>$null) -join " "
$vmIp = ([regex]::Match($ethLine, '\b(\d+\.\d+\.\d+\.\d+)/')).Groups[1].Value
$bindOpts = if ($vmIp) { "bind=$vmIp,range=$vmIp/32,fork,reuseaddr" } else { "bind=127.0.0.1,fork,reuseaddr" }

foreach ($b in @(
    @{ Name = "nero-basalt-bridge"; Listen = 8081; Target = "127.0.0.1:8088" },
    @{ Name = "nero-ollama-bridge"; Listen = 11435; Target = "127.0.0.1:11434" }
)) {
    $expectedListen = "TCP-LISTEN:$($b.Listen),$bindOpts"
    $curCmd = podman inspect $b.Name --format "{{.Config.Cmd}}" 2>$null
    if ($curCmd -and ($curCmd -like "*$expectedListen*")) {
        continue
    }
    if ($ResumeOnly) { continue }
    podman rm -f $b.Name 2>$null | Out-Null
    podman run -d --name $b.Name --network host --restart unless-stopped `
        docker.io/alpine/socat:1.8.0.1 $expectedListen "TCP:$($b.Target)" | Out-Null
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
    Write-Host "`nNERO AI v$($h.version) LIVE | PG19=$($pg.connected) (mem=$($pg.memory_items_pg) sess=$($pg.sessions_pg) goals=$($pg.goal_runs_pg) err=$($pg.write_errors_total)) | Valkey9=$($h.valkey_connected) | OPA=$($h.opa_connected)" -ForegroundColor Green
    Write-Host "RTX GPU: $($gpu.gpu_name) | $($gpu.memory_used_mb)/$($gpu.memory_total_mb) MiB | $($gpu.temperature_c)°C | $($gpu.power_watts)W | Driver $($gpu.driver_version) (live=$($gpu.nvidia_smi_available) stale=$($gpu.stale))" -ForegroundColor Cyan
} catch {
    Write-Warning "Control plane still booting; check http://127.0.0.1:8000/api/v1/health in a few seconds."
}

Write-Host @"

Logs directory  : $LogDir
PID manifest    : $PidFile
Bridge bind     : $bindOpts
Graceful stop   : powershell -ExecutionPolicy Bypass -File scripts/stop-nero.ps1

Local Portals (127.0.0.1 loopback only):
  Mission Control : http://app.${LocalDomain}:8080/       (or http://127.0.0.1:8000/)
  Public Site     : http://${LocalDomain}:8080/           (or http://127.0.0.1:8000/site)
  Agent Index     : http://api.${LocalDomain}:8080/llms.txt
  Grafana 13 OSS  : http://grafana.${LocalDomain}:8080/   (or http://127.0.0.1:3000/)
  VictoriaMetrics : http://metrics.${LocalDomain}:8080/vmui
  Arize Phoenix   : http://traces.${LocalDomain}:8080/    (or http://127.0.0.1:6006/)
  Qdrant Rust     : http://vector.${LocalDomain}:8080/dashboard
  SearXNG Search  : http://search.${LocalDomain}:8080/    (or http://127.0.0.1:8888/)
"@
