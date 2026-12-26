# Phase 173, départage du 26/12. Exécutable de la branche chore/essai-lumiere-173d.
param([string]$Exe, [string]$Out = "E:\se-173\mesures-d")
New-Item -ItemType Directory -Force $Out | Out-Null
$scenes = "rue_mouillee_nuit,verre,exterieur_soleil,salle_lampes"
$common = "--size", "1920x1080", "--settle", "60", "--start", "game", "--samples", "16", "--bounces", "32", "--scenes", $scenes
$variants = "aucun", "noaim", "aimone"
# Le pilote compile les programmes, les trois en parallèle ; ces temps ne comptent pas.
$jobs = foreach ($v in $variants) {
    $env:SE_ESSAI = $v
    Start-Process -PassThru -NoNewWindow -FilePath $Exe -ArgumentList ($common + @("--json", "$Out\prep-$v.json")) -RedirectStandardOutput "$Out\prep-$v.txt" -RedirectStandardError "$Out\prep-$v.err"
}
$jobs | Wait-Process
foreach ($turn in 1, 2) {
    foreach ($v in $variants) {
        $env:SE_ESSAI = $v
        & $Exe @common --json "$Out\$v-$turn.json" 2>&1 | ForEach-Object { "$_" } | Set-Content -Encoding utf8 "$Out\$v-$turn.txt"
        "== $v $turn"
        Select-String "$Out\$v-$turn.txt" -Pattern '^\| [a-z]|clairage ultra|rreur' | ForEach-Object { $_.Line }
    }
}
Remove-Item Env:SE_ESSAI
