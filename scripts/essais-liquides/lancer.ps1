# Essai jetable : prix de chaque morceau de la couleur d'une flaque, sur la vraie carte.
# .\scripts\essais-liquides\lancer.ps1 -Banc <chemin de banc_ecoulement.exe> -Sortie <fichier>
param([Parameter(Mandatory)][string]$Banc, [Parameter(Mandatory)][string]$Sortie)
"" | Set-Content $Sortie
foreach ($v in "rien", "ciel_marche", "sans_ciel", "sans_astres", "sans_recherche", "sans_soleil",
    "sans_ciel_ni_recherche", "presque_rien", "specialise", "specialise_presque_rien", "plat", "rien") {
    "== $v" | Add-Content $Sortie
    $env:SE_ESSAI = Join-Path $PSScriptRoot "$v.txt"
    & $Banc --beside 4 --check 2 --only vingt 2>&1 | ForEach-Object { "$_" } | Add-Content $Sortie
}
Remove-Item Env:SE_ESSAI
