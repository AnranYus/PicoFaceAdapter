param(
    [ValidateSet("Debug", "Release")]
    [string]$Configuration = "Release",
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

$root = Split-Path -Parent $PSScriptRoot
$coreDir = Join-Path $root "core"
$uiProject = Join-Path $root "gui\PicoFaceAdapter.UI\PicoFaceAdapter.UI.csproj"
$distDir = Join-Path $root "dist"
$keepLanguages = @("en-US", "zh-CN", "zh-TW")

Write-Host "=== [1/4] Rust Workspace ($Configuration) ===" -ForegroundColor Cyan
Push-Location $coreDir
try {
    if (-not $SkipTests) {
        cargo test --workspace --all-targets
        if ($LASTEXITCODE -ne 0) { throw "Rust tests failed" }
    }
    if ($Configuration -eq "Release") {
        cargo build --workspace --release
    } else {
        cargo build --workspace
    }
    if ($LASTEXITCODE -ne 0) { throw "Rust build failed" }
} finally {
    Pop-Location
}

Write-Host "=== [2/4] Staging core into dist\ ===" -ForegroundColor Cyan
$rustOut = Join-Path $coreDir ("target\" + $Configuration.ToLowerInvariant())

if (Test-Path $distDir) { Remove-Item -Recurse -Force $distDir }
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

Copy-Item -Path (Join-Path $rustOut "pico-daemon.exe") -Destination $distDir -Force
Copy-Item -Path (Join-Path $rustOut "driver_pico_pipe_redirect.dll") -Destination $distDir -Force

Write-Host "=== [3/4] WinUI frontend ($Configuration) ===" -ForegroundColor Cyan
if (-not (Get-Command dotnet -ErrorAction SilentlyContinue)) { throw ".NET SDK (dotnet) not found" }
dotnet publish $uiProject -c $Configuration -r win-x64 --self-contained false -o $distDir -p:DebugType=None -p:DebugSymbols=false
if ($LASTEXITCODE -ne 0) { throw "UI publish failed" }

Get-ChildItem $distDir -Directory |
    Where-Object { $_.Name -match '^[a-z]{2,3}(-[a-z0-9]+)+$' -and $keepLanguages -notcontains $_.Name } |
    Remove-Item -Recurse -Force

Write-Host "=== [4/4] Done ===" -ForegroundColor Green
Write-Host "Artifacts staged at: $distDir"
Get-ChildItem $distDir -File | Where-Object { $_.Name -like "pico-*" -or $_.Name -like "PicoFaceAdapter*" -or $_.Name -like "driver_*" } |
    Select-Object Name, Length | Format-Table -AutoSize
