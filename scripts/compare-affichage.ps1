# Phase 184 : d'ou viennent les images isolees tres longues, du moteur ou de l'affichage (PC-THOMAS au
# repos) ? La meme scene, sans budget ni double, avec chaque facon de montrer les images. Ouvre une
# fenetre, a laisser visible. Environ 5 minutes sans la compilation.
# Usage :  powershell -File scripts\compare-affichage.ps1 [-Tours 2] [-Secondes 15] [-Compiler]
# Le script travaille dans le clone E:\se-184-image\avec et ne supprime rien.
param([string]$Racine = "E:\se-184-image", [string]$Branche = "perf/paliers-rayons",
      [int]$Tours = 2, [int]$Secondes = 15, [switch]$Compiler)
$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$ici = "$Racine\avec"
if (-not (Test-Path $ici)) { Write-Output "ARRET : $ici introuvable, lancer d'abord compare-charge-doublee.ps1 -Compiler"; exit 1 }
$env:CARGO_INCREMENTAL = "0"
Push-Location $ici
if ($Compiler) {
  $autres = git status --porcelain
  if ($autres) { Write-Output "ARRET : fichiers modifies dans $ici : $autres"; Pop-Location; exit 1 }
  git fetch origin $Branche
  git checkout --detach "origin/$Branche"
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : branche introuvable"; Pop-Location; exit 1 }
  cargo build --release -p client --example banc_scene
  $ok = $LASTEXITCODE
  Pop-Location
  if ($ok -ne 0) { Write-Output "ARRET : compilation"; exit 1 }
  Write-Output "PRET : version compilee"
  exit 0
}
$journal = "$Racine\affichage.txt"
"$(Get-Date) $(git rev-parse HEAD)" | Tee-Object $journal -Append
$essais = @(@("immediate", 2), @("immediate", 3), @("fast", 2), @("fast", 3), @("vsync", 2))
foreach ($tour in 1..$Tours) {
  foreach ($e in $essais) {
    "--- tour $tour, $($e[0]), $($e[1]) images en attente" | Tee-Object $journal -Append
    & ".\target\release\examples\banc_scene.exe" --mode image --seconds $Secondes --present $e[0] --latency $e[1] 2>&1 | ForEach-Object { "$_" } | Tee-Object $journal -Append
  }
}
Pop-Location
