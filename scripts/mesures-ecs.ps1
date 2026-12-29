# Compare le moteur avec l'ECS d'origine et avec notre copie (vendor/bevy_ecs), sur le même code.
#
# Prouve les critères de la phase 218 : temps de compilation, vitesse, même résultat bit pour bit.
# À relancer après chaque reprise d'une nouvelle version de l'original.
#
# Les deux moteurs viennent du même commit, dans deux copies à part ; seul l'ECS change
# (scripts/ecs-origine.patch). Les passages alternent, et l'ordre change à chaque tour.
#
# Écrit dans <Dossier>/resultats : resume.txt, resultats.json et la sortie de chaque programme.
# Sortie 1 si un critère n'est pas tenu. Une étape déjà faite se relance seule avec -Etapes.
#
#   .\scripts\mesures-ecs.ps1 -Dossier E:\se-218b
param(
    [Parameter(Mandatory = $true)][string]$Dossier,
    [string]$Version = "origin/main",
    [string]$Depot = "",
    # Étapes à faire : preparer, compiler, vitesse, rejeu.
    [string[]]$Etapes = @("preparer", "compiler", "vitesse", "rejeu"),
    # Tours de mesure ; une ligne trop lente en reçoit autant de plus, et tout compte.
    [int]$Tours = 5,
    # Lancements par moteur pour confirmer une ligne de l'ECS trop lente. Sa durée change d'un
    # lancement à l'autre selon la place des données en mémoire : cinq ne suffisent pas.
    [int]$Confirmation = 40,
    # Petite taille, pour essayer le script : ses chiffres ne prouvent rien.
    [switch]$Essai,
    # Mesure même si la machine est occupée.
    [switch]$Force
)
$ErrorActionPreference = "Stop"
$culture = [Globalization.CultureInfo]::InvariantCulture
$utf8 = New-Object Text.UTF8Encoding $false
$windows = $env:OS -eq "Windows_NT"
$exe = if ($windows) { ".exe" } else { "" }
$Etapes = @($Etapes | ForEach-Object { $_ -split "," })
$limiteVitesse = 2.0
$limiteCompilation = 5.0

if (-not $Depot) { $Depot = Join-Path $PSScriptRoot ".." }
$Depot = (Resolve-Path $Depot).Path
$Dossier = [IO.Path]::GetFullPath($Dossier)
$sortie = "$Dossier/resultats"
New-Item -ItemType Directory -Force $Dossier, "$sortie/journaux" | Out-Null
$cotes = @("origine", "copie")
$debut = Get-Date

