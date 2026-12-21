# Contrôle de performance (phase 63) : compare la scène de 1000 sprites à la référence
# de cette machine. Première exécution : crée la référence.
# Usage : .\scripts\perf-check.ps1 [-Threshold 25]
param([double]$Threshold = 25)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$ref = "perf/baseline-windows-$env:PROCESSOR_ARCHITECTURE.seperf"
if (Test-Path $ref) {
    cargo run --release -q -p client --example perf_bench -- --check $ref --threshold $Threshold
} else {
    New-Item -ItemType Directory -Force perf | Out-Null
    cargo run --release -q -p client --example perf_bench -- --out $ref
    Write-Host "référence créée : $ref (relancer le script pour comparer)"
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
