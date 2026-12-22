# Refait les mesures de performance affichées sur le site, sur une version donnée du moteur.
#
# Écrit dans -Sortie :
#   perfs.json        ce que lit le site (format : site/perfs/FORMAT-exemple.json) ;
#   perfs-detail.json tout le reste : commit, scène, réglage, chaque passage, ce qui a raté ;
#   journaux/         la sortie complète de chaque programme.
#
# Une valeur est la médiane de ses passages. Rien n'est estimé : ce qui échoue est noté
# « non mesuré » avec sa raison dans le détail, et n'apparaît pas dans perfs.json.
# La version est compilée dans une copie à part ; le dépôt n'est pas modifié.
#
# PC fixe  : .\scripts\mesures-site.ps1
# Portable : .\scripts\mesures-site.ps1 -Portable        (sur secteur)
# Réunir les deux fichiers : .\scripts\mesures-site.ps1 -Reunir pc\perfs.json,portable\perfs.json
param(
    [string]$Version = "origin/chore/integration-lot-8",
    # Version dont on prend la course (examples/dernier-virage) ; vide : course non mesurée.
    [string]$Jeu = "origin/feat/demo-preview",
    [string]$Depot = "",
    [string]$Dossier = "",
    [string]$Sortie = "",
    [switch]$Portable,
    # Durée totale, compilation comprise.
    [int]$Minutes = 30,
    [int]$Passages = 3,
    # Mesures à faire (début d'identifiant), toutes par défaut.
    [string[]]$Seulement = @(),
    # Mesure même si la machine est occupée ou sur batterie ; c'est noté dans le détail.
    [switch]$Force,
    [string[]]$Reunir = @()
)
$ErrorActionPreference = "Stop"
$debut = Get-Date
$fin = $debut.AddMinutes($Minutes)
$culture = [Globalization.CultureInfo]::InvariantCulture
$utf8 = New-Object Text.UTF8Encoding $false
$windows = $env:OS -eq "Windows_NT"

function Ecrire([string]$Fichier, $Objet) {
    [IO.File]::WriteAllText($Fichier, (ConvertTo-Json $Objet -Depth 10), $utf8)
}

if (-not $Depot) { $Depot = Join-Path $PSScriptRoot ".." }
$Depot = (Resolve-Path $Depot).Path
if (-not $Dossier) { $Dossier = Join-Path $Depot "target/mesures-site" }
$Dossier = [IO.Path]::GetFullPath($Dossier)
$id = if ($Portable) { "portable" } else { "pc" }
if (-not $Sortie) { $Sortie = Join-Path $Dossier "resultats-$id" }
$Sortie = [IO.Path]::GetFullPath($Sortie)
New-Item -ItemType Directory -Force $Dossier, $Sortie, "$Sortie/journaux" | Out-Null

if ($Reunir) {
    $tout = @($Reunir -split "," | ForEach-Object {
            [IO.File]::ReadAllText((Resolve-Path $_).Path) | ConvertFrom-Json })
    Ecrire "$Sortie/perfs.json" ([ordered]@{
            mesure_le = ($tout | ForEach-Object { $_.mesure_le } | Sort-Object)[-1]
            machines  = @($tout | ForEach-Object { $_.machines })
            mesures   = @($tout | ForEach-Object { $_.mesures })
        })
    Write-Host "Écrit : $Sortie/perfs.json"
    exit 0
}

