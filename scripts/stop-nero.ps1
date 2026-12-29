<#
.SYNOPSIS
  Gracefully stops NERO AI host daemons (with anti-PID-reuse verification) and Podman containers.
#>
[CmdletBinding()]
param(
    [switch]$KeepContainers
)

$ErrorActionPreference = "Continue"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$PidFile = Join-Path $env:USERPROFILE ".nero\launcher-pids.json"

Write-Host "=== NERO AI v1.0.3 — Graceful Shutdown ===" -ForegroundColor Yellow

if (Test-Path $PidFile) {
    try {
        $raw = Get-Content $PidFile -Raw | ConvertFrom-Json
        if ($raw -and $raw.PSObject.Properties.Name -contains "value") { $raw = $raw.value }
        foreach ($it in @($raw)) {
            if (-not $it -or -not $it.pid) { continue }
            $proc = Get-CimInstance Win32_Process -Filter "ProcessId=$($it.pid)" -ErrorAction SilentlyContinue
            if (-not $proc) {
                Write-Host "Skipping $($it.name) (PID $($it.pid) already exited)."
                continue
            }
            # Anti-PID-reuse fail-closed check: require BOTH CreationDate AND CommandLine marker to match!
            $actualCreation = if ($proc.CreationDate) { $proc.CreationDate.ToUniversalTime().ToString("o") } else { "" }
            $creationOk = [bool]$it.creation_date -and ($actualCreation -eq $it.creation_date)
            $markerOk = [bool]$it.cmd_marker -and ($proc.CommandLine -and $proc.CommandLine.Contains($it.cmd_marker))
            if (-not ($creationOk -and $markerOk)) {
                Write-Warning "Refusing to kill PID $($it.pid) for '$($it.name)': process identity/CreationDate mismatch (PID reused by '$($proc.Name)')."
                continue
            }
            Write-Host "Stopping verified $($it.name) process tree (PID $($it.pid))..."
            & taskkill.exe /PID $it.pid /T /F 2>$null | Out-Null
        }
    } catch {
        Write-Warning "Failed reading PID manifest: $($_.Exception.Message)"
    }
    Remove-Item $PidFile -Force -ErrorAction SilentlyContinue
}

if (-not $KeepContainers) {
    Push-Location $RepoRoot
    try {
        podman rm -f nero-basalt-bridge nero-ollama-bridge 2>$null | Out-Null
        podman compose `
            -f infrastructure/podman/podman-compose.yml `
            -f infrastructure/podman/podman-compose.observability.yml `
            down
    } finally {
        Pop-Location
    }
}

Write-Host "NERO AI stopped cleanly. All PG 19.0 & Valkey 9 volumes are preserved." -ForegroundColor Green
