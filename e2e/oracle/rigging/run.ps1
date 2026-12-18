$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
Set-Location $RepoRoot

Write-Host "=== Rigging & Skinning Oracle Suite ===" -ForegroundColor Cyan

Write-Host "[1/1] Running all core/rigging unit & oracle integration tests..."
cargo test -p rigging --no-fail-fast
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Rigging & Skinning Oracle Suite: PASSED" -ForegroundColor Green
