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

$GoldenOut = if ($env:AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON) {
    $env:AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON
} else {
    Join-Path $env:TEMP "aetheria\blender_physics_golden.json"
}
$env:AETHERIA_BLENDER_PHYSICS_GOLDEN_JSON = $GoldenOut
$env:BLENDER_BIN = $BlenderBin

Write-Host "=== Physics & Motion 1:1 Oracle vs Blender 5.3.1 ===" -ForegroundColor Cyan
& $BlenderBin --version

Write-Host "[1/4] Generating live Blender 5.3.1 Physics golden JSON at $GoldenOut..."
& $BlenderBin --background --factory-startup --python-exit-code 1 `
    --python (Join-Path $RepoRoot "scripts\generate-blender-physics-golden.py")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/4] Running motion::blender_physics_parity against Blender golden JSON (including ignored tests)..."
cargo test -p motion --no-fail-fast --test blender_physics_parity -- --include-ignored --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/4] Running all core/motion unit & integration tests..."
cargo test -p motion --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[4/4] Running scene-core animation/driver/fcurve parity..."
cargo test -p scene-core --no-fail-fast --test motion_anim_parity -- --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Physics & Motion 1:1 Oracle: PASSED" -ForegroundColor Green
