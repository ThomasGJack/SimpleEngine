# Build de distribution Windows (phase 16) : runtime release sans éditeur ni MCP, data.sepak,
# steam_api64.dll et scripts steamcmd, puis vérification que l'exe se lance sans Rust.
# Usage : .\scripts\build-release.ps1 [-Project demo.seproj] [-Out dist\SimpleDemo] [-NoSteam]
param(
    [string]$Project = "demo.seproj",
    [string]$Out = "",
    [switch]$NoSteam
)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

$sebuildArgs = @($Project, "--target", "x86_64-pc-windows-msvc")
if ($Out -ne "") { $sebuildArgs += @("--out", $Out) }
if (-not $NoSteam) { $sebuildArgs += "--steam" }

& (Join-Path $PSScriptRoot "dxc.ps1")
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : DXC" -ForegroundColor Red; exit $LASTEXITCODE }

Write-Host "==> sebuild $($sebuildArgs -join ' ')"
cargo run --release -p se_build --bin sebuild -- @sebuildArgs
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : sebuild" -ForegroundColor Red; exit $LASTEXITCODE }

# Dossier produit : lu dans le rapport (ligne « jeu : … »).
if ($Out -eq "") {
    $exeName = (Select-String -Path $Project -Pattern '^executable\s*=\s*"(.+)"').Matches.Groups[1].Value
    if (-not $exeName) { Write-Host "Indiquer -Out (pas de champ executable dans $Project)"; exit 1 }
    $Out = Join-Path "dist" $exeName
}
$game = Join-Path $Out "game"
$exe = Get-ChildItem $game -Filter *.exe | Select-Object -First 1

& (Join-Path $PSScriptRoot "check-dist.ps1") -Exe $exe.FullName
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Build prêt : $game (à envoyer avec $Out\steam\upload.ps1)" -ForegroundColor Green
