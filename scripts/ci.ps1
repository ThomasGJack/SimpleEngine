# CI locale SimpleEngine (Windows / PowerShell) : format, lint, build, tests.
# Usage : .\scripts\ci.ps1
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

function Step([string]$Title, [scriptblock]$Cmd) {
    Write-Host "==> $Title"
    & $Cmd
    if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : $Title" -ForegroundColor Red; exit $LASTEXITCODE }
}

Step "cargo fmt --check"        { cargo fmt --all -- --check }
Step "cargo clippy -D warnings" { cargo clippy --workspace --all-targets -- -D warnings }
Step "cargo build"              { cargo build --workspace }
# Phase 103 : cargo-nextest lance tous les tests de tous les binaires en parallèle
# (`cargo install cargo-nextest --locked`) ; sinon repli sur `cargo test`.
cargo nextest --version *> $null
if ($LASTEXITCODE -eq 0) {
    Step "cargo nextest run"    { cargo nextest run --workspace }
    Step "cargo test --doc"     { cargo test --workspace --doc }
} else {
    Step "cargo test (installer cargo-nextest pour aller plus vite)" { cargo test --workspace }
}
Write-Host "CI locale OK" -ForegroundColor Green
