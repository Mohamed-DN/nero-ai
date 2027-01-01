param(
    [string]$Hub = (Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) "agent-hub"),
    [string]$Database = $(if ($env:NERO_HUB_DB) { $env:NERO_HUB_DB } else { Join-Path $HOME ".nero-hub/hub.db" }),
    [switch]$NoBrowser
)
$ErrorActionPreference = 'Stop'
$entry = Join-Path $HOME ".nero-console/Open Nero AI.html"
$service = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "hub_console.py")).Path
$hubPath = (Resolve-Path -LiteralPath $Hub).Path
$dbPath = (Resolve-Path -LiteralPath $Database).Path
$listener = Get-NetTCPConnection -LocalPort 8786 -State Listen -ErrorAction SilentlyContinue
if ($listener) {
    $proc = Get-CimInstance Win32_Process -Filter "ProcessId=$($listener.OwningProcess)"
    $cmd = $proc.CommandLine.Replace('/','\')
    if (!$cmd.Contains($service) -or !$cmd.Contains($hubPath) -or !$cmd.Contains($dbPath)) {
        throw 'Port 8786 is already in use by another application.'
    }
} else {
    $pythonPath = (Get-Command python -CommandType Application | Select-Object -First 1).Source
    $argsList = @('-I', ('"{0}"' -f $service), '--hub', ('"{0}"' -f $hubPath), '--db', ('"{0}"' -f $dbPath))
    $process = Start-Process -FilePath $pythonPath -ArgumentList $argsList -WindowStyle Hidden -PassThru
    for ($i=0; $i -lt 50; $i++) {
        Start-Sleep -Milliseconds 200
        if ($process.HasExited) { throw 'Hub console failed to start. Check the Hub directory and database.' }
        if ((Test-Path -LiteralPath $entry) -and (Get-NetTCPConnection -LocalPort 8786 -State Listen -ErrorAction SilentlyContinue)) { break }
    }
    if (!(Get-NetTCPConnection -LocalPort 8786 -State Listen -ErrorAction SilentlyContinue)) { throw 'Hub console startup timed out.' }
}
if (!(Test-Path -LiteralPath $entry)) { throw 'Missing personal launcher.' }
if (!$NoBrowser) { Start-Process -FilePath $entry }
Write-Output 'Nero AI + Hub ready on loopback.'