# Lance un programme, garde sa sortie dans un journal et la rend.
function Lancer([string]$Programme, [string[]]$Arguments, [string]$Ici, [string]$Journal) {
    $fichier = "$sortie/journaux/$Journal"
    $p = Start-Process -FilePath $Programme -ArgumentList $Arguments -WorkingDirectory $Ici -PassThru `
        -NoNewWindow -RedirectStandardOutput "$fichier.txt" -RedirectStandardError "$fichier.err.txt"
    # Sans cette lecture, Windows PowerShell 5.1 perd le code de sortie.
    $null = $p.Handle
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) {
        throw "$Programme $($Arguments -join ' ') : code $($p.ExitCode), voir $fichier.err.txt"
    }
    [IO.File]::ReadAllText("$fichier.txt", $utf8)
}

function Exemple([string]$Cote, [string]$Nom) { "$Dossier/cible-$Cote/release/examples/$Nom$exe" }

# Ordre des deux moteurs : il change à chaque tour, pour partager les aléas de la machine.
function Ordre([int]$Tour) { if ($Tour % 2) { @("copie", "origine") } else { $cotes } }

function Mediane([double[]]$Valeurs) {
    $t = @($Valeurs | Sort-Object)
    $m = [int][Math]::Floor($t.Count / 2)
    if ($t.Count % 2) { $t[$m] } else { ($t[$m - 1] + $t[$m]) / 2 }
}

function Nombre([double]$Valeur, [string]$Format) { $Valeur.ToString($Format, $culture) }

# Les étapes faites avant restent dans resultats.json.
$resultats = @{}
if (Test-Path "$sortie/resultats.json") {
    $ancien = [IO.File]::ReadAllText("$sortie/resultats.json", $utf8) | ConvertFrom-Json
    foreach ($p in $ancien.PSObject.Properties) { $resultats[$p.Name] = $p.Value }
}
function Garder([string]$Nom, $Valeur) {
    $resultats[$Nom] = $Valeur
    [IO.File]::WriteAllText("$sortie/resultats.json", (ConvertTo-Json $resultats -Depth 8), $utf8)
}

# --- Deux copies du même commit ---------------------------------------------------------------
if ($Etapes -contains "preparer") {
    $commit = (git -C $Depot rev-parse "$Version^{commit}")
    if ($LASTEXITCODE) { throw "version « $Version » introuvable dans $Depot (git fetch ?)" }
    foreach ($cote in $cotes) {
        $src = "$Dossier/$cote"
        if (-not (Test-Path $src)) {
            git clone --quiet --shared --no-checkout $Depot $src
            if ($LASTEXITCODE) { throw "copie du dépôt impossible vers $src" }
        }
        git -C $src checkout --quiet --force --detach $commit
        if ($LASTEXITCODE) { throw "commit $commit absent de $src" }
        if ($cote -eq "origine") {
            git -C $src apply "$PSScriptRoot/ecs-origine.patch"
            if ($LASTEXITCODE) { throw "scripts/ecs-origine.patch ne s'applique plus : le refaire" }
        }
        # Télécharge les briques d'avance : le réseau n'entre pas dans le temps de compilation.
        $null = Lancer "cargo" @("fetch") $src "briques-$cote"
        $arbre = Lancer "cargo" @("tree", "-p", "se_ecs", "--depth", "1", "--prefix", "none") $src "arbre-$cote"
        # Une comparaison de deux moteurs identiques ne prouverait rien.
        $chezNous = $arbre -match "bevy_ecs v\S+ \(.*vendor"
        if ($chezNous -ne ($cote -eq "copie")) { throw "$cote : ce n'est pas le bon ECS" }
    }
    Garder "commit" "$commit"
    Garder "essai" ([bool]$Essai)
    Write-Host "Deux copies prêtes, commit $commit"
}

if (-not $Force -and $windows) {
    $charge = Mediane @(1..5 | ForEach-Object {
            Start-Sleep -Seconds 1
            (Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average
        })
    if ($charge -gt 15) { throw "processeur occupé à $charge % : attendre, ou -Force" }
}

# --- Compilation complète, à partir de rien ---------------------------------------------------
$paquets = @("build", "--release", "-p", "server", "-p", "se_core", "--bins",
    "--example", "banc_cpu", "--example", "rejeu", "--example", "banc_ecs")
function Compiler([string]$Cote, [string]$Cible) {
    if (Test-Path $Cible) { throw "$Cible existe : une compilation chronométrée part d'un dossier neuf" }
    $env:CARGO_TARGET_DIR = $Cible
    try {
        $chrono = [Diagnostics.Stopwatch]::StartNew()
        $null = Lancer "cargo" $paquets "$Dossier/$Cote" "compilation-$(Split-Path $Cible -Leaf)"
        $secondes = $chrono.Elapsed.TotalSeconds
    }
    finally { Remove-Item Env:CARGO_TARGET_DIR }
    Write-Host "Compilation, $Cote : $(Nombre $secondes '0') s"
    $secondes
}
if ($Etapes -contains "compiler") {
    $temps = @{ origine = @(); copie = @() }
    foreach ($cote in $cotes) { $temps[$cote] += Compiler $cote "$Dossier/cible-$cote" }
    # Trop près de la limite pour une seule mesure : un second tour, dans l'autre ordre.
    if ($temps.copie[0] -gt $temps.origine[0] * 1.03) {
        foreach ($cote in Ordre 1) { $temps[$cote] += Compiler $cote "$Dossier/cible-2-$cote" }
    }
    Garder "compilation" @{ origine = $temps.origine; copie = $temps.copie }
}

# --- Vitesse ----------------------------------------------------------------------------------
# Une ligne : une durée par tour et par moteur ; on compare les médianes. Pour l'ECS, la durée d'un
# tour est celle de son passage le plus rapide.
$lignes = [ordered]@{}
function Noter([string]$Nom, [string]$Cote, [double]$Ms) {
    if (-not $lignes.Contains($Nom)) { $lignes[$Nom] = @{ origine = @(); copie = @() } }
    $lignes[$Nom][$Cote] += $Ms
}
function Valeur($Ligne, [string]$Cote) { Mediane $Ligne[$Cote] }
function Ecart($Ligne) { 100 * ((Valeur $Ligne "copie") / (Valeur $Ligne "origine") - 1) }

$ville = if ($Essai) { "--city 300 --props 20000 --walkers 500 --boxes 100 --ticks 30 --warmup 20" } else { "--props 1000000" }
$foule = if ($Essai) { "--city 300 --props 1000 --walkers 1000 --boxes 100 --lod --ticks 30 --warmup 20" } else { "--walkers 20000 --boxes 10000 --lod --props 1000" }
$bancs = @(
    @{ nom = "banc_cpu, ville"; arguments = $ville },
    @{ nom = "banc_cpu, 20 000 piétons"; arguments = $foule }
)
$filsTick = @(1, 16)
$empreintes = @{}

# Refait des lignes de l'ECS avec beaucoup de lancements courts, seuls jugés : la règle est la même
# quel que soit le résultat.
function Confirmer([string[]]$Noms) {
    $groupes = @($Noms | ForEach-Object {
            $m = [regex]::Match($_, ", (\d+) objets, (\d+) fils$")
            "$($m.Groups[1].Value) $($m.Groups[2].Value)"
        } | Select-Object -Unique)
    foreach ($nom in $Noms) { $lignes[$nom].origine = @(); $lignes[$nom].copie = @() }
    foreach ($groupe in $groupes) {
        $objets, $fils = $groupe -split " "
        # Les systèmes vides ne dépendent pas du nombre d'objets : le plus petit monde suffit.
        $monde = if ($objets -eq "0") { "1000" } else { $objets }
        for ($t = 0; $t -lt $Confirmation; $t++) {
            foreach ($cote in Ordre $t) {
                $rapport = "$sortie/journaux/confirmation-$objets-$fils-$cote-$t.json"
                $null = Lancer (Exemple $cote "banc_ecs") @("--objets", $monde, "--fils", $fils, "--out", "`"$rapport`"") `
                    "$Dossier/$cote" "confirmation-$cote"
                foreach ($l in ([IO.File]::ReadAllText($rapport, $utf8) | ConvertFrom-Json).lines) {
                    $nom = "ECS, $($l.name), $($l.objects) objets, $($l.threads) fils"
                    if ($Noms -contains $nom) { Noter $nom $cote $l.best_ms }
                }
            }
        }
    }
}

