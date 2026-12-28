# Bilan de coût des liquides (phase 185) sur le PC fixe : miel et eau, cinq liquides, vingt liquides
# posés et la cascade en 1080p, chaque scène sans puis avec ses liquides.
#
#   .\scripts\mesure-liquides.ps1
#
# Compile dans une copie à part (-Dossier) et n'écrit que là. Compter 10 min de compilation la
# première fois, puis 6 min de mesure et d'images. Le tableau est à la fin de SE-185-bilan-<commit>.txt, à côté
# du dossier.
param(
    [string]$Branche = "phase-185-mesures-pc",
    [string]$Depot = "https://github.com/ThomasGJack/SimpleEngine.git",
    [string]$Dossier = "E:\SE-185",
    [string]$Cible = "E:\SE-185-target",
    [int]$Passages = 3,
    # Mesure même si d'autres programmes occupent la machine.
    [switch]$Force
)
$ErrorActionPreference = "Stop"

function Verifier([string]$Quoi) {
    if ($LASTEXITCODE -ne 0) { throw "$Quoi a échoué (code $LASTEXITCODE)" }
}

$occupe = @(Get-Process -Name cargo, rustc, client, editor, blender -ErrorAction SilentlyContinue)
if ($occupe.Count -gt 0 -and -not $Force) {
    throw "Machine occupée par : $(($occupe.Name | Sort-Object -Unique) -join ', '). Attendre, ou -Force."
}

if (-not (Test-Path (Join-Path $Dossier ".git"))) {
    git clone --branch $Branche $Depot $Dossier
    Verifier "git clone"
}
Set-Location $Dossier
if (git status --porcelain --untracked-files=no) { throw "$Dossier contient des changements : rien n'est touché." }
git fetch origin $Branche
Verifier "git fetch"
git checkout --detach FETCH_HEAD
Verifier "git checkout"
$commit = git rev-parse --short=9 HEAD

$env:CARGO_TARGET_DIR = $Cible
# Sans informations de débogage : le disque s'est déjà rempli une fois.
$env:CARGO_PROFILE_RELEASE_DEBUG = "0"
$debut = Get-Date
cargo build --release -p client --example banc_ecoulement
Verifier "La compilation"
Write-Host ("Compilé en {0:N0} s" -f ((Get-Date) - $debut).TotalSeconds)

$banc = Join-Path $Cible "release\examples\banc_ecoulement.exe"
$sortie = Join-Path $Dossier "..\SE-185-bilan-$commit.txt"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
# Un simple avertissement du banc ne doit pas arrêter le bilan.
$ErrorActionPreference = "Continue"
& $banc --check $Passages 2>&1 | Tee-Object -FilePath $sortie
Verifier "La mesure"
# Les mêmes images avec le calcul allégé puis tout calculé, pour les comparer côte à côte.
foreach ($scene in "becs", "cascade") {
    & $banc --scene $scene --quality high --size 1920x1080 --seconds 4 --png "$sortie-$scene"
    Verifier "Les images"
    & $banc --scene $scene --quality high --size 1920x1080 --seconds 4 --cells 60000 --exact yes --png "$sortie-$scene-complet"
    Verifier "Les images du calcul complet"
}
Write-Host "Bilan écrit dans $sortie"
