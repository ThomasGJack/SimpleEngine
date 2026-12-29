# Phase 184 : pourquoi l'image de la scene complete est plus longue que la veille (PC-THOMAS au repos).
# Trois versions, le meme banc, passages alternes : la veille, la veille avec le seul correctif des
# rayons, la version actuelle. Ouvre une fenetre, a laisser visible.
# Usage :  powershell -File scripts\compare-image-scene.ps1 [-Tours 4]
#          -Compiler : compile sans mesurer, pour preparer les trois executables.
# Le script cree ses clones manquants sous E:\se-184-image et ne supprime rien.
param([string]$Racine = "E:\se-184-image", [string]$Branche = "fix/image-plus-longue-scene",
      [string]$Veille = "778b4e79e", [string]$Correctif = "c712582a3", [int]$Tours = 4,
      [int]$Secondes = 5, [switch]$Compiler)
$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
New-Item -ItemType Directory -Force $Racine | Out-Null
$journal = "$Racine\image.txt"
"$(Get-Date)" | Tee-Object $journal -Append
$env:CARGO_INCREMENTAL = "0"
$banc = "crates/client/examples/banc_scene.rs"
$rayons = "crates/render/src/three/raytrace/mod.rs"
$source = "$Racine\source"
if (-not (Test-Path $source)) { git clone https://github.com/ThomasGJack/SimpleEngine.git $source }
git -C $source fetch origin $Branche
$actuelle = git -C $source rev-parse "origin/$Branche"
if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : branche introuvable"; exit 1 }
$versions = [ordered]@{ "veille" = $Veille; "rayons" = $Veille; "actuelle" = $actuelle }
foreach ($nom in $versions.Keys) {
  $ici = "$Racine\$nom"
  if (-not (Test-Path $ici)) { git -C $source worktree add --detach $ici $versions[$nom] }
  if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : version $nom"; exit 1 }
  Push-Location $ici
  # Seuls ces deux fichiers sont repris : le banc partout, le correctif des rayons pour "rayons".
  if ($nom -eq "actuelle") { git checkout --detach $actuelle } else { git checkout $actuelle -- $banc }
  if ($nom -eq "rayons") { git checkout $Correctif -- $rayons }
  cargo build --release -p client --example banc_scene
  $ok = $LASTEXITCODE
  Pop-Location
  if ($ok -ne 0) { Write-Output "ARRET : compilation de $nom"; exit 1 }
}
if ($Compiler) { Write-Output "PRET : les trois versions sont compilees"; exit 0 }
$debut = Get-Date
foreach ($tour in 1..$Tours) {
  # L'ordre s'inverse un tour sur deux : une carte qui chauffe ne penalise pas toujours la meme.
  $ordre = @($versions.Keys)
  if ($tour % 2 -eq 0) { [array]::Reverse($ordre) }
  foreach ($nom in $ordre) {
    "--- tour $tour, $nom" | Tee-Object $journal -Append
    Push-Location "$Racine\$nom"
    & ".\target\release\examples\banc_scene.exe" --mode image --seconds $Secondes 2>&1 | ForEach-Object { "$_" } | Tee-Object $journal -Append
    Pop-Location
  }
}
"mesure : {0:N0} s" -f ((Get-Date) - $debut).TotalSeconds | Tee-Object $journal -Append
