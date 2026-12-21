$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$srcDir = Join-Path $root "src"
$binDir = Join-Path $root "bin"
New-Item -ItemType Directory -Path $binDir -Force | Out-Null

$csc = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if (-not (Test-Path $csc)) {
    throw "Built-in .NET Framework 4.0 C# compiler not found at $csc"
}

$fwDir = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319"
$wmDir = "C:\Windows\System32\WinMetadata"

Write-Host "[1/3] Compiling Desktop2.exe ..." -ForegroundColor Cyan
& $csc /nologo /optimize+ /target:winexe /out:"$binDir\Desktop2.exe" `
    /r:System.dll /r:System.Core.dll /r:System.Drawing.dll /r:System.Windows.Forms.dll /r:System.Web.Extensions.dll `
    "$srcDir\Desktop2.cs"
if ($LASTEXITCODE -ne 0) { throw "Failed to compile Desktop2.cs" }

Write-Host "[2/3] Compiling AetherWidget.exe ..." -ForegroundColor Cyan
& $csc /nologo /optimize+ /target:winexe /out:"$binDir\AetherWidget.exe" `
    /r:System.dll /r:System.Core.dll /r:System.Drawing.dll /r:System.Windows.Forms.dll /r:System.Web.Extensions.dll `
    /r:"$fwDir\System.Runtime.dll" /r:"$fwDir\System.Runtime.WindowsRuntime.dll" `
    /r:"$wmDir\Windows.Foundation.winmd" /r:"$wmDir\Windows.Media.winmd" /r:"$wmDir\Windows.Storage.winmd" `
    "$srcDir\AetherWidget.cs"
if ($LASTEXITCODE -ne 0) { throw "Failed to compile AetherWidget.cs" }

Write-Host "[3/3] Compiling AetherDashboard.exe ..." -ForegroundColor Cyan
& $csc /nologo /optimize+ /target:winexe /out:"$binDir\AetherDashboard.exe" `
    /r:System.dll /r:System.Core.dll /r:System.Drawing.dll /r:System.Windows.Forms.dll /r:System.Management.dll /r:System.Web.Extensions.dll `
    /r:"$fwDir\System.Runtime.dll" /r:"$fwDir\System.Runtime.WindowsRuntime.dll" `
    /r:"$wmDir\Windows.Foundation.winmd" /r:"$wmDir\Windows.Media.winmd" /r:"$wmDir\Windows.Storage.winmd" /r:"$wmDir\Windows.System.winmd" `
    "$srcDir\AetherDashboard.cs"
if ($LASTEXITCODE -ne 0) { throw "Failed to compile AetherDashboard.cs" }

Write-Host "`nAll 3 native Windows 11 apps compiled cleanly into: $binDir" -ForegroundColor Green
