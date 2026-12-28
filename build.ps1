<#
.SYNOPSIS
    Builds BloodShard (bloodshard_core.dll in Blood + bloodshard.exe in Rust)
    and stages both binaries cleanly into .\dist\.

.PARAMETER SkipTests
    Skip running Blood unit tests before building.

.PARAMETER DebugBuild
    Build Rust host in debug mode instead of release mode.
#>
[CmdletBinding()]
param(
    [switch]$SkipTests,
    [switch]$DebugBuild
)

$ErrorActionPreference = "Continue"
$RepoRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
$CoreDir  = Join-Path $RepoRoot "bloodshard_core"
$HostDir  = Join-Path $RepoRoot "bloodshard_win"
$DistDir  = Join-Path $RepoRoot "dist"

# Locate blood.exe
$BloodExe = $null
$BloodCandidates = @(
    (Join-Path $env:USERPROFILE ".blood\bin\blood.exe")
)
foreach ($cand in $BloodCandidates) {
    if (Test-Path $cand) {
        $BloodExe = $cand
        break
    }
}
if (-not $BloodExe) {
    $cmd = Get-Command blood.exe -ErrorAction SilentlyContinue
    if ($cmd) { $BloodExe = $cmd.Source }
}
if (-not $BloodExe) {
    throw "Could not find blood.exe. Install Blood v0.0.23+ or add it to PATH."
}

# Ensure Scoop LLVM (clang + lld-link) is on PATH if not already available
$ScoopLlvmBin = Join-Path $env:USERPROFILE "scoop\apps\llvm\current\bin"
if ((Test-Path $ScoopLlvmBin) -and (-not (Get-Command clang.exe -ErrorAction SilentlyContinue))) {
    $env:PATH = "$ScoopLlvmBin;$env:PATH"
}

Write-Host "==> [1/3] Building bloodshard_core.dll (Blood)" -ForegroundColor Cyan
Push-Location $CoreDir
try {
    & $BloodExe check
    if ($LASTEXITCODE -ne 0) { throw "blood check failed with exit code $LASTEXITCODE" }

    if (-not $SkipTests) {
        Write-Host "    Running Blood unit tests..." -ForegroundColor DarkGray
        & $BloodExe test
        if ($LASTEXITCODE -ne 0) { throw "blood test failed with exit code $LASTEXITCODE" }
    }

    & $BloodExe build bloodshard_core --emit cdylib --emit-header generated_abi.h -o bloodshard_core.dll
    if ($LASTEXITCODE -ne 0) { throw "blood build cdylib failed with exit code $LASTEXITCODE" }
}
finally {
    Pop-Location
}

Write-Host "==> [2/3] Building bloodshard.exe + bloodshard_watchdog.exe (Rust Windows 11 host)" -ForegroundColor Cyan
Push-Location $HostDir
try {
    if (-not $SkipTests) {
        Write-Host "    Running Rust host unit tests..." -ForegroundColor DarkGray
        & cargo test
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }
    }
    if ($DebugBuild) {
        & cargo build --bins
        $BuiltExe      = Join-Path $HostDir "target\debug\bloodshard.exe"
        $BuiltWatchdog = Join-Path $HostDir "target\debug\bloodshard_watchdog.exe"
    } else {
        & cargo build --release --bins
        $BuiltExe      = Join-Path $HostDir "target\release\bloodshard.exe"
        $BuiltWatchdog = Join-Path $HostDir "target\release\bloodshard_watchdog.exe"
    }
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
}
finally {
    Pop-Location
}

Write-Host "==> [3/3] Staging artifacts in dist\" -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
Copy-Item -Force (Join-Path $CoreDir "bloodshard_core.dll") (Join-Path $DistDir "bloodshard_core.dll")
Copy-Item -Force $BuiltExe (Join-Path $DistDir "bloodshard.exe")
Copy-Item -Force $BuiltWatchdog (Join-Path $DistDir "bloodshard_watchdog.exe")

$ExeSizeKb      = [math]::Round((Get-Item (Join-Path $DistDir "bloodshard.exe")).Length / 1KB, 1)
$WatchdogSizeKb = [math]::Round((Get-Item (Join-Path $DistDir "bloodshard_watchdog.exe")).Length / 1KB, 1)
$DllSizeKb      = [math]::Round((Get-Item (Join-Path $DistDir "bloodshard_core.dll")).Length / 1KB, 1)

Write-Host ""
Write-Host "Build succeeded!" -ForegroundColor Green
Write-Host "  dist\bloodshard.exe          ($ExeSizeKb KB)"
Write-Host "  dist\bloodshard_watchdog.exe ($WatchdogSizeKb KB)"
Write-Host "  dist\bloodshard_core.dll     ($DllSizeKb KB)"
Write-Host ""
Write-Host "Run (replaces Windows taskbar with watchdog failsafe):" -ForegroundColor Yellow
Write-Host "  .\dist\bloodshard.exe"
Write-Host "Run in safe side-by-side preview mode:" -ForegroundColor Yellow
Write-Host "  .\dist\bloodshard.exe --try"
Write-Host "Stop cleanly / Emergency taskbar restore:" -ForegroundColor Yellow
Write-Host "  .\dist\bloodshard.exe --quit"
Write-Host "  .\dist\bloodshard.exe --restore"
