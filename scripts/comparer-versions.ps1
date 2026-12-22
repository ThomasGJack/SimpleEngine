# Compare plusieurs versions du moteur sur un jeu, étape par étape de la carte graphique.
# Chaque version est compilée dans un dossier à part, avec le même banc (`banc_jeu`) ; le dépôt
# n'est pas modifié. Les mesures alternent les versions, pour qu'une machine qui chauffe ne
# favorise personne.
# Usage : .\scripts\comparer-versions.ps1 -Versions 59fb7799,HEAD [-Jeu 59fb7799]
#         [-Scenes scenes/course.sescene] [-Qualites medium,high] [-Taille 1600x900] [-Ciel]
#   -Jeu  : version dont on prend le jeu, la même pour toutes (par défaut, la première).
#   -Ciel : mesure aussi le ciel allégé (Voûte) de la dernière version.
param(
    [Parameter(Mandatory)][string[]]$Versions,
    [string]$Jeu = "",
    [string]$Projet = "examples/dernier-virage",
    [string[]]$Scenes = @("scenes/course.sescene", "scenes/rassemblement.sescene"),
    [string[]]$Qualites = @("low", "medium", "high"),
    [string]$Taille = "1600x900",
    [int]$Images = 120,
    [int]$Passages = 2,
    [string]$Dossier = "target/comparaison",
    [switch]$Ciel
)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$racine = (Get-Location).Path
$sortie = [IO.Path]::GetFullPath((Join-Path $racine $Dossier))
New-Item -ItemType Directory -Force "$sortie/bin", "$sortie/resultats" | Out-Null
# Avec `powershell -File`, « a,b » arrive en un seul morceau.
$Versions = @($Versions -split ",")
$Scenes = @($Scenes -split ",")
$Qualites = @($Qualites -split ",")
if (-not $Jeu) { $Jeu = $Versions[0] }

# Git et cargo écrivent leur avancement sur la sortie d'erreur : seul leur code compte.
function Lancer([string]$Quoi, [scriptblock]$Action) {
    $ErrorActionPreference = "Continue"
    & $Action
    if ($LASTEXITCODE -ne 0) { throw "$Quoi : échec (code $LASTEXITCODE)" }
}
function Commit([string]$Nom) {
    $id = git rev-parse --short=8 "$Nom^{commit}"
    if ($LASTEXITCODE -ne 0) { throw "version inconnue : $Nom (git fetch d'abord ?)" }
    return $id
}
# Une copie de la version, à part du dépôt.
function Copie([string]$Id) {
    $ou = "$sortie/src-$Id"
    if (-not (Test-Path $ou)) {
        Lancer "copie de $Id" { git worktree add --detach $ou $Id } | Out-Host
    }
    return $ou
}

$banc = Join-Path $racine "crates/client/examples/banc_jeu.rs"
# Les versions d'avant le banc n'ont pas cette porte d'entrée : même appel que la leur.
$porte = @'

/// Ajouté par `scripts/comparer-versions.ps1` pour le banc.
pub fn with_offscreen_frame<T>(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    run: impl FnOnce(
        &mut OffscreenRenderer,
        &se_render::Frame3d<'_>,
    ) -> Result<T, se_render::RenderError>,
) -> Result<T> {
    offscreen_frame(renderer, size, engine, models, (None, None), (true, true), |r, _, f| run(r, &f[0]))
}
'@

$env:CARGO_TARGET_DIR = "$sortie/target"
$env:CARGO_INCREMENTAL = "0"
$ids = @($Versions | ForEach-Object { Commit $_ })
$jeuId = Commit $Jeu
try {
    foreach ($id in $ids) {
        $exe = "$sortie/bin/$id.exe"
        if (Test-Path $exe) { continue }
        $src = Copie $id
        Copy-Item $banc "$src/crates/client/examples/banc_jeu.rs" -Force
        $vue = "$src/crates/client/src/view3d.rs"
        $texte = [IO.File]::ReadAllText($vue)
        if (-not $texte.Contains("fn with_offscreen_frame")) {
            $texte += $porte
        }
        # Avant sa correction, cet appel recalculait les nuages à chaque image mesurée.
        $texte = $texte.Replace("look_up(models, &camera, (0.0, false))", "look_up(models, &camera, (0.0, continuous))")
        [IO.File]::WriteAllText($vue, $texte)
        Write-Host "== compilation de $id"
        Push-Location $src
        try {
            Lancer "compilation de $id" { cargo build --release -q -p client --example banc_jeu }
        } finally { Pop-Location }
        Copy-Item "$sortie/target/release/examples/banc_jeu.exe" $exe
    }
    $projetIci = "$(Copie $jeuId)/$Projet"
    for ($passage = 1; $passage -le $Passages; $passage++) {
        foreach ($scene in $Scenes) {
            foreach ($id in $ids) {
                $nom = [IO.Path]::GetFileNameWithoutExtension($scene)
                $fichier = "$sortie/resultats/$nom-$id-$passage.txt"
                Write-Host "== $nom, $id, passage $passage"
                Lancer "mesure de $id" {
                    & "$sortie/bin/$id.exe" --project $projetIci --scene $scene `
                        --quality ($Qualites -join ",") --size $Taille --frames $Images > $fichier
                }
                Select-String -Path $fichier -Pattern " : GPU " | ForEach-Object { Write-Host $_.Line }
            }
        }
    }
    if ($Ciel) {
        $src = Copie $ids[-1]
        Push-Location $src
        try {
            Lancer "mesure du ciel" {
                cargo test --release -q -p se_render --test voute -- --ignored measure_every_sky --nocapture > "$sortie/resultats/ciel-$($ids[-1]).txt"
            }
        } finally { Pop-Location }
    }
    Write-Host "Résultats : $sortie/resultats"
} finally {
    # Les copies ne gardent que la modification du banc : on les retire, les programmes restent.
    foreach ($id in ($ids + $jeuId | Select-Object -Unique)) {
        if (Test-Path "$sortie/src-$id") { git worktree remove --force "$sortie/src-$id" }
    }
}
