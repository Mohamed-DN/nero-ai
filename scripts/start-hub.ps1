param(
    [string]$Hub = $env:NERO_HUB_DIR,
    [string]$Database = $env:NERO_HUB_DB,
    [switch]$NoBrowser
)
$ErrorActionPreference = 'Stop'
$entry = Join-Path $HOME ".nero-console/Open Nero AI.html"
$service = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "hub_console.py")).Path
if (!$Hub) {
    $sibling = Join-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) "agent-hub"
    $fallback = "C:\AI\agent-hub"
    if (Test-Path -LiteralPath $sibling -PathType Container) {
        $Hub = $sibling
    } elseif (Test-Path -LiteralPath $fallback -PathType Container) {
        $Hub = $fallback
    } else {
        $Hub = $sibling
    }
}
$hubPath = (Resolve-Path -LiteralPath $Hub).Path
if (!$Database) {
    $Database = Join-Path $HOME ".nero-hub/hub.db"
    $legacy = Join-Path $HOME ".remoloc-agent-hub/hub.db"
    if (!(Test-Path -LiteralPath $Database) -and (Test-Path -LiteralPath $legacy -PathType Leaf)) {
        $Database = $legacy
    }
}
if (!(Test-Path -LiteralPath $Database -PathType Leaf)) {
    throw 'Hub database missing. Choose an existing file with -Database or NERO_HUB_DB.'
}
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
