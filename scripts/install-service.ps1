# Service Windows du serveur SimpleEngine (phase 40).
#
# Installe le serveur comme tâche planifiée « au démarrage » exécutée par le compte
# SYSTEM, relancée automatiquement en cas d'arrêt (le binaire `server` n'est pas un
# service Windows natif : la tâche planifiée évite une dépendance supplémentaire).
#
#   powershell -ExecutionPolicy Bypass -File scripts\install-service.ps1 `
#       -Binary target\release\server.exe -GameDir assets
#   powershell -File scripts\install-service.ps1 -Uninstall
#   powershell -File scripts\install-service.ps1 -DryRun -Binary … -GameDir …
#
# À lancer dans un PowerShell administrateur. Après `update` ou un redémarrage planifié
# le serveur sort (code 75) et la tâche le relance (RestartCount) avec --restore.
param(
    [string]$Binary = "target\release\server.exe",
    [string]$GameDir = "assets",
    [string]$Prefix = "$env:ProgramData\SimpleEngine",
    [int]$Port = 5000,
    [string]$Name = "SimpleEngine",
    [string]$Extra = "",
    [switch]$Uninstall,
    [switch]$DryRun
)
$ErrorActionPreference = "Stop"

function Step([string]$Text, [scriptblock]$Action) {
    if ($DryRun) { Write-Host "[dry-run] $Text" } else { Write-Host $Text; & $Action }
}

if ($Uninstall) {
    Step "Arrêt et suppression de la tâche « $Name »" {
        Stop-ScheduledTask -TaskName $Name -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $Name -Confirm:$false -ErrorAction SilentlyContinue
    }
    Write-Host "Tâche supprimée ; fichiers et sauvegardes gardés dans $Prefix"
    exit 0
}

if (-not (Test-Path $Binary)) {
    throw "binaire « $Binary » introuvable (cargo build --release -p server)"
}
# Même règle que l'option --game du serveur : server.seserver, serveur.seserver ou le seul présent.
$configs = @(Get-ChildItem $GameDir -Filter "*.seserver" -File -ErrorAction SilentlyContinue | ForEach-Object Name)
if ($configs.Count -eq 0) {
    $present = (Get-ChildItem $GameDir -ErrorAction SilentlyContinue | ForEach-Object Name) -join ", "
    throw "aucun fichier .seserver dans « $GameDir » ; fichiers présents : $present"
}
if ($configs.Count -gt 1 -and $configs -notcontains "server.seserver" -and $configs -notcontains "serveur.seserver") {
    throw "plusieurs .seserver dans « $GameDir » ($($configs -join ', ')) : nommer « serveur.seserver » celui à lancer"
}

$bin = Join-Path $Prefix "bin"
$game = Join-Path $Prefix "game"
$data = Join-Path $Prefix "data"
Step "Copie vers $Prefix" {
    New-Item -ItemType Directory -Force -Path $bin, $data | Out-Null
    Stop-ScheduledTask -TaskName $Name -ErrorAction SilentlyContinue
    Copy-Item $Binary (Join-Path $bin "server.exe") -Force
    if (Test-Path $game) { Remove-Item $game -Recurse -Force }
    Copy-Item $GameDir $game -Recurse
}

$exe = Join-Path $bin "server.exe"
$arguments = "--headless --game `"$game`" --port $Port --save-dir `"$data\save`" " +
    "--restore --update-exit --health-file `"$data\health.json`" $Extra"
Step "Tâche planifiée « $Name » : $exe $arguments" {
    $action = New-ScheduledTaskAction -Execute $exe -Argument $arguments -WorkingDirectory $data
    $trigger = New-ScheduledTaskTrigger -AtStartup
    $settings = New-ScheduledTaskSettingsSet -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1) `
        -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
    $principal = New-ScheduledTaskPrincipal -UserId "SYSTEM" -RunLevel Highest
    Register-ScheduledTask -TaskName $Name -Action $action -Trigger $trigger -Settings $settings `
        -Principal $principal -Force | Out-Null
    Start-ScheduledTask -TaskName $Name
}
Step "Pare-feu : port UDP $Port ouvert" {
    if (-not (Get-NetFirewallRule -DisplayName $Name -ErrorAction SilentlyContinue)) {
        New-NetFirewallRule -DisplayName $Name -Direction Inbound -Protocol UDP -LocalPort $Port -Action Allow | Out-Null
    }
}
Write-Host "Serveur installé (tâche « $Name », port UDP $Port). Désinstaller : -Uninstall"
