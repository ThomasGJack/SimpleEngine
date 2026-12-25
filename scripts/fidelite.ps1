# Tableau de fidélité (phase 192) : le moteur comparé à toutes ses références.
# Usage : .\scripts\fidelite.ps1            mode court, tous les jours
#         .\scripts\fidelite.ps1 --full --page docs/fidelite.md     avant une version
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
cargo run --release -q -p client --example fidelite -- @args
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
