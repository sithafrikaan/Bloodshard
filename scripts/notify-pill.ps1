<#
.SYNOPSIS
    Trigger a live BloodShard Dynamic Pill notification via the zero-socket Agent/Build Pill Bridge.

.DESCRIPTION
    Atomically writes %LOCALAPPDATA%\BloodShard\pill_event.json so a running BloodShard instance
    smoothly expands its Dynamic Pill with the event banner (and focuses FocusWindow when clicked).

.EXAMPLE
    .\scripts\notify-pill.ps1 -Title "Build Succeeded" -Subtitle "BloodShard v0.03 ready" -Status success
    .\scripts\notify-pill.ps1 -Title "Agent Done" -Subtitle "Tests 42/42 green" -Status info -FocusWindow "Visual Studio Code" -Ttl 10
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Title,

    [Parameter(Mandatory = $false)]
    [string]$Subtitle = "",

    [Parameter(Mandatory = $false)]
    [ValidateSet("info", "success", "warn", "error")]
    [string]$Status = "info",

    [Parameter(Mandatory = $false)]
    [string]$FocusWindow = "",

    [Parameter(Mandatory = $false)]
    [ValidateRange(1, 60)]
    [int]$Ttl = 8
)

$ErrorActionPreference = "Stop"

$dir = Join-Path $env:LOCALAPPDATA "BloodShard"
if (-not (Test-Path -LiteralPath $dir)) {
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
}

$targetPath = Join-Path $dir "pill_event.json"
$tmpPath = Join-Path $dir ("pill_event." + [Guid]::NewGuid().ToString("N") + ".tmp")

$payload = [ordered]@{
    title        = $Title
    subtitle     = $Subtitle
    status       = $Status
    focus_window = $FocusWindow
    ttl_secs     = $Ttl
    timestamp_ms = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
}

$json = $payload | ConvertTo-Json -Compress
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($tmpPath, $json, $utf8NoBom)

if (Test-Path -LiteralPath $targetPath) {
    [System.IO.File]::Replace($tmpPath, $targetPath, [NullString]::Value, $true)
} else {
    [System.IO.File]::Move($tmpPath, $targetPath)
}

Write-Output "Sent BloodShard pill event ($Status): $Title -> $targetPath"