# --- Machine -----------------------------------------------------------------------------
$batterie = $false
$machine = [ordered]@{ processeur = ""; carte = @(); memoire_go = 0; systeme = "" }
if ($windows) {
    $cpu = @(Get-CimInstance Win32_Processor)[0]
    $machine.processeur = $cpu.Name.Trim()
    $machine.carte = @(Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name), pilote $($_.DriverVersion)" })
    $machine.memoire_go = [int]((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB)
    $machine.systeme = (Get-CimInstance Win32_OperatingSystem).Caption
    # 1 : la batterie se vide.
    $batterie = @(Get-CimInstance Win32_Battery | Where-Object { $_.BatteryStatus -eq 1 }).Count -gt 0
}
$occupe = @(Get-Process | Where-Object { $_.ProcessName -match "^(cargo|rustc|Runner\.Worker|blender)$" } |
        ForEach-Object { $_.ProcessName } | Select-Object -Unique)
if (-not $Force) {
    if ($batterie) { throw "machine sur batterie : la brancher, ou -Force" }
    if ($occupe) { throw "machine occupée ($($occupe -join ', ')) : attendre, ou -Force" }
}

# --- Sources et compilation --------------------------------------------------------------
# Git et cargo écrivent leur avancement sur la sortie d'erreur : seul leur code compte.
function DansGit {
    $ErrorActionPreference = "Continue"
    $texte = & git -C $Depot @args 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { throw "git $args : $($texte -join ' ')" }
    return $texte
}
$ErrorActionPreference = "Continue"
& git -C $Depot fetch -q origin 2>&1 | Out-Null
$ErrorActionPreference = "Stop"
$commit = @(DansGit rev-parse "$Version^{commit}")[-1]
$src = "$Dossier/src"
if (Test-Path "$src/.git") { @(& git -C $src checkout -q --force --detach $commit) | Out-Null }
else { DansGit worktree add --detach $src $commit | Out-Null }
if (@(& git -C $src rev-parse HEAD)[-1] -ne $commit) { throw "la copie $src n'est pas sur $commit" }
# Banc plus récent que la version mesurée : pris à côté de ce script.
$banc = "crates/client/examples/banc_effondrement.rs"
foreach ($ici in "$PSScriptRoot/banc_effondrement.rs", "$PSScriptRoot/../$banc") {
    if (-not (Test-Path "$src/$banc") -and (Test-Path $ici)) { Copy-Item $ici "$src/$banc" }
}
$course = ""
$jeuCommit = ""
if ($Jeu) {
    try {
        $jeuCommit = @(DansGit rev-parse "$Jeu^{commit}")[-1]
        if (-not (Test-Path "$Dossier/jeu/.git")) { DansGit worktree add --no-checkout --detach "$Dossier/jeu" $jeuCommit | Out-Null }
        $ErrorActionPreference = "Continue"
        & git -C "$Dossier/jeu" checkout -q $jeuCommit -- examples/dernier-virage 2>&1 | Out-Null
        $ErrorActionPreference = "Stop"
        if (Test-Path "$Dossier/jeu/examples/dernier-virage/assets/scenes/course.sescene") {
            $course = "$Dossier/jeu/examples/dernier-virage"
        }
    } catch { Write-Warning "course indisponible : $_" }
}

# --- Mesures -----------------------------------------------------------------------------
# Motif : son groupe est la valeur (le plus grand s'il y en a plusieurs). Prendre : « derniere » ligne trouvée, « max » ou
# « moyenne » de toutes. Fps : la valeur lue est en ms, on affiche 1000 / valeur.
# Avant : ancienne valeur, mesurée sur la même machine avec la même scène et les mêmes réglages.
$nombre = "([0-9]+(?:\.[0-9]+)?)"
$fps = "images/s"
$programmes = New-Object Collections.ArrayList
function Programme([string]$Exe, [string]$Arguments, [object[]]$Valeurs, [hashtable]$Env = @{}, [int]$Limite = 120, [int]$Fois = $Passages, [string]$Crate = "client", [string]$Manque = "") {
    [void]$programmes.Add(@{ exe = $Exe; arguments = $Arguments; valeurs = $Valeurs; env = $Env
            limite = $Limite; fois = $Fois; crate = $Crate; manque = $Manque })
}
function Valeur([string]$Id, [string]$Titre, [string]$Unite, [string]$Motif, [string]$Scene, [string]$Reglage, [string]$Phrase, [string]$Techno, [string]$Prendre = "derniere", $Avant = $null, [string]$MotifAvant = "", [string]$Source = "", [switch]$Fps, [switch]$Interne) {
    @{ id = $Id; titre = $Titre; unite = $Unite; motif = $Motif; scene = $Scene; reglage = $Reglage
        phrase = $Phrase; techno = $Techno; prendre = $Prendre; avant = $Avant; motifAvant = $MotifAvant
        source = $Source; fps = [bool]$Fps; interne = [bool]$Interne }
}

$taille = "1920x1080"
$niveaux = if ($Portable) { "medium", "high" } else { "high", "ultra" }
$noms = @{ medium = "moyenne"; high = "haute"; ultra = "ultra" }
$liste = $niveaux -join ","

Programme "load" "--nocapture" -Crate server @(
    (Valeur "serveur-1000" "Tick serveur, 1 000 joueurs" "ms" "1000 bots : .*?`"tick_ms_avg`":$nombre" `
            "1 000 joueurs simulés répartis dans un monde 2D (load.rs)" "20 ticks par seconde" `
            "Le serveur a 50 ms pour calculer chaque étape du monde, avec mille joueurs simulés." "Élan" `
            -Source "Site : 3,97 ms, machine non notée (phase 9)")
    (Valeur "serveur-1000-debit" "Données par joueur, 1 000 joueurs" "Ko/s" "1000 bots : .*?`"kb_per_client_avg`":$nombre" `
            "1 000 joueurs simulés répartis dans un monde 2D (load.rs)" "20 ticks par seconde" `
            "Une petite connexion suffit pour jouer à mille." "Élan" -Source "Site : 4 Ko/s, machine non notée (phase 9)")
)
if (-not $Portable) {
    Programme "bandwidth_city" "--nocapture" -Crate server @(
        (Valeur "ville-1000" "Tick serveur, ville 3D et 1 000 joueurs" "ms" "tick : moyenne $nombre ms" `
                "Ville 3D de 27 000 objets, 1 000 joueurs simulés et 4 vrais clients (bandwidth_city.rs)" "20 ticks par seconde" `
                "Mille joueurs simulés se croisent dans une vraie ville, sur un seul serveur." "Élan")
        (Valeur "ville-1000-debit" "Données par joueur, ville 3D et 1 000 joueurs" "Ko/s" "vrais joueurs : moyenne $nombre Ko/s" `
                "Ville 3D de 27 000 objets, 1 000 joueurs simulés et 4 vrais clients (bandwidth_city.rs)" "20 ticks par seconde" `
                "Même en pleine foule, le jeu reste léger pour une connexion ordinaire." "Élan")
    )
}
foreach ($q in $niveaux) {
    Programme "banc_jeu" "--project `"$course`" --scene scenes/course.sescene --quality $q --size $taille --frames 240" `
        -Manque $(if ($course) { "" } else { "scène de course absente" }) @(
        (Valeur "course-$q" "Course de voitures, vitres et reflets" $fps "course\.sescene, $q : GPU $nombre ms, CPU $nombre ms" `
                "Course en montagne, caméra à 144 km/h derrière les voitures (banc_jeu), le plus lent du processeur et de la carte graphique" "Qualité $($noms[$q]), 1080p" `
                "La route, les vitres et les carrosseries, vues à pleine vitesse." "Vitrail" -Fps)
    )
    Programme "banc_lumiere" "--scene verre --quality $q --size $taille" @(
        (Valeur "verre-$q" "Verre et reflets" $fps "verre, $q : image $nombre ms" `
                "Scène d'essai « verre » (banc_lumiere)" "Qualité $($noms[$q]), 1080p" `
                "La lumière traverse le verre et s'y reflète." "Rayons" -Fps)
    )
    Programme "banc_lumiere" "--scene rue_mouillee_nuit --quality $q --size $taille" @(
        (Valeur "rue-$q" "Rue mouillée, la nuit" $fps "rue_mouillee_nuit, $q : image $nombre ms" `
                "Scène d'essai « rue mouillée la nuit » (banc_lumiere)" "Qualité $($noms[$q]), 1080p" `
                "Les enseignes se reflètent dans les flaques." "Rayons" -Fps)
    )
    Programme "banc_fluides" "--quality $q --size $taille" -Limite 240 @(
        (Valeur "crue-$q" "Ville inondée" $fps "s de crue : .*image $nombre ms" `
                "Barrage rompu, ville de 1 km, 24 s de crue (banc_fluides), moyenne" "Qualité $($noms[$q]), 1080p" `
                "L'eau contourne les maisons et remplit les rues, calculée pendant le jeu." "Fluides" -Prendre moyenne -Fps)
        (Valeur "crue-tick-$q" "Calcul de l'eau d'une ville inondée" "ms" "s de crue : tick $nombre ms" `
                "Barrage rompu, ville de 1 km, 24 s de crue (banc_fluides), moyenne" "20 ticks par seconde" `
                "Temps pour faire avancer l'inondation d'un pas." "Fluides" -Prendre moyenne -Interne:($q -ne $niveaux[0]))
    )
    Programme "banc_effondrement" "--quality $q --size $taille" -Limite 240 @(
        (Valeur "effondrement-$q" "Bâtiment qui s'effondre" $fps "$q : tick .*image $nombre ms" `
                "Immeuble de cinq étages qui perd une façade de poteaux, 12 s (banc_effondrement), moyenne" "Qualité $($noms[$q]), 1080p" `
                "Chaque poutre porte vraiment sa charge, et l'image suit pendant la chute." "Effondrement" -Fps)
        (Valeur "effondrement-tick-$q" "Calcul d'un bâtiment qui s'effondre" "ms" "$q : tick $nombre ms \(pire" `
                "Immeuble de cinq étages qui perd une façade de poteaux, 12 s (banc_effondrement), moyenne" "20 ticks par seconde" `
                "Temps pour calculer un pas de la chute." "Effondrement" -Interne:($q -ne $niveaux[0]))
    )
}
$arbres = @{ medium = "medium"; high = "haut"; ultra = "ultra" }
if (-not $Portable) {
    Programme "sylve" "--no-vsync --size $taille --seconds 10" -Crate render @(
        (Valeur "foret" "Forêt d'un million d'arbres" $fps "Sylve .*: $nombre FPS" `
                "999 963 arbres, vraie géométrie de près (sylve)" "Sans éclairage indirect, 1080p" `
                "Un million d'arbres autour du joueur, avec le vent dans les feuilles." "Maille Sylve" -Avant 231 `
                -Source "docs/roadmap-archive.md, phase 73, RTX 5070 Ti")
    )
    foreach ($q in "high", "ultra") {
        Programme "sylve" "--no-vsync --size $taille --seconds 10 --quality $($arbres[$q])" -Crate render @(
            (Valeur "foret-$q" "Forêt d'un million d'arbres, lumière complète" $fps "Sylve .*: $nombre FPS" `
                    "999 963 arbres, vraie géométrie de près (sylve)" "Qualité $($noms[$q]), 1080p" `
                    "La même forêt, avec la lumière qui rebondit entre les arbres." "Maille Sylve et Lueur")
        )
    }
    Programme "rayons" "--size $taille --objects 400 --frames 300" -Crate render @(
        (Valeur "rayons-ultra" "Ombres et reflets en ray tracing" $fps "ultra \+ RT .*?$nombre ms" `
                "Petite ville de 400 objets (rayons)" "Qualité ultra, 1080p" `
                "Ombres et reflets calculés en suivant de vrais rayons de lumière." "Rayons" -Fps `
                -Source "333 images/s en phase 104 : l'ultra calculait alors moins de lumière, donc pas repris comme « avant »")
        (Valeur "rayons-haut" "Ray tracing, réglage haut" $fps "haut \+ RT .*?$nombre ms" `
                "Petite ville de 400 objets (rayons)" "Qualité haute, 1080p" `
                "Ombres et reflets calculés en suivant de vrais rayons de lumière." "Rayons" -Fps -Interne)
    )
    Programme "crowd" "--count 1000 --unique --offscreen --bench 300 --size $taille --out `"$Sortie/journaux/foule.json`"" @(
        (Valeur "foule" "Foule de 1 000 personnes, toutes différentes" $fps "par image \(CPU .*?\), $nombre FPS" `
                "1 000 passants uniques qui se promènent (crowd --unique)" "Réglage par défaut, 1080p" `
                "Mille passants, aucun jumeau : visage, tenue et carrure changent." "Cohue")
    )
} else {
    Programme "forest" "--no-vsync --seconds 10" -Crate render @(
        (Valeur "foret" "Forêt d'un million d'arbres" $fps "arbres : $nombre FPS" `
                "1 000 000 d'arbres simples (forest)" "720p" `
                "Un million d'arbres survolés sur une puce graphique intégrée." "Géométrie massive" -Avant 72 `
                -Source "docs/roadmap-archive.md, phase 21, Radeon 780M")
    )
    Programme "crowd" "--count 1000 --unique --bench 600 --size $taille --out `"$Sortie/journaux/foule.json`"" @(
        (Valeur "foule" "Foule de 1 000 personnes, toutes différentes" $fps "par image \(CPU .*?\), $nombre FPS" `
                "1 000 passants uniques qui se promènent (crowd --unique)" "Réglage par défaut, 1080p" `
                "Mille passants, aucun jumeau : visage, tenue et carrure changent." "Cohue" -Avant 116 `
                -Source "docs/roadmap-archive.md, phase 81, Radeon 780M")
    )
    Programme "crowd" "--count 1000 --bench 600 --size 1280x720 --out `"$Sortie/journaux/foule720.json`"" @(
        (Valeur "foule-720" "1 000 personnages animés" $fps "par image \(CPU .*?\), $nombre FPS" `
                "1 000 personnages (crowd)" "720p" "Mille personnages animés sur une puce graphique intégrée." "Foules" `
                -Source "Site : environ 200, valeur arrondie, donc pas reprise comme « avant »")
    )
}
# « cumulus » choisit deux suites de plus, au regard ou au soleil qui bouge : seule la première est lue.
Programme "voute" "--ignored --exact measure_every_sky --nocapture" -Crate render -Limite 180 -Env @{ SE_ONLY = "cumulus"; SE_SIZE = "1080" } @(
    (Valeur "ciel" "Ciel et nuages en volume" "ms" "cumulus +1 sur 1 par 16 .*ciel +$nombre ms" `
            "Ciel de cumulus (voute.rs), temps de la carte graphique" "Pleine résolution, 1080p" `
            "De vrais nuages en volume, pour une petite part du temps d'une image." "Voûte" `
            -MotifAvant "cumulus +avant .*ciel +$nombre ms" -Source "Même programme, ancien calcul, dans le même passage")
)
Programme "grand_projet" "--objects 100000 --frames 200" -Crate editor @(
    (Valeur "editeur" "Éditeur avec 100 000 objets" $fps "GPU compris +$nombre /" `
            "Projet 2D de 100 000 objets, éditeur entier (grand_projet)" "1080p" `
            "Un énorme projet reste ouvert et maniable." "Éditeur" -Fps)
)
if (-not $Portable) {
    Programme "banc_cpu" "--out `"$Sortie/journaux/banc_cpu.json`"" -Crate server -Fois 1 -Limite 240 @(
        (Valeur "ville-pietons" "Ville de 5 000 piétons" "ms" "tick : moyenne $nombre ms" `
                "Ville de 1 km, 5 000 piétons, 2 000 objets physiques, 1 000 000 d'objets (banc_cpu)" "20 ticks par seconde" `
                "Chaque piéton trouve son chemin, et il reste du temps pour le jeu." "Élan" `
                -Source "Site : 4,3 ms, machine non notée (phase 98)")
    )
    Programme "economy_bots" "--nocapture" -Crate gameplay -Fois 1 -Limite 300 @(
        (Valeur "echanges" "Échanges sans un seul objet copié" "échanges" "60 min : $nombre " `
                "1 000 joueurs simulés, une heure de jeu ; le programme échoue à la première copie (economy_bots.rs)" "" `
                "Aucun objet dupliqué, malgré les tentatives de triche." "Inventaire" -Source "Site : 146 000, simulation reproductible")
    )
}
if ($Seulement) {
    $voulu = @($Seulement -split ",")
    $programmes = @($programmes | Where-Object {
            $p = $_
            @($p.valeurs | Where-Object { $v = $_; @($voulu | Where-Object { $v.id.StartsWith($_) }).Count }).Count })
    if (-not $programmes) { throw "aucune mesure ne commence par : $($voulu -join ', ')" }
}

