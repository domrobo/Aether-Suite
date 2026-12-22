$ErrorActionPreference = "Continue"
Get-Process AetherSuite, Desktop2, AetherWidget, AetherDashboard -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

$runKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
foreach ($name in @("AetherSuite", "AetherDesktop2", "AetherMediaWidget", "AetherDashboard")) {
    Remove-ItemProperty -Path $runKey -Name $name -ErrorAction SilentlyContinue
}

Write-Host "Stopped Aether Suite and removed autostart entries." -ForegroundColor Green
