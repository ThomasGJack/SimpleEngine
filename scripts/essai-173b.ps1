# ESSAI 173 (ne va dans aucun lot), second passage : programme de la lumière ultra allégé de ce que
# la scène n'a pas. Même programme `banc_ecart_lumiere` que le premier passage, rien à recompiler.
# -Only : nom d'une mesure (pour préparer les shaders de chacune avant de mesurer).
param([string]$Out = "E:\se-173\mesures-b", [string]$Only = "", [int]$Samples = 16)
New-Item -ItemType Directory -Force $Out | Out-Null
$exe = Join-Path $PSScriptRoot "..\target\release\examples\banc_ecart_lumiere.exe"
$orig = Join-Path $PSScriptRoot "essai-173\orig.wgsl"
$light = Join-Path $PSScriptRoot "essai-173\leger.wgsl"
$b = "nomove,nosnow"
$street = "$b,noclear,nomaps,nopattern,nocoat"
$tries = @(
    @("lot26", $orig, "", "rue_mouillee_nuit,verre,exterieur_soleil,salle_lampes"),
    @("leger-rue", $light, $street, "rue_mouillee_nuit"),
    @("leger-verre", $light, "$b,nolamp,noglow,nomaps,nocoat", "verre"),
    @("leger-exterieur", $light, "$b,nolamp,noglow,nopattern", "exterieur_soleil"),
    @("leger-salle", $light, $street, "salle_lampes"),
    @("sans-lumiere-des-rebonds", $light, "$street,nobouncelight", "rue_mouillee_nuit,salle_lampes"),
    @("lot26-2", $orig, "", "rue_mouillee_nuit,verre,exterieur_soleil,salle_lampes")
)
foreach ($t in $tries) {
    if ($Only -and $t[0] -ne $Only) { continue }
    $env:SE_TRACE = $t[1]
    $env:SE_ESSAI = $t[2]
    $file = Join-Path $Out "$($t[0]).txt"
    & $exe --scenes $t[3] --size 1920x1080 --samples $Samples --settle 60 --start game 2>&1 |
        ForEach-Object { "$_" } | Set-Content -Encoding utf8 $file
    "== $($t[0])"
    Select-String -Path $file -Pattern '^\| [a-z]|clairage ultra|erreur' | ForEach-Object { $_.Line }
}
