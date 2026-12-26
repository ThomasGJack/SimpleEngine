# ESSAI 173 (ne va dans aucun lot) : temps de la lumière ultra sur la RTX, une piste à la fois.
# Usage : powershell -File scripts\essai-173.ps1 -Out E:\se-173\mesures
param([string]$Out = "E:\se-173\mesures", [int]$Samples = 16)
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $Out | Out-Null
$exe = Join-Path $PSScriptRoot "..\target\release\examples\banc_ecart_lumiere.exe"
$scenes = "rue_mouillee_nuit,verre,exterieur_soleil,salle_lampes"
$off = '{\"ray_tracing\":{\"path_single_shadow\":false}}'
$on = '{\"ray_tracing\":{\"path_single_shadow\":true}}'
# Le départ est mesuré au début et à la fin : l'écart entre les deux donne le bruit de la mesure.
$tries = @(
    @("depart", "", $off), @("sans-lumiere", "nolight", $off), @("ombre-unique", "", $on),
    @("lampe-avant", "case", $off), @("trajet-libre", "clear", $off), @("reflet-vitre", "mirror", $off),
    @("sans-cache", "", '{\"ray_tracing\":{\"path_cache\":false}}'),
    @("sans-cache-tout", "case,clear,mirror", '{\"ray_tracing\":{\"path_cache\":false,\"path_single_shadow\":true}}'),
    @("tout", "case,clear,mirror", $on), @("depart-2", "", $off)
)
foreach ($t in $tries) {
    $env:SE_ESSAI = $t[1]
    $file = Join-Path $Out "$($t[0]).txt"
    & $exe --scenes $scenes --size 1920x1080 --samples $Samples --settle 60 --start game --set $t[2] *> $file
    "== $($t[0])"
    Select-String -Path $file -Pattern '^\|  ?[a-z]|rayons|bruitage|erreur' | ForEach-Object { $_.Line }
}
