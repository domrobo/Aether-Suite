param(
    [switch]$NoAutostart,
    [switch]$BuildOnly,
    [switch]$Minimized
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

# Stop any running suite or legacy processes before updating binary
Get-Process AetherSuite, Desktop2, AetherWidget, AetherDashboard -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 350

& (Join-Path $PSScriptRoot "build.ps1")
if ($BuildOnly) { return }

$suiteExe = Join-Path $root "AetherSuite.exe"
$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

# Clean up legacy separate registry keys
foreach ($old in @("AetherDesktop2", "AetherMediaWidget", "AetherDashboard")) {
    Remove-ItemProperty -Path $runKey -Name $old -ErrorAction SilentlyContinue
}

if (-not $NoAutostart) {
    Set-ItemProperty -Path $runKey -Name "AetherSuite" -Value "`"$suiteExe`" --minimized"
    Write-Host "Autostart enabled in HKCU\...\Run (AetherSuite --minimized)" -ForegroundColor Yellow
}

if ($Minimized) {
    Start-Process -FilePath $suiteExe -ArgumentList "--minimized" -WorkingDirectory $root
} else {
    Start-Process -FilePath $suiteExe -WorkingDirectory $root
}

Write-Host "`nAether Suite is now running!" -ForegroundColor Green
Write-Host "  - Launcher & Settings:    Alt + A  (or double-click AetherSuite.exe / tray icon)"
Write-Host "  - Desktop 2.0:            Alt + ~  (or top-center edge on clean desktop)"
Write-Host "  - Liquid Glass Player:    Alt + M  (draggable on desktop)"
Write-Host "  - Control Center Panel:   Alt + S  (or hover top-right corner)"
