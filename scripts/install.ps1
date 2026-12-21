param(
    [switch]$NoAutostart,
    [switch]$BuildOnly
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$binDir = Join-Path $root "bin"

# Stop existing instances before rebuilding
Get-Process Desktop2, AetherWidget, AetherDashboard -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400

& (Join-Path $PSScriptRoot "build.ps1")
if ($BuildOnly) { return }

$apps = @(
    @{ Name = "AetherDesktop2";    Exe = (Join-Path $binDir "Desktop2.exe") },
    @{ Name = "AetherMediaWidget"; Exe = (Join-Path $binDir "AetherWidget.exe") },
    @{ Name = "AetherDashboard";   Exe = (Join-Path $binDir "AetherDashboard.exe") }
)

if (-not $NoAutostart) {
    $runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
    foreach ($app in $apps) {
        Set-ItemProperty -Path $runKey -Name $app.Name -Value "`"$($app.Exe)`""
    }
    Write-Host "Autostart enabled in HKCU\...\Run" -ForegroundColor Yellow
}

foreach ($app in $apps) {
    Start-Process -FilePath $app.Exe
}

Write-Host "`nAether Widgets Suite is now running!" -ForegroundColor Green
Write-Host "  - Desktop 2.0:            Alt + ~  (or top-center edge on clean desktop)"
Write-Host "  - Liquid Glass Player:    Alt + M  (draggable on desktop)"
Write-Host "  - Control Center Panel:   Alt + S  (or hover top-right corner)"
