# Packages AetherSuite.exe + companion assets + 1-click installer into dist\AetherSuite-win64-portable.zip with SHA256SUMS.txt
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$Root = Split-Path -Parent $PSScriptRoot
$ExePath = Join-Path $Root "AetherSuite.exe"
$ReleaseExe = Join-Path $Root "target\release\AetherSuite.exe"
if ((Test-Path $ReleaseExe) -and ((-not (Test-Path $ExePath)) -or ((Get-Item $ReleaseExe).LastWriteTimeUtc -gt (Get-Item $ExePath).LastWriteTimeUtc))) {
    Copy-Item -Force $ReleaseExe $ExePath
}
if (-not (Test-Path $ExePath)) {
    & (Join-Path $PSScriptRoot "build.ps1")
}

$DistDir = Join-Path $Root "dist"
$StageDir = Join-Path $DistDir "AetherSuite-win64"
$ZipPath = Join-Path $DistDir "AetherSuite-win64-portable.zip"
$SumPath = Join-Path $DistDir "SHA256SUMS.txt"

if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item -Force $ExePath (Join-Path $StageDir "AetherSuite.exe")
foreach ($file in @("README.md", "LICENSE", "NOTICE")) {
    $src = Join-Path $Root $file
    if (Test-Path $src) {
        Copy-Item -Force $src (Join-Path $StageDir $file)
    }
}
foreach ($dir in @("wallpaper", "vscode", "scripts")) {
    $src = Join-Path $Root $dir
    if (Test-Path $src) {
        Copy-Item -Recurse -Force $src (Join-Path $StageDir $dir)
    }
}

# Double-click out-of-the-box setup launcher inside the portable bundle
$SetupCmd = @"
@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\install_portable.ps1"
pause
"@
Set-Content -Path (Join-Path $StageDir "Install-AetherSuite.cmd") -Value $SetupCmd -Encoding ASCII

Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal

$exeHash = (Get-FileHash -Algorithm SHA256 $ExePath).Hash.ToLower()
$zipHash = (Get-FileHash -Algorithm SHA256 $ZipPath).Hash.ToLower()
@(
    "$exeHash  AetherSuite.exe"
    "$zipHash  AetherSuite-win64-portable.zip"
) | Set-Content -Encoding UTF8 $SumPath

Write-Host ""
Write-Host "Packaged portable + 1-click installer release:" -ForegroundColor Green
Write-Host "  ZIP:    $ZipPath" -ForegroundColor Cyan
Write-Host "  SHA256: $zipHash" -ForegroundColor DarkGray
Write-Host "  EXE256: $exeHash" -ForegroundColor DarkGray
