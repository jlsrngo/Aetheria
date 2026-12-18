$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
Set-Location $RepoRoot

Write-Host "=== Rendering (CPU & GPU) Oracle Suite ===" -ForegroundColor Cyan

Write-Host "[1/2] Running core/render-cpu unit & radiometry_and_oracle tests..."
cargo test -p render-cpu --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "[2/2] Running core/render-gpu unit & integration tests..."
cargo test -p render-gpu --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Rendering (CPU & GPU) Oracle Suite: PASSED" -ForegroundColor Green
