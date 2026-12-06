# dist.ps1 — 构建发布包（便携 zip）
# 用法: powershell -ExecutionPolicy Bypass -File tools\dist.ps1
param(
    [string]$Version = '0.1.0'
)
$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot

Write-Host '=== cargo build --release ==='
$env:CARGO_TARGET_DIR = Join-Path $root 'target'
$buildLog = Join-Path $root 'dist\build-release.log'
if (-not (Test-Path (Join-Path $root 'dist'))) { New-Item -ItemType Directory -Path (Join-Path $root 'dist') -Force | Out-Null }
cmd /c "cargo build --release --manifest-path `"$root\Cargo.toml`" >`"$buildLog`" 2>&1"
if ($LASTEXITCODE -ne 0) {
    Write-Host 'BUILD FAILED, last log lines:'
    Get-Content $buildLog -Tail 20
    exit 1
}
Get-Content $buildLog | Select-String 'Finished|Compiling renamer' | ForEach-Object { $_.Line }

$pkg = Join-Path $root "dist\renamer-v$Version-win64"
if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
New-Item -ItemType Directory -Path $pkg -Force | Out-Null

Copy-Item (Join-Path $root 'target\release\renamer.exe') $pkg
Copy-Item (Join-Path $root 'target\release\renamer-gui.exe') $pkg
Copy-Item (Join-Path $root 'README.md') $pkg
$license = Join-Path $root 'LICENSE'
if (Test-Path $license) { Copy-Item $license $pkg }

$zip = Join-Path $root "dist\renamer-v$Version-win64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $pkg -DestinationPath $zip
$size = [math]::Round((Get-Item $zip).Length / 1MB, 2)
Write-Host "=== DONE: $zip ($size MB) ==="
