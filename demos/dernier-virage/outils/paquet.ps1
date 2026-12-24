<#
.SYNOPSIS
  Construit le zip autonome de Dernier Virage pour un PC Windows sans rien à installer.

.DESCRIPTION
  Rassemble client.exe, server.exe, les seuls assets de la course, les lanceurs et un
  LISEZMOI.txt, relit tous les fichiers, puis crée le zip et son empreinte SHA-256.
  Rien n'est livré si un fichier contient un chemin ou un nom de compte de cette machine, un
  jeton, ou si un programme a besoin d'une DLL absente d'un Windows neuf.

  Une compilation ordinaire ne passe pas ces contrôles. -Compiler recompile dans un dossier à
  part, avec « sebuild --cargo » (retire les chemins), le runtime Visual C++ inclus dans les
  programmes (crt-static) et sans le serveur MCP du client.

.EXAMPLE
  .\outils\paquet.ps1 -Compiler
.EXAMPLE
  .\outils\paquet.ps1 -Binaires D:\ailleurs\release
#>
param(
    [string]$Binaires = "",
    [string]$Sortie = "",
    # Options du client ajoutées aux lanceurs du paquet, faute de JOUER_OPTIONS.
    [string]$Options = "--quality low --size 1280x720",
    [switch]$Compiler
)
$ErrorActionPreference = "Stop"
$jeu = Split-Path -Parent $PSScriptRoot
$depot = [IO.Path]::GetFullPath((Join-Path $jeu "..\.."))
$travail = Join-Path (Split-Path -Parent $depot) "demo-build"
if (-not $Sortie) { $Sortie = Join-Path $travail "paquet" }
$Sortie = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Sortie)

if ($Compiler) {
    if ($Binaires) { throw "-Compiler et -Binaires ne vont pas ensemble" }
    $cible = Join-Path $travail "target-paquet"
    $avant = @{ RUSTFLAGS = $env:RUSTFLAGS; CARGO_TARGET_DIR = $env:CARGO_TARGET_DIR }
    Push-Location $depot
    try {
        $env:CARGO_TARGET_DIR = $cible
        $env:RUSTFLAGS = "-C target-feature=+crt-static"
        cargo run --release -p se_build --bin sebuild -- --cargo build --profile dist -p client -p server --no-default-features
        if ($LASTEXITCODE -ne 0) { throw "compilation impossible" }
    } finally {
        $env:RUSTFLAGS = $avant.RUSTFLAGS
        $env:CARGO_TARGET_DIR = $avant.CARGO_TARGET_DIR
        Pop-Location
    }
    $Binaires = Join-Path $cible "dist"
}
if (-not $Binaires) { $Binaires = Join-Path $travail "target\release" }
$Binaires = (Resolve-Path -LiteralPath $Binaires).ProviderPath

# --- Contrôles ---------------------------------------------------------------------------

# Expression qui trouve un chemin quel que soit le sens ou le nombre de ses barres.
function ConvertTo-MotifChemin([string]$Chemin) {
    $parts = $Chemin.Split([char[]]'\/', [StringSplitOptions]::RemoveEmptyEntries)
    (($parts | ForEach-Object { [regex]::Escape($_) }) -join '[\\/]+') + '(?![A-Za-z0-9])'
}

