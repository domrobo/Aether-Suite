$ErrorActionPreference = "Continue"
Get-Process Desktop2, AetherWidget, AetherDashboard -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
foreach ($name in @("AetherDesktop2", "AetherMediaWidget", "AetherDashboard")) {
    Remove-ItemProperty -Path $runKey -Name $name -ErrorAction SilentlyContinue
}

Write-Host "Stopped all Aether Widgets processes and removed autostart entries." -ForegroundColor Green
