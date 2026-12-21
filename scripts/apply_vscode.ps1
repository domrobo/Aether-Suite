param(
    [ValidateSet("aether_eclipse", "tokyo_night", "catppuccin_mocha")]
    [string]$Preset = "aether_eclipse"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$presetPath = Join-Path $root "vscode\presets\$Preset.settings.json"
$vscUser = Join-Path $env:APPDATA "Code\User"
$settingsPath = Join-Path $vscUser "settings.json"

if (Test-Path $settingsPath) {
    $bak = Join-Path $vscUser ("settings.backup_" + (Get-Date -Format "yyyyMMdd_HHmmss") + ".json")
    Copy-Item -Path $settingsPath -Destination $bak -Force
    Write-Host "Backed up current VS Code settings to: $bak" -ForegroundColor Yellow
}

$codeCmd = Get-Command code -ErrorAction SilentlyContinue
if ($codeCmd) {
    foreach ($ext in @("pkief.material-icon-theme", "miguelsolorio.fluent-icons", "catppuccin.catppuccin-vsc", "enkia.tokyo-night")) {
        Write-Host "Installing VS Code extension: $ext ..." -ForegroundColor Cyan
        & code --install-extension $ext --force | Out-Null
    }
}

New-Item -ItemType Directory -Path $vscUser -Force | Out-Null
Copy-Item -Path $presetPath -Destination $settingsPath -Force
Write-Host "Applied VS Code preset: $Preset" -ForegroundColor Green
