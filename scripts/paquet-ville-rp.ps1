<#
.SYNOPSIS
  Construit la version Windows à télécharger de la démo Ville RP (phase 65).

.DESCRIPTION
  Compile le client avec le profil `dist` (sans MCP), y joint les seuls assets utiles et un
  `multijoueur.toml` : lancé par un double-clic, le jeu rejoint directement le serveur public.
  Sortie : dist\ville-rp\VilleRP\, l'archive VilleRP-windows-x64.zip et son empreinte SHA-256.

.EXAMPLE
  .\scripts\paquet-ville-rp.ps1 -Serveur se.simplegames.fr:5000
#>
param(
    [string]$Serveur = "se.simplegames.fr:5000",
    [string]$Sortie = "dist\ville-rp",
    [switch]$SansCompiler
)
$ErrorActionPreference = "Stop"
$depot = Split-Path -Parent $PSScriptRoot
Set-Location $depot

if (-not $SansCompiler) {
    # Sans cela, l'exécutable contient les dossiers de la machine qui compile, donc le nom du
    # compte Windows. Le séparateur \x1f accepte les espaces dans les chemins.
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
    $anciens = $env:CARGO_ENCODED_RUSTFLAGS
    $env:CARGO_ENCODED_RUSTFLAGS = @(
        "--remap-path-prefix=$env:USERPROFILE=/compte",
        "--remap-path-prefix=$cargo=/cargo",
        "--remap-path-prefix=$depot=/simpleengine",
        "-Clink-arg=/PDBALTPATH:%_PDB%"
    ) -join [char]0x1f
    $env:SE_SOURCE_DIR = "."
    try {
        cargo build --profile dist -p client --no-default-features
        if ($LASTEXITCODE -ne 0) { throw "compilation du client impossible" }
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $anciens
        $env:SE_SOURCE_DIR = $null
    }
}
$cible = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
$exe = Join-Path $cible "dist\client.exe"
if (-not (Test-Path $exe)) { throw "« $exe » introuvable : relancer sans -SansCompiler" }

# Un exécutable distribué ne dit rien de la machine qui l'a compilé.
$contenu = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes((Resolve-Path $exe)))
foreach ($prive in "\$env:USERNAME\", "/$env:USERNAME/", "$depot") {
    if ($contenu.IndexOf($prive, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        throw "l'exécutable contient un chemin de cette machine : recompiler sans -SansCompiler"
    }
}

$jeu = Join-Path $Sortie "VilleRP"
if (Test-Path $jeu) { Remove-Item -Recurse -Force $jeu }
New-Item -ItemType Directory -Force "$jeu\assets\models\vehicles", "$jeu\assets\fonts" | Out-Null
Copy-Item $exe "$jeu\VilleRP.exe"
foreach ($modele in "personnage", "personnage_lod0", "personnage_lod1", "personnage_lod2", "chapeau", "sac") {
    Copy-Item "assets\models\$modele.glb" "$jeu\assets\models\"
}
foreach ($modele in "car", "plane") {
    Copy-Item "assets\models\vehicles\$modele.glb" "$jeu\assets\models\vehicles\"
}
Copy-Item "assets\crowd.toml" "$jeu\assets\"
Copy-Item "assets\fonts\Manrope.ttf" "$jeu\assets\fonts\"
Copy-Item "LICENSE" "$jeu\LICENCE.txt"

$utf8 = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path (Resolve-Path $jeu) "multijoueur.toml"), @"
# Serveur rejoint au lancement. Ajouter name = "MonPseudo" pour choisir son nom,
# fullscreen = true pour le plein écran, quality = "low" sur un petit PC.
version = 1
connect = "$Serveur"
quality = "auto"
size = "1280x720"
"@, $utf8)
[IO.File]::WriteAllText((Join-Path (Resolve-Path $jeu) "LISEZMOI.txt"), @"
Ville RP, la démo jouable en ligne de SimpleEngine

Lancer VilleRP.exe : le jeu rejoint le serveur public.
Si Windows affiche « Windows a protégé votre ordinateur », choisir
« Informations complémentaires » puis « Exécuter quand même » : le jeu n'est pas signé.

ZQSD      marcher, conduire
A / E     tourner la caméra
F         monter dans une voiture ou en descendre
Espace    frein à main
1, 2, 3   acheter devant un commerce
Entrée    discuter
H         afficher ou masquer l'aide
Échap     quitter

Configuration : Windows 10 ou 11, carte graphique Vulkan ou DirectX 12.
Petit PC : remplacer quality = "auto" par quality = "low" dans multijoueur.toml.

https://se.simplegames.fr
Code source : https://github.com/ThomasGJack/SimpleEngine
"@, $utf8)

$zip = Join-Path $Sortie "VilleRP-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $jeu -DestinationPath $zip
$empreinte = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$zip.sha256", "$empreinte  VilleRP-windows-x64.zip`n", $utf8)
Write-Host ("{0} : {1:N1} Mo, sha256 {2}" -f $zip, ((Get-Item $zip).Length / 1MB), $empreinte)
