# Phase 173, mesure finale. Depuis E:\se-173, branche phase-173-lumiere-partagee compilée.
# -Pass prepare : le pilote compile les programmes (rien à lire) ; temps ; ecarts.
param([string]$Pass = "temps", [string]$Out = "E:\se-173\mesures-c")
New-Item -ItemType Directory -Force $Out | Out-Null
$exe = "E:\se-173\target\release\examples\banc_ecart_lumiere.exe"
$set = @{ taille = '{\"ray_tracing\":{\"path_fitted\":true}}'; general = '{\"ray_tracing\":{\"path_fitted\":false}}' }
$three = "rue_mouillee_nuit,verre,exterieur_soleil,salle_lampes"
$common = "--size", "1920x1080", "--settle", "60", "--start", "game"
$runs = @(switch ($Pass) {
    "prepare" { , @("prepare", "taille", $three, 16) }
    "temps" { @("t1", "general", $three, 16), @("t2", "taille", $three, 16), @("t3", "general", $three, 16), @("t4", "taille", $three, 16) }
    "ecarts" { , @("e-taille", "taille", "", 4096) ; , @("e-general", "general", $three, 4096) }
})
foreach ($r in $runs) {
    $a = $common + @("--samples", $r[3], "--bounces", "32", "--set", $set[$r[1]], "--json", "$Out\$($r[0]).json")
    if ($r[2]) { $a += @("--scenes", $r[2]) }
    if ($Pass -eq "ecarts") { $a += @("--references", "$Out\refs") }
    & $exe @a 2>&1 | ForEach-Object { "$_" } | Set-Content -Encoding utf8 "$Out\$($r[0]).txt"
    "== $($r[0]) $($r[1])"
    Select-String "$Out\$($r[0]).txt" -Pattern '^\| [a-z]|clairage ultra|rreur' | ForEach-Object { $_.Line }
}
