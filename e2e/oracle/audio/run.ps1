$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
Set-Location $RepoRoot

$BlenderBin = if ($env:BLENDER_BIN) {
    $env:BLENDER_BIN
} else {
    Join-Path $RepoRoot ".cache\blender\blender-5.3.1-windows-x64\blender.exe"
}

if (-not (Test-Path $BlenderBin)) {
    throw "Blender 5.3.1 binary not found at '$BlenderBin'. Run 'node scripts/ensure-blender-bin.mjs --install' first."
}
$env:BLENDER_BIN = $BlenderBin

Write-Host "=== Audio & Loudness 1:1 Oracle vs Blender 5.3.1 ===" -ForegroundColor Cyan
& $BlenderBin --version

Write-Host "[1/2] Running direct Blender 5.3.1 + FFmpeg audio parity E2E suite (including ignored tests)..."
cargo test -p scene-core --no-fail-fast --test audio_blender_parity_e2e -- --include-ignored --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/2] Running scene-core sequencer/audio unit tests..."
cargo test -p scene-core --no-fail-fast --lib sequencer -- --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Audio & Loudness 1:1 Oracle: PASSED" -ForegroundColor Green
