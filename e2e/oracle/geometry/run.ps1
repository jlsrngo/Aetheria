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

$GoldenOut = if ($env:AETHERIA_BLENDER_GOLDEN_JSON) {
    $env:AETHERIA_BLENDER_GOLDEN_JSON
} else {
    Join-Path $env:TEMP "aetheria\blender_golden.json"
}
$env:AETHERIA_BLENDER_GOLDEN_JSON = $GoldenOut
$env:BLENDER_BIN = $BlenderBin
$env:AETHERIA_BLENDER_EXE = $BlenderBin

Write-Host "=== Geometry 1:1 Oracle vs Blender 5.3.1 ===" -ForegroundColor Cyan
& $BlenderBin --version

Write-Host "[1/2] Generating live Blender 5.3.1 Geometry golden JSON at $GoldenOut..."
& $BlenderBin --background --factory-startup --python-exit-code 1 `
    --python (Join-Path $RepoRoot "scripts\generate-blender-golden.py")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/2] Running geometry::blender_golden 1:1 oracle tests..."
cargo test -p geometry --no-fail-fast --test blender_golden -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Geometry 1:1 Oracle: PASSED" -ForegroundColor Green
