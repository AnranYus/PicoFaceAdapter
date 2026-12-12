param(
    [ValidateSet("Debug", "Release")]
    [string]$Configuration = "Release",
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

$root = Split-Path -Parent $PSScriptRoot
$coreDir = Join-Path $root "core"
$distDir = Join-Path $root "dist"

Write-Host "=== [1/3] Rust Workspace ($Configuration) ===" -ForegroundColor Cyan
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

Write-Host "=== [2/3] Staging dist\ output ===" -ForegroundColor Cyan
$rustOut = Join-Path $coreDir ("target\" + $Configuration.ToLowerInvariant())

if (Test-Path $distDir) { Remove-Item -Recurse -Force $distDir }
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

Copy-Item -Path (Join-Path $rustOut "pico-daemon.exe") -Destination $distDir -Force
Copy-Item -Path (Join-Path $rustOut "driver_pico_pipe_redirect.dll") -Destination $distDir -Force

Write-Host "=== [3/3] Done ===" -ForegroundColor Green
Write-Host "Artifacts staged at: $distDir"
Get-ChildItem $distDir | Select-Object Name, Length | Format-Table -AutoSize
