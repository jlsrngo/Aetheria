param(
    [switch]$NoRun
)
$ErrorActionPreference = 'Stop'

Write-Output "[ui-fast] Running aetheria-ui tests (no-engine)..."
cargo test -p aetheria-ui --no-default-features --features no-engine
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

if (-not $NoRun) {
    Write-Output "[ui-fast] Launching aetheria-ui (no-engine)..."
    cargo run -p aetheria-ui --no-default-features --features no-engine --bin aetheria-ui
    exit $LASTEXITCODE
}
