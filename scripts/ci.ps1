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
Step "cible wasm32"            { rustup target add wasm32-unknown-unknown }
Step "cargo clippy, navigateur" { cargo clippy -p se_web --target wasm32-unknown-unknown -- -D warnings }
Step "cargo check, jeu distribué" { cargo check -p client --no-default-features }
Step "cargo build"              { cargo build --workspace }
# Les tests écrivent des centaines de dossiers : ils vont dans un dossier à part, effacé à la
# fin, au lieu de remplir le dossier temporaire de Windows.
$testTemp = Join-Path ([System.IO.Path]::GetTempPath()) ("se-ci-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $testTemp | Out-Null
$oldTmp, $oldTemp = $env:TMP, $env:TEMP
$env:TMP = $testTemp
$env:TEMP = $testTemp
try {
    # Phase 103 : cargo-nextest lance tous les tests de tous les binaires en parallèle
    # (`cargo install cargo-nextest --locked`) ; sinon repli sur `cargo test`.
    cargo nextest --version *> $null
    if ($LASTEXITCODE -eq 0) {
        # Deux passages, comme scripts/ci-essais.sh : les tests chronométrés en dernier, seuls.
        $filtre = (Select-String -Path .config/nextest.toml -Pattern "^default-filter = '(.*)'").Matches[0].Groups[1].Value
        Step "tests, sauf les chronométrés" { cargo nextest run --workspace --profile ci -E "not ($filtre)" }
        Step "tests chronométrés (machine au calme)" { cargo nextest run --workspace --profile ci-calme }
        Step "cargo test --doc"     { cargo test --workspace --doc }
    } else {
        Step "cargo test (installer cargo-nextest pour aller plus vite)" { cargo test --workspace }
    }
} finally {
    $env:TMP, $env:TEMP = $oldTmp, $oldTemp
    Remove-Item -LiteralPath $testTemp -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host "CI locale OK" -ForegroundColor Green
