<#
.SYNOPSIS
    Out-of-the-box one-click user installer for Aether Suite (Windows 11, no admin required).
.DESCRIPTION
    Installs AetherSuite.exe and companion assets into %LOCALAPPDATA%\AetherSuite,
    creates Desktop and Start Menu shortcuts, configures instant logon autostart,
    and launches Aether Suite immediately.
#>
param(
    [switch]$NoAutostart,
    [switch]$NoDesktopShortcut,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "AetherSuite")
)

$ErrorActionPreference = "Stop"

# Locate AetherSuite.exe either next to this script or in its parent directory
$SourceDir = Split-Path -Parent $PSScriptRoot
if (-not (Test-Path (Join-Path $SourceDir "AetherSuite.exe"))) {
    $SourceDir = $PSScriptRoot
}
$SourceExe = Join-Path $SourceDir "AetherSuite.exe"
if (-not (Test-Path $SourceExe)) {
    throw "AetherSuite.exe not found next to installer script ($SourceDir)."
}

Write-Host "Installing Aether Suite to $InstallDir ..." -ForegroundColor Cyan

# Gracefully stop any running instances before replacing binary
Get-Process AetherSuite -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 350

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item -Force $SourceExe (Join-Path $InstallDir "AetherSuite.exe")

foreach ($file in @("README.md", "LICENSE", "NOTICE")) {
    $src = Join-Path $SourceDir $file
    if (Test-Path $src) {
        Copy-Item -Force $src (Join-Path $InstallDir $file)
    }
}
foreach ($dir in @("wallpaper", "vscode", "scripts")) {
    $src = Join-Path $SourceDir $dir
    if (Test-Path $src) {
        Copy-Item -Recurse -Force $src (Join-Path $InstallDir $dir)
    }
}

$InstalledExe = Join-Path $InstallDir "AetherSuite.exe"

# Create Start Menu & Desktop shortcuts via WScript.Shell
$wsh = New-Object -ComObject WScript.Shell
$startMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
$startLnk = $wsh.CreateShortcut((Join-Path $startMenuDir "Aether Suite.lnk"))
$startLnk.TargetPath = $InstalledExe
$startLnk.WorkingDirectory = $InstallDir
$startLnk.IconLocation = "$InstalledExe,0"
$startLnk.Description = "Aether Suite — Liquid Glass Widgets & Spotlight for Windows 11"
$startLnk.Save()

if (-not $NoDesktopShortcut) {
    $deskLnk = $wsh.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "Aether Suite.lnk"))
    $deskLnk.TargetPath = $InstalledExe
    $deskLnk.WorkingDirectory = $InstallDir
    $deskLnk.IconLocation = "$InstalledExe,0"
    $deskLnk.Description = "Aether Suite — Liquid Glass Widgets & Spotlight for Windows 11"
    $deskLnk.Save()
}

if (-not $NoAutostart) {
    $runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    Set-ItemProperty -Path $runKey -Name "AetherSuite" -Value "`"$InstalledExe`" --minimized"
    Write-Host "Autostart enabled (AetherSuite --minimized)" -ForegroundColor Yellow
}

Start-Process -FilePath $InstalledExe -WorkingDirectory $InstallDir

Write-Host ""
Write-Host "Aether Suite installed and launched!" -ForegroundColor Green
Write-Host "  Launcher:        Alt + A" -ForegroundColor Gray
Write-Host "  Spotlight:       Alt + Space" -ForegroundColor Gray
Write-Host "  Desktop 2.0:     Alt + ~" -ForegroundColor Gray
Write-Host "  Control Center:  Alt + S" -ForegroundColor Gray
Write-Host "  Media Widget:    Alt + M" -ForegroundColor Gray
Write-Host "  Aether Pocket:   Alt + P" -ForegroundColor Gray
Write-Host "  Aether Island:   Alt + I" -ForegroundColor Gray
