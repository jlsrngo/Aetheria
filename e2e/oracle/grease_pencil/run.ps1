param(
    [switch]$SkipBlenderRender,
    [switch]$SkipUnitTests
)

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

Write-Host "=== Grease Pencil 1:1 Oracle vs Blender 5.3.1 ===" -ForegroundColor Cyan
& $BlenderBin --version

if ($SkipBlenderRender) {
    $env:AETHERIA_GP_SKIP_RENDER = "1"
    Write-Host "[1/4] Regenerating 57 GP numeric JSON fixtures (reusing committed EEVEE PNGs)..."
} else {
    Remove-Item Env:AETHERIA_GP_SKIP_RENDER -ErrorAction SilentlyContinue
    Write-Host "[1/4] Generating & rendering 57 GP scenes live in Blender 5.3.1..."
}

& $BlenderBin --background --factory-startup --gpu-backend opengl --python-exit-code 1 `
    --python (Join-Path $RepoRoot "benchmarks\gp_parity\generate_blender_gp_fixtures.py") `
    -- --out (Join-Path $RepoRoot "benchmarks\gp_parity\golden")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/4] Running direct Blender 5.3.1 GP parity suite (geometry + pixel SSIM/CIEDE2000)..."
cargo test -p scene-core --test gp_blender_parity -- --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/4] Running GP M0 parity harness..."
cargo test -p scene-core --test gp_parity_harness -- --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if (-not $SkipUnitTests) {
    Write-Host "[4/4] Running geometry & scene-core Grease Pencil unit tests..."
    cargo test -p geometry --lib grease_pencil -- --nocapture
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo test -p scene-core --lib grease_pencil -- --nocapture
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host "Grease Pencil 1:1 Oracle: PASSED" -ForegroundColor Green
