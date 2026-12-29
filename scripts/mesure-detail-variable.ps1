# Phase 184 : detail variable, mesures sur PC-THOMAS (machine au repos, rien d'autre en cours).
# Usage :  powershell -File scripts\mesure-detail-variable.ps1        (la scene entiere d'abord, puis le reste)
#          powershell -File scripts\mesure-detail-variable.ps1 -Parties scene     (seulement la scene)
# Le script cree son clone E:\se-184 s'il manque et ne supprime rien.
# $ancien : version d'avant la phase, pour le cout divise par trois des corps mous.
param([string]$Clone = "E:\se-184", [string]$Branche = "phase-184-scene-complete",
      [string]$ancien = "55c3e090", [string]$Parties = "scene,ville,socle,mous",
      [string]$Sortie = "E:\se-184-mesures")
$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$faire = $Parties.Split(",")
if (-not (Test-Path $Clone)) { git clone https://github.com/ThomasGJack/SimpleEngine.git $Clone }
Set-Location $Clone
if (git status --porcelain --untracked-files=no) { Write-Output "ARRET : le clone a des fichiers modifies"; exit 1 }
git fetch origin $Branche
git checkout --detach "origin/$Branche"
if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : branche introuvable"; exit 1 }
New-Item -ItemType Directory -Force $Sortie | Out-Null
$journal = "$Sortie\mesures-184.txt"
"commit $(git rev-parse --short HEAD), $(Get-Date)" | Tee-Object $journal
$env:CARGO_INCREMENTAL = "0"
$b = "$Clone\target\release\examples"
$debut = Get-Date
if (($faire -contains "scene") -or ($faire -contains "fils")) {
  cargo build --release -p client --example banc_scene
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : compilation de la scene"; exit 1 }
}
if ($faire -contains "ville") {
  cargo build --release -p client --example banc_ville
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : compilation de la ville"; exit 1 }
}
if ($faire -contains "socle") {
  cargo build --release -p se_detail --example banc_socle
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : compilation du socle"; exit 1 }
}
if ($faire -contains "mous") {
  cargo build --release -p se_destruction --example banc_corps_mous
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : compilation des corps mous"; exit 1 }
  $avant = "$Clone\target\avant"
  if (-not (Test-Path $avant)) { git worktree add --detach $avant $ancien }
  New-Item -ItemType Directory -Force "$avant\crates\destruction\examples" | Out-Null
  # Le meme banc, sans ce que l'ancienne version n'a pas : les reglages et la limite de temps.
  $texte = [IO.File]::ReadAllText("$Clone\crates\destruction\examples\banc_corps_mous.rs").Replace("`r`n", "`n")
  $texte = $texte -replace '(?s)    e\.world\.spawn\(se_detail::DetailSettings \{\n        everything,.*?\n    \}\);\n', "    let _ = everything;`n"
  $texte = $texte -replace '(?s)/// La charge double d.un coup.*?\n\}\n', ''
  $texte = $texte -replace '(?s)    if let Some\(bodies\) = value\("--double"\).*?\n    \}\n', ''
  [IO.File]::WriteAllText("$avant\crates\destruction\examples\banc_corps_mous_ancien.rs", $texte)
  Push-Location $avant
  cargo build --release -p se_destruction --example banc_corps_mous_ancien
  $ok = $LASTEXITCODE
  Pop-Location
  if ($ok -ne 0) { Write-Output "ARRET : compilation de l'ancienne version"; exit 1 }
}
"compilation : {0:N0} s" -f ((Get-Date) - $debut).TotalSeconds | Tee-Object $journal -Append
$debut = Get-Date
if ($faire -contains "scene") {
  # Le processeur seul : un tick de toute la scene, puis chaque systeme.
  & "$b\banc_scene.exe" --mode tick --quality high --seconds 8 | Tee-Object $journal -Append
  # Personnages, voitures, liquides, tissus, feu et objets mous, 1080p haute.
  foreach ($essai in 1..3) {
    & "$b\banc_scene.exe" --mode cost --seconds 8 | Tee-Object $journal -Append
  }
  # Le meme avec 8,3 ms par image a tenir : ce que le partage allege.
  & "$b\banc_scene.exe" --mode cost --seconds 8 --budget 8.3 --png "$Sortie\cout" | Tee-Object $journal -Append
  & "$b\banc_scene.exe" --mode double --seconds 5 | Tee-Object $journal -Append
  & "$b\banc_scene.exe" --mode double --seconds 5 --budget 8.3 | Tee-Object $journal -Append
  # La charge double d'un coup : retour sous le budget en moins de 0,25 s. Ouvre une fenetre, a laisser visible.
  & "$b\banc_scene.exe" --mode surge --seconds 4 | Tee-Object $journal -Append
  & "$b\banc_scene.exe" --mode camera --seconds 30 --size 640x360 --png "$Sortie\camera" | Tee-Object $journal -Append
}
if ($faire -contains "fils") {
  # Liquides sur les fils du jeu (0) ou sur les leurs : tick, puis charge doublee en fenetre.
  foreach ($essai in 1..2) {
    foreach ($n in 0, 4, 8) {
      "liquides sur $n fils a part" | Tee-Object $journal -Append
      & "$b\banc_scene.exe" --mode tick --quality high --seconds 5 --beside $n | Tee-Object $journal -Append
      & "$b\banc_scene.exe" --mode surge --seconds 4 --beside $n | Tee-Object $journal -Append
    }
  }
}
if ($faire -contains "ville") {
  # Foule, voitures, pluie et incendies doubles tour a tour, sans marge puis a 60 images/s.
  & "$b\banc_ville.exe" --seconds 5 --png "$Sortie\ville" | Tee-Object $journal -Append
  & "$b\banc_ville.exe" --seconds 5 --budget 16.6 | Tee-Object $journal -Append
}
if ($faire -contains "socle") {
  & "$b\banc_socle.exe" | Tee-Object $journal -Append
}
if ($faire -contains "mous") {
  $a = "$avant\target\release\examples\banc_corps_mous_ancien.exe"
  foreach ($fils in 1, 0) {
    $env:FILS = $fils
    foreach ($s in "balle", "balle_fine", "bloc", "semis", "tas") {
      foreach ($essai in 1..2) {
        "FILS=$fils avant : $(& $a --seconds 10 --scene $s --only-variable)" | Tee-Object $journal -Append
        "FILS=$fils apres : $(& "$b\banc_corps_mous.exe" --seconds 10 --scene $s --only-variable)" | Tee-Object $journal -Append
      }
    }
  }
  Remove-Item Env:FILS
  foreach ($ms in 1000, 4, 3, 2) {
    & "$b\banc_corps_mous.exe" --double 16 --ms $ms | Tee-Object $journal -Append
  }
}
"mesure : {0:N0} s" -f ((Get-Date) - $debut).TotalSeconds | Tee-Object $journal -Append