function Mesurer([string]$Quoi, [int]$Tour) {
    foreach ($cote in Ordre $Tour) {
        $src = "$Dossier/$cote"
        if ($Quoi -eq "banc_ecs") {
            $rapport = "$sortie/journaux/banc_ecs-$cote-$Tour.json"
            $a = @("--out", "`"$rapport`"")
            if ($Essai) { $a += @("--objets", "20000", "--fils", "1,4", "--passages", "3") }
            $null = Lancer (Exemple $cote "banc_ecs") $a $src "banc_ecs-$cote-$Tour"
            foreach ($l in ([IO.File]::ReadAllText($rapport, $utf8) | ConvertFrom-Json).lines) {
                Noter "ECS, $($l.name), $($l.objects) objets, $($l.threads) fils" $cote $l.best_ms
            }
        }
        elseif ($Quoi -eq "ville_rp") {
            $ticks = if ($Essai) { "40" } else { "400" }
            $texte = Lancer (Exemple $cote "rejeu") @("vitesse", "assets/ville_rp.seserver", $ticks, "16") $src "ville_rp-$cote-$Tour"
            if ($texte -notmatch "Auto\s+m\S+\s+([\d.]+) ms") { throw "rejeu vitesse : durée introuvable" }
            Noter "Ville RP, tick, 16 fils" $cote ([double]::Parse($Matches[1], $culture))
        }
        else {
            foreach ($banc in $bancs) {
                foreach ($fils in $filsTick) {
                    $nom = "$($banc.nom), $fils fils"
                    if ($Quoi -ne "banc_cpu" -and $Quoi -ne $nom) { continue }
                    $journal = "$($banc.nom -replace '[^a-z_0-9]', '')-$fils-$cote-$Tour"
                    $rapport = "$sortie/journaux/$journal.json"
                    $a = ($banc.arguments -split " ") + @("--threads", "$fils", "--out", "`"$rapport`"")
                    $null = Lancer (Exemple $cote "banc_cpu") $a $src $journal
                    $r = [IO.File]::ReadAllText($rapport, $utf8) | ConvertFrom-Json
                    Noter $nom $cote $r.tick_ms.mean
                    if (-not $empreintes[$banc.nom]) { $empreintes[$banc.nom] = @() }
                    $empreintes[$banc.nom] += "$($r.fingerprint)"
                }
            }
        }
    }
}

