# Lot 34 : cout du reflet des vitres en haute, avant et apres l'allegement. PC au repos, environ 25 min
# dont 15 a 20 de compilation. N'ecrit que dans son clone et $sortie.
param([string]$avant = "454d3d1d8", [string]$branche = "perf/reflet-vitres-leger",
      [string]$sortie = "E:\se-212-vitres", [string]$scenes = $PSScriptRoot)
$ErrorActionPreference = "Continue"
if (git status --porcelain --untracked-files=no) { Write-Output "ARRET : travail en cours dans ce clone"; exit 1 }
$rues = "rue_vitrines", "devant_vitrine", "rue_sans_vitre"
foreach ($r in $rues) { if (-not (Test-Path "$scenes\$r.sescene")) { Write-Output "ARRET : $r.sescene absent"; exit 1 } }
New-Item -ItemType Directory -Force $sortie | Out-Null
$env:CARGO_INCREMENTAL = "0"; $env:CARGO_PROFILE_RELEASE_DEBUG = "0"
$env:CARGO_PROFILE_RELEASE_LTO = "off"; $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16"
git fetch origin $branche chore/integration-lot-34
$versions = [ordered]@{ avant = $avant; apres = (git rev-parse "origin/$branche").Trim() }
foreach ($nom in $versions.Keys) {
  git checkout -q --detach $versions[$nom]
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : commit $nom introuvable"; exit 1 }
  cargo build --release -p client --example banc_ecart_lumiere --example banc_pluie
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : compilation $nom"; exit 1 }
  foreach ($b in "banc_ecart_lumiere", "banc_pluie") { Copy-Item "target\release\examples\$b.exe" "$sortie\$b-$nom.exe" -Force }
}
# Le passage 0 compile les shaders et ne compte pas. Plein soleil : lire la passe "scene".
$liste = ($rues | ForEach-Object { "$scenes\$_.sescene" }) -join ","
foreach ($passage in 0..4) {
  foreach ($nom in "avant", "apres") {
    Write-Output "== soleil $nom $passage"
    & "$sortie\banc_ecart_lumiere-$nom.exe" --scenes $liste --quality high --size 1920x1080 --samples 1 --bounces 2 --frames 120 --settle 60 --start game --png "$sortie\images-$nom" | Tee-Object "$sortie\soleil-$nom-$passage.txt"
  }
}
foreach ($passage in 1, 2) {
  foreach ($nom in "avant", "apres") {
    Write-Output "== ciel gris $nom $passage"
    & "$sortie\banc_pluie-$nom.exe" --rounds 1 | Tee-Object "$sortie\gris-$nom-$passage.txt"
  }
}
Write-Output "FIN $($versions.avant) puis $($versions.apres)"
