# Fabrique l'installeur SimpleEngine pour Windows (SimpleEngine Setup, made by SimpleGames).
# Compile éditeur, client, serveur et installeur en release (CRT statique : aucun
# « Visual C++ Redistributable » à installer), assemble le dossier de distribution puis
# colle la charge utile au bout de l'installeur.
# Usage : .\scripts\package-installer.ps1 [-Version 0.1.0] [-Out dist]
param(
    [string]$Version = "",
    [string]$Out = "dist"
)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
# Un « \ » final (ajouté par l'autocomplétion) casserait les guillemets passés à --out.
$Out = $Out.TrimEnd([char]0x5C, [char]0x2F)

if ($Version -eq "") {
    $Version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
}
$target = "windows-x64"
Write-Host "==> SimpleEngine $Version ($target)"

& (Join-Path $PSScriptRoot "dxc.ps1")
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : DXC" -ForegroundColor Red; exit $LASTEXITCODE }

$env:RUSTFLAGS = "-C target-feature=+crt-static"
# « sebuild --cargo » : cargo, sans les chemins personnels de cette machine dans les binaires.
cargo build --release --locked -p se_build --bin sebuild
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : cargo build (sebuild)" -ForegroundColor Red; exit $LASTEXITCODE }
Copy-Item -Force "target\release\sebuild.exe" "target\sebuild-paquet.exe"
$sebuild = "target\sebuild-paquet.exe"
& $sebuild --cargo build --release --locked -p editor -p client -p server
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : cargo build" -ForegroundColor Red; exit $LASTEXITCODE }
# A part : l'installeur ne doit pas recevoir le modele « Jeu de voiture » (et le moteur avec).
& $sebuild --cargo build --release --locked -p installer
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : cargo build" -ForegroundColor Red; exit $LASTEXITCODE }
# Runtime des jeux : le bouton « Build » de l'éditeur installé le copie, sans Rust.
& $sebuild --cargo build --profile dist --locked -p client --no-default-features
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : cargo build (runtime)" -ForegroundColor Red; exit $LASTEXITCODE }
# Serveur compile d'apres de vraies parties (scripts/serveur-guide.sh), s'il a ete fabrique avant.
if (Test-Path "target\serveur-guide\server.exe") {
    Copy-Item -Force "target\serveur-guide\server.exe" "target\release\server.exe"
} else {
    Write-Host "attention : target\serveur-guide absent, serveur compile sans profil" -ForegroundColor Yellow
}
& $sebuild --check target\release\editor.exe target\release\client.exe target\release\server.exe target\release\simpleengine-setup.exe target\dist\client.exe
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : chemins personnels dans un exécutable" -ForegroundColor Red; exit $LASTEXITCODE }

$stage = Join-Path $Out "SimpleEngine-$Version-$target"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path (Join-Path $stage "bin\runtime") | Out-Null
foreach ($b in @("editor", "client", "server")) {
    Copy-Item "target\release\$b.exe" (Join-Path $stage "bin\$b.exe")
}
Copy-Item "target\dist\client.exe" (Join-Path $stage "bin\runtime\client.exe")
# Une seule copie : le bouton « Build » la reprend pour les jeux.
Copy-Item "target\dxc\dxcompiler.dll" (Join-Path $stage "bin")
# Le hub, pour qu'une mise a jour remplace aussi celui deja installe.
Copy-Item "target\release\simpleengine-setup.exe" (Join-Path $stage "bin")
# Runtime Android (phase 147), fabrique avant par « sebuild --android-runtime target/android-runtime »
# sur une machine qui a le NDK. Sans lui, l'editeur installe ne construit pas de jeu Android.
if (Test-Path "target\android-runtime") {
    Copy-Item -Recurse "target\android-runtime" (Join-Path $stage "bin\runtime\android")
} else {
    Write-Host "attention : target\android-runtime absent, installeur sans build Android" -ForegroundColor Yellow
}
# Moteur pour navigateur (phase 214), fabrique avant par « scripts/moteur-navigateur.sh ». Sans lui,
# l'editeur installe ne publie pas de jeu.
if (Test-Path "target\moteur-navigateur") {
    Copy-Item -Recurse "target\moteur-navigateur" (Join-Path $stage "bin\runtime\navigateur")
} else {
    Write-Host "attention : target\moteur-navigateur absent, installeur sans publication" -ForegroundColor Yellow
}
Copy-Item -Recurse assets (Join-Path $stage "assets")
Copy-Item -Recurse examples (Join-Path $stage "examples")
New-Item -ItemType Directory -Force -Path (Join-Path $stage "tools") | Out-Null
Copy-Item -Recurse tools\blender (Join-Path $stage "tools\blender")
foreach ($f in @("LICENSE", "EXCEPTION-JEUX.md", "TRADEMARK.md", "README.md", "CHANGELOG.md", "demo.seproj")) {
    Copy-Item $f $stage
}
& $sebuild --licences editeur (Join-Path $stage "LICENCES-TIERS.txt")
if ($LASTEXITCODE -ne 0) { Write-Host "ECHEC : licences des autres auteurs" -ForegroundColor Red; exit $LASTEXITCODE }

# simpleengine-setup.exe est une application fenêtrée (sous-système Windows) : PowerShell
# ne l'attend pas avec « & ». Start-Process -Wait attend la fin et donne le code de sortie.
$pack = Start-Process -FilePath "target\release\simpleengine-setup.exe" -Wait -PassThru -NoNewWindow `
  -ArgumentList @("--pack", "`"$stage`"", "--version", $Version, "--target", $target, "--out", "`"$Out`"")
if ($pack.ExitCode -ne 0) { Write-Host "ECHEC : empaquetage (code $($pack.ExitCode))" -ForegroundColor Red; exit 1 }
$exe = Join-Path $Out "SimpleEngine-Setup-$Version-$target.exe"
if (-not (Test-Path $exe) -or (Get-Item $exe).Length -lt 1MB) {
  Write-Host "ECHEC : $exe absent ou incomplet" -ForegroundColor Red; exit 1
}
Write-Host "Installeur prêt : $exe" -ForegroundColor Green
