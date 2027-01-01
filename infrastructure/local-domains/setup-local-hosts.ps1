# =============================================================================
# NERO AI v0.8.0 — Local-Only Hosts Installer (Windows / Linux)
# Maps NERO_LOCAL_DOMAIN (default nero.localhost) and its names strictly to 127.0.0.1 (loopback only).
# Run once in an Administrator PowerShell:
#   powershell -ExecutionPolicy Bypass -File infrastructure\local-domains\setup-local-hosts.ps1
# Remove anytime:
#   powershell -ExecutionPolicy Bypass -File infrastructure\local-domains\setup-local-hosts.ps1 -Remove
# =============================================================================

param(
    [switch]$Remove,
    [string]$Domain = $(if ($env:NERO_LOCAL_DOMAIN) { $env:NERO_LOCAL_DOMAIN } else { "nero.localhost" })
)

$ErrorActionPreference = "Stop"
$hostsPath = "$env:SystemRoot\System32\drivers\etc\hosts"
$markerStart = "# >>> NERO AI LOCAL DOMAINS (127.0.0.1 ONLY) >>>"
$markerEnd   = "# <<< NERO AI LOCAL DOMAINS <<<"

$domains = @(
    $Domain,
    "www.$Domain",
    "app.$Domain",
    "console.$Domain",
    "api.$Domain",
    "grafana.$Domain",
    "metrics.$Domain",
    "traces.$Domain",
    "vector.$Domain",
    "search.$Domain",
    "llm.$Domain",
    "voice.$Domain"
)

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator
)
if (-not $isAdmin) {
    Write-Host "Elevation required to edit $hostsPath. Re-run this script from an Administrator PowerShell:" -ForegroundColor Yellow
    Write-Host "  Start-Process powershell -Verb RunAs -ArgumentList '-ExecutionPolicy Bypass -File `"$PSCommandPath`"'" -ForegroundColor Cyan
    exit 1
}

$raw = Get-Content -Path $hostsPath -Raw
$pattern = [regex]::Escape($markerStart) + "[\s\S]*?" + [regex]::Escape($markerEnd) + "\r?\n?"
$cleaned = [regex]::Replace($raw, $pattern, "").TrimEnd()

if ($Remove) {
    Set-Content -Path $hostsPath -Value ($cleaned + "`r`n") -Encoding ascii
    ipconfig /flushdns | Out-Null
    Write-Host "Removed local NERO entries from $hostsPath." -ForegroundColor Green
    exit 0
}

$blockLines = @($markerStart)
foreach ($d in $domains) {
    $blockLines += "127.0.0.1`t$d"
}
$blockLines += $markerEnd
$block = $blockLines -join "`r`n"

$updated = $cleaned + "`r`n`r`n" + $block + "`r`n"
Set-Content -Path $hostsPath -Value $updated -Encoding ascii
ipconfig /flushdns | Out-Null

Write-Host "Installed $($domains.Count) local-only entries -> 127.0.0.1 (rootless Caddy proxy on :8080):" -ForegroundColor Green
foreach ($d in $domains) {
    Write-Host "  http://${d}:8080" -ForegroundColor Cyan
}
