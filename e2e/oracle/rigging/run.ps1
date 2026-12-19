$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
Set-Location $RepoRoot

Write-Host "=== Rigging & Skinning Direct Blender 5.3.1 Oracle Suite ===" -ForegroundColor Cyan

$BlenderBin = $env:BLENDER_BIN
if (-not $BlenderBin) {
    $Cached = Join-Path $RepoRoot ".cache\blender\blender-5.3.1-windows-x64\blender.exe"
    if (Test-Path $Cached) { $BlenderBin = $Cached }
}
if (-not $BlenderBin -or -not (Test-Path $BlenderBin)) {
    throw "Blender 5.3.1 binary not found. Set BLENDER_BIN or run: node scripts/ensure-blender-bin.mjs --install"
}

$GoldenOut = $env:AETHERIA_BLENDER_RIGGING_GOLDEN_JSON
if (-not $GoldenOut) {
    $GoldenOut = Join-Path ([System.IO.Path]::GetTempPath()) "aetheria\blender_rigging_golden.json"
}
$env:AETHERIA_BLENDER_RIGGING_GOLDEN_JSON = $GoldenOut

Write-Host "[1/3] Generating live Blender 5.3.1 rigging golden JSON at $GoldenOut..."
& $BlenderBin --background --factory-startup --python-exit-code 1 --python scripts\generate-blender-rigging-golden.py
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/3] Running direct Blender 5.3.1 rigging parity suite (--include-ignored)..."
cargo test -p rigging --no-fail-fast --test blender_rigging_parity -- --include-ignored --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/3] Running all core/rigging unit & oracle integration tests..."
cargo test -p rigging --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Rigging & Skinning Direct Blender 5.3.1 Oracle Suite: PASSED" -ForegroundColor Green
