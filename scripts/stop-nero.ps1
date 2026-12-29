<#
.SYNOPSIS
  Gracefully stops NERO AI host daemons (tunnels, Basalt, Voice) and Podman containers.
#>
[CmdletBinding()]
param(
    [switch]$KeepContainers
)

$ErrorActionPreference = "Continue"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$PidFile = Join-Path $env:TEMP "nero-ai-launcher-pids.json"

Write-Host "=== NERO AI v0.10.0 — Graceful Shutdown ===" -ForegroundColor Yellow

if (Test-Path $PidFile) {
    $items = Get-Content $PidFile -Raw | ConvertFrom-Json
    foreach ($it in @($items)) {
        if ($it.pid) {
            Write-Host "Stopping $($it.name) (PID $($it.pid))..."
            Stop-Process -Id $it.pid -Force -ErrorAction SilentlyContinue
        }
    }
    Remove-Item $PidFile -Force -ErrorAction SilentlyContinue
}

if (-not $KeepContainers) {
    Push-Location $RepoRoot
    try {
        podman compose `
            -f infrastructure/podman/podman-compose.yml `
            -f infrastructure/podman/podman-compose.observability.yml `
            down
    } finally {
        Pop-Location
    }
}

Write-Host "NERO AI stopped cleanly. All PG 19.0 & Valkey 9 volumes are preserved." -ForegroundColor Green