if ($Etapes -contains "vitesse") {
    for ($t = 0; $t -lt $Tours; $t++) {
        foreach ($quoi in "banc_ecs", "banc_cpu", "ville_rp") { Mesurer $quoi $t }
        Write-Host "Vitesse, tour $($t + 1) sur $Tours"
    }
    # Une ligne au-dessus de la limite est confirmée : l'ECS par beaucoup de lancements courts, le
    # reste par autant de tours de plus, qui comptent avec les premiers.
    $lentes = @($lignes.Keys | Where-Object { (Ecart $lignes[$_]) -gt $limiteVitesse })
    if ($lentes) {
        Write-Host "Lignes à confirmer : $($lentes -join ' ; ')"
        $petites = @($lentes | Where-Object { $_ -like "ECS,*" })
        if ($petites) { Confirmer $petites }
        $encore = @($lentes | Where-Object { $_ -notlike "ECS,*" } | ForEach-Object {
                if ($_ -like "Ville RP*") { "ville_rp" } else { $_ }
            })
        for ($t = $Tours; $t -lt 2 * $Tours; $t++) { foreach ($quoi in $encore) { Mesurer $quoi $t } }
    }
    Garder "vitesse" @($lignes.Keys | ForEach-Object {
            $l = $lignes[$_]
            [ordered]@{
                ligne = $_; origine_ms = (Valeur $l "origine"); copie_ms = (Valeur $l "copie")
                ecart = (Ecart $l); passages = @{ origine = $l.origine; copie = $l.copie }
            }
        })
    Garder "empreintes_banc_cpu" @($empreintes.Keys | ForEach-Object {
            [ordered]@{ banc = $_; valeurs = @($empreintes[$_] | Select-Object -Unique) }
        })
}

