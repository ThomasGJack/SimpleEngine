# Phase 212, allegement des caustiques : avant (lot 32 sans la branche) et apres, en alternant.
# Dans un clone sans travail en cours, machine au repos. Environ 35 min, dont 15 a 20 de compilation.
# Buts, RTX 1080p : scene casse avant le choc sans aucune passe "caustiques" ; attente du processeur
# revenue au niveau d'avant ; piscine et verres_soleil pas plus loin de la reference.
# $outils : dossier qui contient zz_passes.rs (copie de ce dossier).
param([string]$branche = "perf/caustiques-peu-visibles", [string]$avant = "69c2d7466",
      [string]$sortie = "E:\se-212-allegement", [string]$outils = $PSScriptRoot)
$ErrorActionPreference = "Continue"
if (git status --porcelain --untracked-files=no) { Write-Output "ARRET : travail en cours dans ce clone"; exit 1 }
if (-not (Test-Path "$outils\zz_passes.rs")) { Write-Output "ARRET : zz_passes.rs absent de $outils"; exit 1 }
New-Item -ItemType Directory -Force $sortie | Out-Null
$env:CARGO_INCREMENTAL = "0"
$env:CARGO_PROFILE_RELEASE_DEBUG = "0"
git fetch origin $branche chore/integration-lot-32
$apres = (git rev-parse "origin/$branche").Trim()
$bancs = "banc_caustiques", "banc_ecart_lumiere", "zz_passes"
foreach ($version in @(@("avant", $avant), @("apres", $apres))) {
  git checkout --detach $version[1]
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : commit $($version[1]) introuvable"; exit 1 }
  # Le meme banc des deux cotes.
  if ($version[0] -eq "avant") { git checkout $apres -- crates/client/examples/banc_caustiques.rs }
  Copy-Item "$outils\zz_passes.rs" crates\client\examples\zz_passes.rs
  cargo build --release -p client --example banc_caustiques --example banc_ecart_lumiere --example zz_passes
  $rate = $LASTEXITCODE -ne 0
  Remove-Item crates\client\examples\zz_passes.rs
  git restore --staged --worktree crates/client/examples/banc_caustiques.rs
  if ($rate) { Write-Output "ARRET : compilation $($version[0])"; exit 1 }
  foreach ($banc in $bancs) { Copy-Item "target\release\examples\$banc.exe" "$sortie\$banc-$($version[0]).exe" }
}
# Un processus neuf par mesure ; le passage 0 compile les shaders et ne compte pas.
foreach ($passage in 0..3) {
  foreach ($version in @("avant", "apres")) {
    Write-Output "== casse $version $passage"
    & "$sortie\zz_passes-$version.exe" --scene casse --quality high,ultra --size 1920x1080 | Tee-Object "$sortie\casse-$version-$passage.txt"
    Write-Output "== cout $version $passage"
    & "$sortie\banc_caustiques-$version.exe" --size 1920x1080 | Tee-Object "$sortie\cout-$version-$passage.txt"
  }
}
$refs = "$sortie\references"
New-Item -ItemType Directory -Force $refs | Out-Null
foreach ($qualite in @("high", "ultra")) {
  foreach ($version in @("avant", "apres")) {
    & "$sortie\banc_ecart_lumiere-$version.exe" --scenes piscine,verres_soleil --quality $qualite --size 1920x1080 --samples 4096 --bounces 32 --frames 60 --settle 60 --start game --references $refs --png "$sortie\$qualite-$version" --json "$sortie\ecart-$qualite-$version.json" | Tee-Object "$sortie\ecart-$qualite-$version.txt"
  }
}
Write-Output "FIN $avant puis $apres"
