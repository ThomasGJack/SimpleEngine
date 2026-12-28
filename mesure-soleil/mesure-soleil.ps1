# Lumière ultra sous un soleil qui avance : scène « casse » avant et après la correction.
# Usage, dans le clone E:\SimpleEngine-p149 :
#   powershell -File mesure-soleil.ps1 -Etape build     (compile les deux exe, environ 10 min chacun au plus)
#   powershell -File mesure-soleil.ps1 -Etape mesure    (environ 3 min, carte graphique libre)
# Ne supprime rien, ne pousse rien. zz_passes.rs doit être à côté de ce script.
param([string]$Etape = "mesure", [string]$Clone = "E:\SimpleEngine-p149",
      [string]$Exes = "E:\Projets\maison-lum\essai\soleil",
      [string]$Avant = "71f66a477", [string]$Apres = "f5fe9e5cc7d01b86a6a756cb05bc338f757e08c4")
$ErrorActionPreference = "Continue"
$ici = Split-Path -Parent $MyInvocation.MyCommand.Path
New-Item -ItemType Directory -Force $Exes | Out-Null
if ($Etape -eq "build") {
    Set-Location $Clone
    if (git status --porcelain --untracked-files=no) { Write-Output "ARRET : le clone a des fichiers modifies"; exit 1 }
    git fetch origin fix/ultra-soleil-qui-avance
    $env:CARGO_INCREMENTAL = "0"; $env:CARGO_PROFILE_RELEASE_DEBUG = "0"
    $env:CARGO_PROFILE_RELEASE_LTO = "off"; $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16"
    $env:CARGO_TARGET_DIR = "$Clone\target\lot25"
    foreach ($v in @(@("avant", $Avant), @("apres", $Apres))) {
        git checkout -q --detach $v[1]
        Copy-Item "$ici\zz_passes.rs" "crates\client\examples\zz_passes.rs"
        cargo build --release -p client --example zz_passes
        if ($LASTEXITCODE -ne 0) { Write-Output "ARRET : compilation $($v[0])"; exit 1 }
        Copy-Item "$env:CARGO_TARGET_DIR\release\examples\zz_passes.exe" "$Exes\$($v[0]).exe" -Force
    }
    Remove-Item "crates\client\examples\zz_passes.rs"   # la copie posée par ce script
    exit 0
}
# Premier tour pour rien : le pilote compile les shaders d'un exe neuf (environ 60 s).
foreach ($v in "avant", "apres") { & "$Exes\$v.exe" --scene casse --quality ultra | Out-Null }
foreach ($i in 1..4) { foreach ($v in "avant", "apres") {
    Write-Output "== $v $i"
    & "$Exes\$v.exe" --scene casse --quality ultra | Select-String "PASSE|avant :|chute :|repos :"
} }