# --- Même résultat ----------------------------------------------------------------------------
if ($Etapes -contains "rejeu") {
    $parties = "$Dossier/parties"
    if (Test-Path $parties) { Remove-Item -Recurse -Force $parties }
    $zones = "demos/dernier-virage/zones"
    $scenes = @("assets/scenes/bots3d.sescene", "assets/scenes/physics_500.sescene") +
    @("avions", "casse", "eau", "electricite", "feu", "gaz", "port" | ForEach-Object { "$zones/$_/$_.sescene" })
    $ticks = if ($Essai) { "40" } else { "200" }
    $null = Lancer (Exemple "origine" "rejeu") (@("enregistrer", "`"$parties`"", $ticks) + $scenes) "$Dossier/origine" "parties"
    $texte = Lancer (Exemple "copie" "rejeu") @("rejouer", "`"$parties`"", "1,4,16") "$Dossier/copie" "rejeu"
    $rejouees = [regex]::Matches($texte, "ticks identiques").Count
    $ticks = if ($Essai) { "40" } else { "400" }
    $reference = Lancer (Exemple "origine" "rejeu") @("empreintes", "assets/ville_rp.seserver", $ticks, "4") "$Dossier/origine" "ville_rp-empreintes-origine"
    $villes = @(foreach ($fils in "1", "4", "16") {
            $texte = Lancer (Exemple "copie" "rejeu") @("empreintes", "assets/ville_rp.seserver", $ticks, $fils) "$Dossier/copie" "ville_rp-empreintes-$fils"
            [ordered]@{ fils = $fils; identique = ($texte.Length -gt 0 -and $texte -ceq $reference) }
        })
    Garder "rejeu" ([ordered]@{ parties = $scenes.Count; identiques = $rejouees; attendues = 3 * $scenes.Count; ville_rp = $villes })
}

# --- Résumé -----------------------------------------------------------------------------------
$texte = New-Object Text.StringBuilder
$rouges = 0
function Dire([string]$Ligne) { $null = $texte.AppendLine($Ligne); Write-Host $Ligne }
function Verdict([bool]$Tenu) { if ($Tenu) { "tenu" } else { $script:rouges++; "NON TENU" } }

Dire "Commit $($resultats.commit), $([Environment]::ProcessorCount) fils"
if ($resultats.essai) { Dire "ESSAI DU SCRIPT : ces chiffres ne prouvent rien." }
if ($resultats.compilation) {
    $o = Mediane $resultats.compilation.origine
    $c = Mediane $resultats.compilation.copie
    $e = 100 * ($c / $o - 1)
    Dire ("Compilation : {0} s avec l'original, {1} s avec la copie, {2} % (limite +{3}) : {4}" -f `
        (Nombre $o "0"), (Nombre $c "0"), (Nombre $e "+0.0;-0.0"), $limiteCompilation, (Verdict ($e -le $limiteCompilation)))
}
if ($resultats.vitesse) {
    Dire ""
    Dire ("{0,-72} {1,11} {2,11} {3,8}" -f "Ligne", "original", "copie", "écart")
    foreach ($l in $resultats.vitesse) {
        $marque = if ($l.ecart -gt $limiteVitesse) { "  trop lente" } else { "" }
        Dire ("{0,-72} {1,8} ms {2,8} ms {3,6} %{4}" -f $l.ligne, (Nombre $l.origine_ms "0.000"),
            (Nombre $l.copie_ms "0.000"), (Nombre $l.ecart "+0.0;-0.0"), $marque)
    }
    $pires = @($resultats.vitesse | Where-Object { $_.ecart -gt $limiteVitesse }).Count
    Dire "Vitesse : $pires ligne(s) sur $(@($resultats.vitesse).Count) au-dessus de +$limiteVitesse % : $(Verdict ($pires -eq 0))"
    $differents = @($resultats.empreintes_banc_cpu | Where-Object { @($_.valeurs).Count -ne 1 }).Count
    Dire "banc_cpu, même état final dans tous les passages : $(Verdict ($differents -eq 0))"
}
if ($resultats.rejeu) {
    $r = $resultats.rejeu
    Dire ""
    Dire "Parties rejouées : $($r.identiques) identiques sur $($r.attendues) : $(Verdict ($r.identiques -eq $r.attendues))"
    foreach ($v in $r.ville_rp) { Dire "Ville RP, $($v.fils) fils : $(Verdict $v.identique)" }
}
Dire ""
Dire "Durée : $(Nombre ((Get-Date) - $debut).TotalMinutes '0.0') min"
[IO.File]::WriteAllText("$sortie/resume.txt", $texte.ToString(), $utf8)
if ($rouges) { exit 1 }
