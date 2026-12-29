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

Write-Host "=== NERO AI v1.0.0 — Graceful Shutdown ===" -ForegroundColor Yellow

if (Test-Path $PidFile) {
    $items = Get-Content $PidFile -Raw | ConvertFrom-Json
    foreach ($it in @($items)) {
        if ($it.pid) {
            Write-Host "Stopping $($it.name) process tree (PID $($it.pid))..."
            & taskkill.exe /PID $it.pid /T /F 2>$null | Out-Null
        }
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
