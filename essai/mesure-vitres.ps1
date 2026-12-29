# Cout en ultra du soleil renvoye par les vitres : avant, avec, et version allegee, l'un apres l'autre.
#   powershell -ExecutionPolicy Bypass -File mesure-vitres.ps1 -Etape build     (environ 15 min)
#   powershell -ExecutionPolicy Bypass -File mesure-vitres.ps1 -Etape mesure    (environ 8 min, carte graphique libre)
# Ne supprime rien, ne pousse rien. zz_vitres.rs doit etre a cote de ce script.
param([string]$Etape = "mesure", [string]$Clone = "E:\SimpleEngine-p149",
      [string]$Exes = "E:\Projets\maison-lum\essai\vitres")
$ErrorActionPreference = "Continue"
$ici = Split-Path -Parent $MyInvocation.MyCommand.Path
New-Item -ItemType Directory -Force $Exes | Out-Null
$versions = @(@("avant", "b3861af045cf691d6a922733814dca47721b9434"), @("vitres", "46fd1531ca8d868f0a25c0ddea15afc68c04ff72"), @("allege", "b98e7b4e31fb7c7fcb0cbd2a2abce20fe7141902"))
if ($Etape -eq "build") {
    Set-Location $Clone
    if (git status --porcelain --untracked-files=no) { Write-Output "ARRET : le clone a des fichiers modifies"; exit 1 }
    git fetch origin chore/essai-vitres-cout
    $env:CARGO_INCREMENTAL = "0"; $env:CARGO_PROFILE_RELEASE_DEBUG = "0"
    $env:CARGO_PROFILE_RELEASE_LTO = "off"; $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "16"
    $env:CARGO_TARGET_DIR = "$Clone\target\lot25"
    foreach ($v in $versions) {
        git checkout -q --detach $v[1]
        if ((git rev-parse HEAD).Trim() -ne $v[1]) { Write-Output "ARRET : mauvais commit $($v[0])"; exit 1 }
        Copy-Item "$ici\zz_vitres.rs" "crates\client\examples\zz_vitres.rs"
        cargo build --release -p client --example zz_vitres
        $ok = $LASTEXITCODE -eq 0
        Remove-Item "crates\client\examples\zz_vitres.rs"   # la copie posee par ce script
        if (-not $ok) { Write-Output "ARRET : compilation $($v[0])"; exit 1 }
        Copy-Item "$env:CARGO_TARGET_DIR\release\examples\zz_vitres.exe" "$Exes\$($v[0]).exe" -Force
    }
    exit 0
}
# Premier tour pour rien : le pilote compile les shaders d'un exe neuf (environ 60 s chacun).
foreach ($v in $versions) { & "$Exes\$($v[0]).exe" 2 | Out-Null }
foreach ($i in 1..3) { foreach ($v in $versions) {
    Write-Output "== $($v[0]) $i"
    & "$Exes\$($v[0]).exe" 240 1920 1080 "$Exes\images-$($v[0])" | Tee-Object -Append "$Exes\$($v[0]).txt"
} }
# L'image allegee doit etre la meme que celle d'avant l'allegement.
Get-ChildItem "$Exes\images-vitres" | ForEach-Object {
    $meme = (Get-FileHash $_.FullName).Hash -eq (Get-FileHash "$Exes\images-allege\$($_.Name)").Hash
    Write-Output "IMAGE $($_.Name) identique : $meme"
}
