# Phase 173, mesure finale. -Exe : version livrée. -Base : banc-essai-b.exe, -Trace : orig.wgsl (fin de la 151).
param([string]$Exe, [string]$Base, [string]$Trace, [string]$Out = "E:\se-173\mesures-e")
New-Item -ItemType Directory -Force $Out | Out-Null
$three = "rue_mouillee_nuit,verre,exterieur_soleil,salle_lampes"
$common = "--size", "1920x1080", "--settle", "60", "--start", "game", "--bounces", "32"
# Le pilote compile les programmes ; ces temps ne comptent pas.
Remove-Item Env:SE_TRACE -ErrorAction SilentlyContinue
$a = Start-Process -PassThru -NoNewWindow $Exe ($common + @("--samples", "16", "--scenes", $three, "--json", "$Out\prep.json")) -RedirectStandardOutput "$Out\prep.txt" -RedirectStandardError "$Out\prep.err"
$env:SE_TRACE = $Trace
$b = Start-Process -PassThru -NoNewWindow $Base ($common + @("--samples", "16", "--scenes", $three, "--json", "$Out\prep-base.json")) -RedirectStandardOutput "$Out\prep-base.txt" -RedirectStandardError "$Out\prep-base.err"
$a, $b | Wait-Process
function Bench($name, $program, $more) {
    if ($program -eq $Base) { $env:SE_TRACE = $Trace } else { Remove-Item Env:SE_TRACE -ErrorAction SilentlyContinue }
    & $program @common @more --json "$Out\$name.json" 2>&1 | ForEach-Object { "$_" } | Set-Content -Encoding utf8 "$Out\$name.txt"
    "== $name"
    Select-String "$Out\$name.txt" -Pattern '^\| [a-z]|clairage ultra|rreur' | ForEach-Object { $_.Line }
}
foreach ($turn in 1, 2, 3) {
    Bench "base-$turn" $Base @("--samples", "16", "--scenes", $three)
    Bench "final-$turn" $Exe @("--samples", "16", "--scenes", $three)
}
# Ecarts : chaque programme face à sa propre référence.
Bench "ecarts-final" $Exe @("--samples", "4096", "--references", "$Out\refs")
Bench "ecarts-base" $Base @("--samples", "4096", "--references", "$Out\refs-base")
Remove-Item Env:SE_TRACE -ErrorAction SilentlyContinue
