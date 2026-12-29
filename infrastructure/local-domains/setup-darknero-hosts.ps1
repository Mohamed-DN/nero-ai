# =============================================================================
# NERO AI v0.8.0 — Local-Only *.darknero.com Hosts Installer (Windows / Linux)
# Maps all *.darknero.com subdomains strictly to 127.0.0.1 (loopback only).
# Run once in an Administrator PowerShell:
#   powershell -ExecutionPolicy Bypass -File infrastructure\local-domains\setup-darknero-hosts.ps1
# Remove anytime:
#   powershell -ExecutionPolicy Bypass -File infrastructure\local-domains\setup-darknero-hosts.ps1 -Remove
# =============================================================================

param(
    [switch]$Remove
)

$ErrorActionPreference = "Stop"
$hostsPath = "$env:SystemRoot\System32\drivers\etc\hosts"
$markerStart = "# >>> NERO AI LOCAL DOMAINS (127.0.0.1 ONLY) >>>"
$markerEnd   = "# <<< NERO AI LOCAL DOMAINS <<<"

$domains = @(
    "darknero.com",
    "www.darknero.com",
    "app.darknero.com",
    "console.darknero.com",
    "api.darknero.com",
    "grafana.darknero.com",
    "metrics.darknero.com",
    "traces.darknero.com",
    "vector.darknero.com",
    "search.darknero.com",
    "llm.darknero.com",
    "voice.darknero.com"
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
    Write-Host "Removed local *.darknero.com entries from $hostsPath." -ForegroundColor Green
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

Write-Host "Installed $($domains.Count) local-only *.darknero.com entries -> 127.0.0.1 (rootless Caddy proxy on :8080):" -ForegroundColor Green
foreach ($d in $domains) {
    Write-Host "  http://${d}:8080" -ForegroundColor Cyan
}