$motifs = [ordered]@{ "dossier personnel" = '[A-Z]:[\\/]+Users[\\/]' }
$dossiers = @($depot, (Split-Path -Parent $depot), $travail, $Binaires, $env:USERPROFILE, $env:CARGO_HOME, $env:RUSTUP_HOME)
# Une racine de disque (« E:\ ») ne désigne rien de précis.
$dossiers = $dossiers | Where-Object { $_ -and $_.TrimEnd('\') -notmatch '^[A-Za-z]:$' } | Select-Object -Unique
$motifs["chemin de compilation"] = '(?:' + (($dossiers | ForEach-Object { ConvertTo-MotifChemin $_ }) -join '|') + ')'
# Le dossier du compte peut porter un autre nom que le compte.
$noms = @($env:USERNAME, (Split-Path -Leaf $env:USERPROFILE), $env:COMPUTERNAME) |
    Where-Object { $_ -and $_.Length -ge 3 } | Select-Object -Unique
$motifs["nom du compte ou du PC"] = '(?<![A-Za-z0-9])(?:' + (($noms | ForEach-Object { [regex]::Escape($_) }) -join '|') + ')(?![A-Za-z0-9])'
$motifs["jeton"] = '(?<![A-Za-z0-9])(?:gh[opsur]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{50}|sk-ant-[A-Za-z0-9_-]{20}|glpat-[A-Za-z0-9_-]{20}|xox[abprs]-[A-Za-z0-9-]{20}|Bearer [A-Za-z0-9._~+/-]{24})|-----BEGIN [A-Z ]*PRIVATE KEY-----[\\rn\s]+[A-Za-z0-9+/]{40}'
# Dans les fichiers de texte seulement : une bibliothèque cite souvent ces mots.
$motifJetonTexte = '(?:token|jeton|secret|password|api_key)["'']?\s*[=:]\s*["''][^"''\s]{12,}["'']'
$texteSeul = ".bat", ".txt", ".toml", ".seserver", ".sescene", ".seui", ".luau", ".json"

$regex = [ordered]@{}
foreach ($nom in $motifs.Keys) {
    $regex[$nom] = New-Object regex($motifs[$nom], "IgnoreCase, CultureInvariant, Compiled")
}
$regexTexte = New-Object regex($motifJetonTexte, "IgnoreCase, CultureInvariant")

# Contenus interdits de ces octets, avec un court extrait.
function Find-Prive([byte[]]$Octets, [bool]$Texte) {
    $trouves = @()
    # L'UTF-16 peut commencer sur un octet pair ou impair.
    foreach ($lecture in "octets", "UTF-16", "UTF-16 décalé") {
        if ($lecture -eq "octets") {
            $s = [Text.Encoding]::GetEncoding(28591).GetString($Octets)
        } else {
            $debut = if ($lecture -eq "UTF-16") { 0 } else { 1 }
            $taille = ($Octets.Length - $debut) -band (-bnot 1)
            if ($taille -le 0) { continue }
            $s = [Text.Encoding]::Unicode.GetString($Octets, $debut, $taille)
        }
        foreach ($nom in $regex.Keys) {
            $m = $regex[$nom].Match($s)
            if ($m.Success) { $trouves += Format-Trouve $nom $lecture $s $m }
        }
        if ($Texte -and $lecture -eq "octets") {
            $m = $regexTexte.Match($s)
            if ($m.Success) { $trouves += "jeton ($lecture)" }
        }
    }
    $trouves
}

function Format-Trouve([string]$Nom, [string]$Lecture, [string]$S, $M) {
    # Un jeton n'est jamais recopié à l'écran.
    if ($Nom -eq "jeton") { return "$Nom ($Lecture)" }
    $extrait = $S.Substring($M.Index, [Math]::Min(100, $S.Length - $M.Index)) -replace '[^\x20-\x7e].*$', ''
    "$Nom ($Lecture) : $extrait"
}

# DLL demandées par un programme 64 bits : tables d'import et d'import différé.
function Get-DllImportees([byte[]]$O) {
    $pe = [BitConverter]::ToInt32($O, 0x3c)
    if ([BitConverter]::ToUInt16($O, $pe + 24) -ne 0x20b) { throw "programme 64 bits attendu" }
    $nombre = [BitConverter]::ToUInt16($O, $pe + 6)
    $table = $pe + 24 + [BitConverter]::ToUInt16($O, $pe + 20)
    $sections = for ($i = 0; $i -lt $nombre; $i++) {
        $p = $table + 40 * $i
        [pscustomobject]@{
            Taille = [Math]::Max([BitConverter]::ToUInt32($O, $p + 8), [BitConverter]::ToUInt32($O, $p + 16))
            Adresse = [BitConverter]::ToUInt32($O, $p + 12)
            Fichier = [BitConverter]::ToUInt32($O, $p + 20)
        }
    }
    $position = {
        param($rva)
        foreach ($s in $sections) {
            if ($rva -ge $s.Adresse -and $rva -lt $s.Adresse + $s.Taille) { return [int]($rva - $s.Adresse + $s.Fichier) }
        }
        throw "table d'import illisible"
    }
    # Numéro du dossier de données, taille d'une entrée, place du nom dans l'entrée.
    foreach ($d in @(1, 20, 12), @(13, 32, 4)) {
        $rva = [BitConverter]::ToUInt32($O, $pe + 24 + 112 + 8 * $d[0])
        if ($rva -eq 0) { continue }
        $p = & $position $rva
        while (($nomRva = [BitConverter]::ToUInt32($O, $p + $d[2])) -ne 0) {
            $debut = & $position $nomRva
            $fin = [Array]::IndexOf($O, [byte]0, $debut)
            [Text.Encoding]::ASCII.GetString($O, $debut, $fin - $debut)
            $p += $d[1]
        }
    }
}

function Find-DllAbsente([byte[]]$Octets) {
    foreach ($dll in Get-DllImportees $Octets | Sort-Object -Unique) {
        # Présent sur ce PC de développement, mais pas sur un Windows neuf.
        if ($dll -match '^(vcruntime|msvcp|msvcr|concrt|vcomp|vccorlib)') {
            "$dll : runtime Visual C++, absent d'un Windows neuf"
        } elseif ($dll -notmatch '^(api|ext)-ms-' -and -not (Test-Path (Join-Path "$env:SystemRoot\System32" $dll))) {
            "$dll : ne fait pas partie de Windows"
        }
    }
}

# --- Rassemblement -----------------------------------------------------------------------

$dossier = Join-Path $Sortie "DernierVirage"
$zip = Join-Path $Sortie "DernierVirage-windows-x64.zip"
# Un ancien zip ne doit pas passer pour celui-ci si la suite échoue.
foreach ($ancien in $dossier, $zip, "$zip.sha256") {
    if (Test-Path -LiteralPath $ancien) { Remove-Item -LiteralPath $ancien -Recurse -Force }
}
New-Item -ItemType Directory -Force $dossier | Out-Null

function Copy-VersPaquet([string]$Source, [string]$Relatif) {
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { throw "« $Source » introuvable" }
    $but = Join-Path $dossier $Relatif
    New-Item -ItemType Directory -Force (Split-Path -Parent $but) | Out-Null
    Copy-Item -LiteralPath $Source -Destination $but
}

foreach ($exe in "client.exe", "server.exe") { Copy-VersPaquet (Join-Path $Binaires $exe) $exe }
Copy-VersPaquet (Join-Path $depot "LICENSE") "LICENCE.txt"

# La course et la carte libre avec ses zones. Restent dehors : les scènes de travail.
$horsJeu = '^scripts/|^scenes/rassemblement|^rassemblement\.|^partie\.|^(scenes/)?essai|^models/race/peinte_|\.semeta$'
$racine = (Join-Path $jeu "assets").TrimEnd('\') + '\'
$assets = Get-ChildItem $racine -Recurse -File | ForEach-Object { $_.FullName.Substring($racine.Length).Replace('\', '/') } |
    Where-Object { $_ -notmatch $horsJeu }
# Tout ce que les scènes citent doit être là.
foreach ($scene in "course", "demo") {
    $texte = [IO.File]::ReadAllText((Join-Path $jeu "assets/scenes/$scene.sescene"))
    foreach ($m in [regex]::Matches($texte, '"((?:models|audio|ui|textures|vehicles|terrains|talk)/[^"]+\.[a-z0-9]+)"')) {
        if ($assets -notcontains $m.Groups[1].Value) { throw "$scene.sescene cite un fichier absent du paquet : $($m.Groups[1].Value)" }
    }
}
$zones = Join-Path $jeu "zones"
foreach ($f in Get-ChildItem $zones -Recurse -File) {
    $nom = $f.FullName.Substring($zones.Length + 1).Replace('\', '/')
    if ($nom -match '\.(seres|luau)$' -and $nom -notmatch '/outils/') { Copy-VersPaquet $f.FullName "zones/$nom" }
}
foreach ($a in $assets) { Copy-VersPaquet (Join-Path $jeu "assets/$a") "assets/$a" }

# Les lanceurs du dépôt, avec les réglages d'un petit PC. JOUER_OPTIONS les remplace.
$ascii = New-Object Text.ASCIIEncoding
foreach ($bat in "JOUER.bat", "REJOINDRE.bat", "HEBERGER.bat") {
    $texte = [IO.File]::ReadAllText((Join-Path $jeu $bat)) -replace "`r?`n", "`r`n"
    if ($texte -match '[^\x00-\x7f]') { throw "$bat : caractères non ASCII" }
    if ($texte -notmatch '%JOUER_OPTIONS%') { throw "$bat : n'utilise pas JOUER_OPTIONS" }
    foreach ($m in [regex]::Matches($texte, 'assets/[\w.-]+\.seserver')) {
        # Écrit par HEBERGER.bat au moment de jouer, à partir de course.seserver.
        if ($m.Value -eq 'assets/partie.seserver') { continue }
        if (-not (Test-Path (Join-Path $dossier $m.Value))) { throw "$bat : « $($m.Value) » n'est pas dans le paquet" }
    }
    $repere = "@echo off`r`nsetlocal`r`n"
    if (-not $texte.StartsWith($repere)) { throw "$bat : doit commencer par @echo off puis setlocal" }
    $ligne = "if not defined JOUER_OPTIONS set `"JOUER_OPTIONS=$Options`"`r`n"
    [IO.File]::WriteAllText((Join-Path $dossier $bat), $repere + $ligne + $texte.Substring($repere.Length), $ascii)
}

$lisezmoi = @"
DERNIER VIRAGE, démo de SimpleEngine

1. Extraire tout le zip dans un dossier (clic droit, « Extraire tout »).
2. Ouvrir JOUER.bat, puis choisir la course ou la carte libre. Rien à installer.
   La première partie se prépare en une à deux minutes, image presque figée.
   Les suivantes démarrent bien plus vite.

Si Windows affiche « Windows a protégé votre ordinateur » : « Informations
complémentaires », puis « Exécuter quand même ». Le jeu n'est pas signé.

JOUER À PLUSIEURS, SUR LE MÊME RÉSEAU
- Un joueur ouvre HEBERGER.bat et donne aux autres l'adresse et le mot de passe affichés.
  Le mot de passe change à chaque partie. À faire chez soi, pas sur un Wi-Fi
  public. Si Windows demande une autorisation de pare-feu,
  c'est à lui de l'accepter, pour les réseaux privés seulement.
- Les autres ouvrent REJOINDRE.bat et tapent cette adresse et ce mot de passe.
- Tous les PC doivent avoir la même version du jeu.

COMMANDES
Z, S ou flèches haut, bas         accélérer, freiner
Q, D ou flèches gauche, droite    tourner
Espace                            frein à main
R, C, L                           course : revenir sur la route, vue, phares
F                                 carte libre : monter, descendre (voiture, avion, bateau)
E                                 carte libre : leviers, cloches, objets
V, C                              carte libre au volant : vue, phares
Maj, Espace                       carte libre à pied : courir, sauter
Maj, Ctrl, puis Z                 avion : gaz plus, gaz moins, décoller
Échap                             pause, et réglages

IMAGE
Réglages de départ, pour un portable sans grosse carte graphique :
  $Options
Pour les changer : dans les fichiers .bat, modifier la ligne JOUER_OPTIONS.
Qualités possibles : auto, low, medium, high, ultra.

Windows 10 ou 11, 64 bits, carte graphique Vulkan ou DirectX 12.
Licence : LICENCE.txt. Code source : https://github.com/ThomasGJack/SimpleEngine
"@ -replace "`r?`n", "`r`n"
[IO.File]::WriteAllText((Join-Path $dossier "LISEZMOI.txt"), $lisezmoi, (New-Object Text.UTF8Encoding($true)))

# --- Relecture du paquet, puis zip -------------------------------------------------------

$refus = @()
foreach ($f in Get-ChildItem -LiteralPath $dossier -Recurse -Force) {
    $relatif = $f.FullName.Substring($dossier.Length + 1)
    if ($f.Name -like ".simpleengine*" -or $f.Extension -in ".pdb", ".log") { $refus += "$relatif : fichier de travail" }
    if ($f.PSIsContainer) { continue }
    $octets = [IO.File]::ReadAllBytes($f.FullName)
    foreach ($t in Find-Prive $octets ($f.Extension -in $texteSeul)) { $refus += "$relatif : $t" }
    if ($f.Extension -in ".exe", ".dll") {
        foreach ($t in Find-DllAbsente $octets) { $refus += "$relatif : $t" }
    }
}
if ($refus) {
    $refus | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    throw "paquet refusé, aucun zip créé ($($refus.Count) problème(s)). Programmes en cause : relancer avec -Compiler."
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($dossier, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
$empreinte = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$zip.sha256", "$empreinte  $(Split-Path -Leaf $zip)`n")
Write-Host ("{0} : {1:N1} Mo, sha256 {2}" -f $zip, ((Get-Item -LiteralPath $zip).Length / 1MB), $empreinte)
