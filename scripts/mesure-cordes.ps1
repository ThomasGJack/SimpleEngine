# Vitesse des cordes et du pont suspendu (phase 205), comparée à ses objectifs. Sans carte graphique.
# Usage : .\scripts\mesure-cordes.ps1 [-Fois 5] [-Journal target\cordes.txt]
param([int]$Fois = 5, [string]$Journal = "target\cordes.txt")
$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Set-Location (Join-Path $PSScriptRoot "..")
cargo build --release -p se_rope --example banc_cordes
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$processeur = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
"$processeur, commit $(git rev-parse --short HEAD)" | Tee-Object $Journal
# Le nombre de fils habituel d'abord, puis un seul : l'écart dit ce que le partage rapporte.
foreach ($i in 1..$Fois) {
    "--- passage $i" | Tee-Object $Journal -Append
    cargo run --release -q -p se_rope --example banc_cordes | Tee-Object $Journal -Append
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
"--- un seul fil" | Tee-Object $Journal -Append
cargo run --release -q -p se_rope --example banc_cordes -- 1 | Tee-Object $Journal -Append
exit $LASTEXITCODE
