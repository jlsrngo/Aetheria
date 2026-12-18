$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
Set-Location $RepoRoot

Write-Host "=== Physics & Motion Parity Suite ===" -ForegroundColor Cyan

Write-Host "[1/3] Running Blender physics behavioral parity (RigidBody/Cloth/Hair/Liquid/Smoke/Ocean)..."
cargo test -p motion --no-fail-fast --test blender_physics_parity -- --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/3] Running all core/motion unit & integration tests..."
cargo test -p motion --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[3/3] Running scene-core animation/driver/fcurve parity..."
cargo test -p scene-core --no-fail-fast --test motion_anim_parity -- --nocapture
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Physics & Motion Parity Suite: PASSED" -ForegroundColor Green
