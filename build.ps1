#Requires -Version 7.0
<#
.SYNOPSIS
    Build the ncnn vulkan CC single-file release executable.
.DESCRIPTION
    Runs cargo build --release --features custom-protocol in src-tauri and copies the
    resulting binary to dist\ncnn vulkan CC.exe (fixed deliverable name).
#>
$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$Src = Join-Path $Root 'src-tauri'
$Dist = Join-Path $Root 'dist'
$Built = Join-Path $Src 'target\release\h3-app.exe'
$Output = Join-Path $Dist 'ncnn vulkan CC.exe'

$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if ($cargo) {
    $cargoExe = $cargo.Source
} else {
    $candidate = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (-not (Test-Path -LiteralPath $candidate)) {
        throw 'cargo not found. Install the Rust stable toolchain (x86_64-pc-windows-msvc) first.'
    }
    $cargoExe = $candidate
}

Write-Host '==> cargo build --release --features custom-protocol' -ForegroundColor Cyan
Push-Location $Src
try {
    & $cargoExe build --release --features custom-protocol
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

if (-not (Test-Path -LiteralPath $Built)) {
    throw "Build artifact not found: $Built"
}

New-Item -ItemType Directory -Path $Dist -Force | Out-Null
Copy-Item -LiteralPath $Built -Destination $Output -Force
$item = Get-Item -LiteralPath $Output
$hash = (Get-FileHash -LiteralPath $Output -Algorithm SHA256).Hash
Write-Host ("Built: {0} ({1} bytes)" -f $Output, $item.Length) -ForegroundColor Green
Write-Host ("SHA256: {0}" -f $hash) -ForegroundColor Green
