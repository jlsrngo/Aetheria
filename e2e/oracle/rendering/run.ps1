$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
Set-Location $RepoRoot

Write-Host "=== Rendering (CPU & GPU) Direct Blender 5.3.1 Oracle Suite ===" -ForegroundColor Cyan

$BlenderBin = $env:BLENDER_BIN
if (-not $BlenderBin) {
    $Cached = Join-Path $RepoRoot ".cache\blender\blender-5.3.1-windows-x64\blender.exe"
    if (Test-Path $Cached) { $BlenderBin = $Cached }
}
if (-not $BlenderBin -or -not (Test-Path $BlenderBin)) {
    throw "Blender 5.3.1 binary not found. Set BLENDER_BIN or run: node scripts/ensure-blender-bin.mjs --install"
}

$GoldenDir = $env:AETHERIA_BLENDER_RENDERING_GOLDEN_DIR
if (-not $GoldenDir) {
    $GoldenDir = Join-Path ([System.IO.Path]::GetTempPath()) "aetheria\blender_rendering_golden"
}
$env:AETHERIA_BLENDER_RENDERING_GOLDEN_DIR = $GoldenDir

Write-Host "[1/4] Rendering 3 Blender 5.3.1 Cycles CPU golden scenes into $GoldenDir..."
& $BlenderBin --background --factory-startup --python-exit-code 1 --python scripts\generate-blender-rendering-golden.py
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/4] Running direct Blender Cycles pixel parity suite (RMSE / SSIM / CIEDE2000)..."
cargo test -p render-cpu --no-fail-fast --test blender_rendering_parity -- --include-ignored --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/4] Running core/render-cpu unit & radiometry_and_oracle tests..."
cargo test -p render-cpu --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[4/4] Running core/render-gpu unit & integration tests..."
cargo test -p render-gpu --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Rendering (CPU & GPU) Direct Blender 5.3.1 Oracle Suite: PASSED" -ForegroundColor Green
