# Phase 184 : retour sous le budget quand la charge double d'un coup (PC-THOMAS au repos).
# D'abord ce que la carte gagne a chaque palier de qualite, sans fenetre, puis la charge doublee.
# Deux versions du moteur, le meme banc, passages alternes : avant et apres le changement de la
# qualite automatique. Ouvre une fenetre, a laisser visible.
# Usage :  powershell -File scripts\compare-charge-doublee.ps1 [-Tours 3] [-Fois 6] [-Compiler]
# Le script cree ses clones manquants sous E:\se-184-image et ne supprime rien.
param([string]$Racine = "E:\se-184-image", [string]$Branche = "perf/choix-du-palier",
      [string]$Avant = "e170c2e64", [int]$Tours = 3, [int]$Fois = 6, [int]$Secondes = 4, [switch]$Compiler)
$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
New-Item -ItemType Directory -Force $Racine | Out-Null
$journal = "$Racine\charge-doublee.txt"
"$(Get-Date)" | Tee-Object $journal -Append
$env:CARGO_INCREMENTAL = "0"
$banc = "crates/client/examples/banc_scene.rs"
$source = "$Racine\source"
if (-not (Test-Path $source)) { git clone https://github.com/ThomasGJack/SimpleEngine.git $source }
git -C $source fetch origin $Branche
$apres = git -C $source rev-parse "origin/$Branche"
if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : branche introuvable"; exit 1 }
$versions = [ordered]@{ "sans" = $Avant; "avec" = $apres }
foreach ($nom in $versions.Keys) {
  $ici = "$Racine\$nom"
  if (-not (Test-Path $ici)) {
    git -C $source worktree add --detach $ici $versions[$nom]
    if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : version $nom"; exit 1 }
  }
  Push-Location $ici
  # Seul le banc, recopie par ce script, est modifie dans ces clones.
  $autres = git status --porcelain | Where-Object { $_ -notlike "*$banc" }
  if ($autres) { Write-Output "ARRET : fichiers modifies dans $ici : $autres"; exit 1 }
  git checkout --force --detach $versions[$nom]
  if ($nom -eq "sans") { git checkout $apres -- $banc }
  $pret = $LASTEXITCODE
  cargo build --release -p client --example banc_scene
  $ok = $LASTEXITCODE
  Pop-Location
  if ($pret -ne 0 -or $ok -ne 0) { Write-Output "ARRET : compilation de $nom"; exit 1 }
}
if ($Compiler) { Write-Output "PRET : les deux versions sont compilees"; exit 0 }
foreach ($nom in $versions.Keys) {
  "--- paliers, $nom ($($versions[$nom]))" | Tee-Object $journal -Append
  Push-Location "$Racine\$nom"
  & ".\target\release\examples\banc_scene.exe" --mode levels --seconds $Secondes 2>&1 | ForEach-Object { "$_" } | Tee-Object $journal -Append
  Pop-Location
}
foreach ($tour in 1..$Tours) {
  $ordre = @($versions.Keys)
  if ($tour % 2 -eq 0) { [array]::Reverse($ordre) }
  foreach ($nom in $ordre) {
    "--- tour $tour, $nom ($($versions[$nom]))" | Tee-Object $journal -Append
    Push-Location "$Racine\$nom"
    & ".\target\release\examples\banc_scene.exe" --mode surge --repeat $Fois --seconds $Secondes 2>&1 | ForEach-Object { "$_" } | Tee-Object $journal -Append
    Pop-Location
  }
}