# --- Compilation -------------------------------------------------------------------------
$essais = "load", "bandwidth_city", "voute", "economy_bots"
$paquets = @{ client = "client"; server = "server"; render = "se_render"; editor = "editor"; gameplay = "se_gameplay" }
$options = @("build", "--release", "--keep-going", "--message-format=json")
foreach ($c in @($programmes | ForEach-Object { $_.crate } | Select-Object -Unique)) { $options += "-p", $paquets[$c] }
foreach ($e in @($programmes | ForEach-Object { $_.exe } | Select-Object -Unique)) {
    $options += $(if ($essais -contains $e) { "--test" } else { "--example" }), $e
}
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "$Dossier/target" }
$env:CARGO_INCREMENTAL = "0"
$env:CARGO_PROFILE_RELEASE_DEBUG = "false"
Write-Host "== compilation de $($commit.Substring(0, 8)) (journal : $Sortie/journaux/compilation.txt)"
$exes = @{}
Push-Location $src
try {
    $ErrorActionPreference = "Continue"
    & cargo @options 2> "$Sortie/journaux/compilation.txt" | ForEach-Object {
        if ("$_".Contains('"executable":"')) {
            $m = "$_" | ConvertFrom-Json
            $exes[$m.target.name] = $m.executable
        }
    }
} finally { Pop-Location; $ErrorActionPreference = "Stop" }
$compile = [math]::Round(((Get-Date) - $debut).TotalMinutes, 1)
Write-Host "   $($exes.Count) programmes en $compile min"

