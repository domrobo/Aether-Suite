$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$binDir = Join-Path $root "bin"
New-Item -ItemType Directory -Path $binDir -Force | Out-Null

$cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
if ($cargoCmd) {
    $cargo = $cargoCmd.Source
} else {
    $fallback = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
    if (Test-Path $fallback) {
        $cargo = $fallback
    } else {
        throw "Rust toolchain (cargo.exe) not found. Install Rust via https://rustup.rs"
    }
}

$manifest = Join-Path $root "Cargo.toml"
Write-Host "Building unified AetherSuite.exe (Rust release profile) ..." -ForegroundColor Cyan
& $cargo build --release --manifest-path "$manifest"
if ($LASTEXITCODE -ne 0) {
    throw "Cargo release build failed."
}

$builtExe = Join-Path $root "target\release\AetherSuite.exe"
if (-not (Test-Path $builtExe)) {
    throw "Expected compiled binary not found: $builtExe"
}

# Remove obsolete multi-exe binaries if present
foreach ($old in @("Desktop2.exe", "AetherWidget.exe", "AetherDashboard.exe")) {
    $oldPath = Join-Path $binDir $old
    if (Test-Path $oldPath) {
        Remove-Item -Path $oldPath -Force -ErrorAction SilentlyContinue
    }
}

Copy-Item -Path $builtExe -Destination (Join-Path $binDir "AetherSuite.exe") -Force
Copy-Item -Path $builtExe -Destination (Join-Path $root "AetherSuite.exe") -Force

Write-Host "`nUnified AetherSuite.exe compiled cleanly:" -ForegroundColor Green
Write-Host "  -> $(Join-Path $root 'AetherSuite.exe')" -ForegroundColor Green
Write-Host "  -> $(Join-Path $binDir 'AetherSuite.exe')" -ForegroundColor Green
