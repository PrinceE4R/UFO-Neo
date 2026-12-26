# Universal File Opener (UFO) - Neo :: Windows "Open With" Installer (No Admin Required)
$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ProjectDir = Split-Path -Parent $ScriptDir
$ExePath = Join-Path $ProjectDir "target\release\ufo-neo.exe"

if (-not (Test-Path $ExePath)) {
    Write-Host "Building release binary first..." -ForegroundColor Yellow
    Push-Location $ProjectDir
    cargo build --release
    Pop-Location
}

if (-not (Test-Path $ExePath)) {
    Write-Error "Could not find $ExePath. Run 'cargo build --release' first."
    exit 1
}

& $ExePath --register-open-with
Write-Host "Done! Right-click any file in Windows Explorer -> 'Open with UFO - Neo' or 'Open with'." -ForegroundColor Green