# --- Passages ----------------------------------------------------------------------------
$lus = @{}
$avants = @{}
$echecs = @{}
$carte = ""
function Lire([string]$Texte, [string]$Motif, [string]$Prendre) {
    $trouve = @([regex]::Matches($Texte, $Motif) | ForEach-Object { 
            ($_.Groups | Select-Object -Skip 1 | ForEach-Object { [double]::Parse($_.Value, $culture) } | Measure-Object -Maximum).Maximum })
    if (-not $trouve) { return $null }
    if ($Prendre -eq "moyenne") { return ($trouve | Measure-Object -Average).Average }
    if ($Prendre -eq "max") { return ($trouve | Measure-Object -Maximum).Maximum }
    return $trouve[-1]
}
function Mediane([double[]]$Valeurs) {
    $t = @($Valeurs | Sort-Object)
    $m = [int][math]::Floor($t.Count / 2)
    if ($t.Count % 2) { return $t[$m] }
    return ($t[$m - 1] + $t[$m]) / 2
}
function Noter($Programme, [string]$Raison) {
    foreach ($v in $Programme.valeurs) { $echecs[$v.id] = @($echecs[$v.id]) + $Raison | Where-Object { $_ } }
}
# Tous les programmes, puis le passage suivant : si le temps manque, chacun a au moins le sien.
for ($passage = 1; $passage -le $Passages; $passage++) {
    foreach ($p in $programmes) {
        if ($passage -gt $p.fois) { continue }
        $nom = "$($p.valeurs[0].id)-$passage"
        if ($p.manque) { Noter $p $p.manque; continue }
        $exe = $exes[$p.exe]
        if (-not $exe) { Noter $p "$($p.exe) ne compile pas"; continue }
        $reste = [int]($fin - (Get-Date)).TotalSeconds
        if ($reste -lt 20) { Noter $p "passage $passage : temps écoulé"; continue }
        Write-Host "== $nom ($([math]::Round($reste / 60)) min restantes)"
        $journal = "$Sortie/journaux/$nom.txt"
        foreach ($k in $p.env.Keys) { [Environment]::SetEnvironmentVariable($k, $p.env[$k]) }
        try {
            $processus = Start-Process -FilePath $exe -ArgumentList $p.arguments -WorkingDirectory "$src/crates/$($p.crate)" `
                -PassThru -NoNewWindow -RedirectStandardOutput $journal -RedirectStandardError "$journal.err"
            # Sans cette lecture, PowerShell 5 perd le code de sortie.
            [void]$processus.Handle
            if (-not $processus.WaitForExit(1000 * [math]::Min($p.limite, $reste))) {
                $processus.Kill()
                $processus.WaitForExit()
                Noter $p "passage $passage : arrêté, trop long"
                continue
            }
        } catch {
            Noter $p "passage $passage : $_"
            continue
        } finally {
            foreach ($k in $p.env.Keys) { [Environment]::SetEnvironmentVariable($k, $null) }
        }
        $texte = [IO.File]::ReadAllText($journal, $utf8)
        if (-not $carte -and $texte -match "(?m)^(?:GPU : )?(.*(?:Vulkan|Dx12|Metal).*)$") { $carte = $Matches[1].Trim() }
        # Un essai qui dépasse son seuil a quand même mesuré : la valeur reste, l'échec est noté.
        if ($processus.ExitCode -ne 0) { Noter $p "passage $passage : code $($processus.ExitCode), voir $nom.txt.err" }
        foreach ($v in $p.valeurs) {
            $lu = Lire $texte $v.motif $v.prendre
            if ($null -eq $lu -or $lu -le 0) { $echecs[$v.id] = @($echecs[$v.id]) + "passage $passage : valeur absente" | Where-Object { $_ }; continue }
            if ($v.fps) { $lu = 1000 / $lu }
            $lus[$v.id] = @($lus[$v.id] | Where-Object { $null -ne $_ }) + $lu
            if ($v.motifAvant) {
                $vieux = Lire $texte $v.motifAvant $v.prendre
                if ($vieux) { $avants[$v.id] = @($avants[$v.id] | Where-Object { $null -ne $_ }) + $vieux }
            }
            Write-Host ("   {0} : {1:0.##} {2}" -f $v.titre, $lu, $v.unite)
        }
    }
}

# --- Résultats ---------------------------------------------------------------------------
function Arrondi([double]$X) { if ($X -ge 100) { [math]::Round($X) } elseif ($X -ge 10) { [math]::Round($X, 1) } else { [math]::Round($X, 2) } }
$jour = $debut.ToString("yyyy-MM-dd", $culture)
$site = @()
$detail = @()
foreach ($v in @($programmes | ForEach-Object { $_.valeurs })) {
    $tous = @($lus[$v.id] | Where-Object { $null -ne $_ })
    $ligne = [ordered]@{
        id = $v.id; titre = $v.titre; etat = $(if ($tous) { "mesuré" } else { "non mesuré" })
        valeur = $null; unite = $v.unite; scene = $v.scene; reglage = $v.reglage
        machine = $id; date = $jour; commit = $commit; ancienne_valeur = $null
        ancienne_source = $v.source; passages = @($tous | ForEach-Object { [math]::Round($_, 3) }); remarques = @($echecs[$v.id] | Where-Object { $_ })
    }
    if ($tous) {
        $valeur = Arrondi (Mediane $tous)
        $avant = $v.avant
        if ($avants[$v.id]) { $avant = Arrondi (Mediane $avants[$v.id]) }
        $ligne.valeur = $valeur
        $ligne.ancienne_valeur = $avant
        if (-not $v.interne) {
            $m = [ordered]@{ titre = $v.titre; machine = $id; valeur = $valeur; unite = $v.unite }
            if ($null -ne $avant) { $m.avant = $avant }
            $m.sens = $(if ($v.unite -eq "ms" -or $v.unite -eq "Ko/s") { "bas" } else { "haut" })
            $m.phrase = $v.phrase
            $m.techno = $v.techno
            if ($v.reglage) { $m.reglage = $v.reglage }
            $m.decimales = $(if ($valeur -ge 100 -or $valeur -eq [math]::Floor($valeur)) { 0 } elseif ($valeur -ge 10) { 1 } else { 2 })
            $site += $m
        }
    }
    $detail += $ligne
}
$resume = $machine.processeur
if ($carte) { $resume = (@($resume, ($carte -replace " \(.*$", "")) | Where-Object { $_ }) -join ", " }
$fiche = [ordered]@{
    id = $id
    nom = $(if ($Portable) { "Portable modeste" } else { "PC puissant" })
    detail = $resume
    reglage = "Qualité $($noms[$niveaux[0]]) ou $($noms[$niveaux[1]]), 1080p"
}
Ecrire "$Sortie/perfs.json" ([ordered]@{ mesure_le = $jour; machines = @($fiche); mesures = @($site) })
Ecrire "$Sortie/perfs-detail.json" ([ordered]@{
        date = $debut.ToString("s", $culture); commit = $commit; commit_jeu = $jeuCommit
        machine = $machine; carte_utilisee = $carte; sur_batterie = $batterie; programmes_en_marche = $occupe
        minutes_compilation = $compile; minutes_total = [math]::Round(((Get-Date) - $debut).TotalMinutes, 1)
        mesures = @($detail)
    })
$rates = @($detail | Where-Object { $_.etat -ne "mesuré" })
Write-Host "`n$($detail.Count - $rates.Count) valeurs mesurées sur $($detail.Count), en $([math]::Round(((Get-Date) - $debut).TotalMinutes, 1)) min"
foreach ($r in $rates) { Write-Host "non mesuré : $($r.titre), $($r.reglage) ($($r.remarques -join ' ; '))" }
Write-Host "Résultats : $Sortie"
