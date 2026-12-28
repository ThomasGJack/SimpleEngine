# Phase 212, lot 33 : cout du reflet et de l'ombre des vitres en haute. Environ 15 min, PC au repos.
# Trois versions, une seule compilation : "avant" (2c5e8f2cf) et "apres" (18ca73757 : gain de 0,5 ms)
# sont les programmes deja dans $sortie ; "lot33" est la branche fix/ombre-parois-verre.
# But, RTX 1080p, scene casse en haute : lot33 reste pres d'"apres" (3,08 ms) et sous "avant" (3,58 ms).
param([string]$branche = "fix/ombre-parois-verre", [string]$sortie = "E:\se-212-allegement",
      [string]$outils = $PSScriptRoot)
$ErrorActionPreference = "Continue"
if (git status --porcelain --untracked-files=no) { Write-Output "ARRET : travail en cours dans ce clone"; exit 1 }
foreach ($f in "$outils\zz_passes.rs", "$sortie\zz_passes-avant.exe", "$sortie\zz_passes-apres.exe") {
  if (-not (Test-Path $f)) { Write-Output "ARRET : $f absent"; exit 1 }
}
$env:CARGO_INCREMENTAL = "0"
$env:CARGO_PROFILE_RELEASE_DEBUG = "0"
git fetch origin $branche
git checkout --detach "origin/$branche"
if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : branche introuvable"; exit 1 }
Copy-Item "$outils\zz_passes.rs" crates\client\examples\zz_passes.rs
cargo build --release -p client --example banc_ecart_lumiere --example zz_passes
$rate = $LASTEXITCODE -ne 0
Remove-Item crates\client\examples\zz_passes.rs
if ($rate) { Write-Output "ARRET : compilation"; exit 1 }
foreach ($banc in "banc_ecart_lumiere", "zz_passes") { Copy-Item "target\release\examples\$banc.exe" "$sortie\$banc-lot33.exe" }
# Un processus neuf par mesure ; le passage 0 compile les shaders et ne compte pas.
foreach ($passage in 0..3) {
  foreach ($version in "avant", "apres", "lot33") {
    Write-Output "== casse $version $passage"
    & "$sortie\zz_passes-$version.exe" --scene casse --quality high,ultra --size 1920x1080 | Tee-Object "$sortie\lot33-casse-$version-$passage.txt"
  }
}
foreach ($version in "apres", "lot33") {
  Write-Output "== ecart $version"
  & "$sortie\banc_ecart_lumiere-$version.exe" --scenes verre,verres_soleil --quality high --size 1920x1080 --samples 4096 --bounces 32 --frames 60 --settle 60 --start game --references "$sortie\references" --json "$sortie\lot33-ecart-$version.json" | Tee-Object "$sortie\lot33-ecart-$version.txt"
}
Write-Output "FIN $(git rev-parse HEAD)"
