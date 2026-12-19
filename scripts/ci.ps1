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
Step "cargo test"               { cargo test --workspace }
Write-Host "CI locale OK" -ForegroundColor Green
