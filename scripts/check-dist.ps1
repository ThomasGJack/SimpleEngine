# Vérifie qu'un exe distribué ne dépend que de DLL présentes sur tout Windows 10/11
# (+ steam_api64.dll livrée à côté), puis le lance en headless.
# Usage : .\scripts\check-dist.ps1 -Exe dist\SimpleDemo\game\SimpleDemo.exe
param([Parameter(Mandatory = $true)][string]$Exe)
$ErrorActionPreference = "Stop"

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = $null
if (Test-Path $vswhere) {
    $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($vs) { $dumpbin = Get-ChildItem "$vs\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Select-Object -Last 1 }
}
if ($dumpbin) {
    $deps = & $dumpbin.FullName /nologo /dependents $Exe | Where-Object { $_ -match '^\s+\S+\.dll\s*$' } | ForEach-Object { $_.Trim() }
    Write-Host "DLL importées : $($deps -join ', ')"
    # Interdit : CRT dynamique (VCRUNTIME*, MSVCP*, ucrtbase*) => exigerait le Redistributable VC++.
    $bad = $deps | Where-Object { $_ -match '^(vcruntime|msvcp|ucrtbase|api-ms-win-crt)' -or $_ -match 'rust' }
    if ($bad) { Write-Host "ECHEC : dépendances non distribuables : $($bad -join ', ')" -ForegroundColor Red; exit 1 }
    $local = Split-Path $Exe
    $missing = $deps | Where-Object { $_ -notmatch '^(api-ms-|ext-ms-)' } | Where-Object {
        -not (Test-Path (Join-Path $local $_)) -and -not (Test-Path (Join-Path "$env:SystemRoot\System32" $_))
    }
    if ($missing) { Write-Host "ECHEC : DLL introuvables : $($missing -join ', ')" -ForegroundColor Red; exit 1 }
} else {
    Write-Host "dumpbin introuvable (Visual Studio Build Tools) : vérification des DLL sautée" -ForegroundColor Yellow
}

if (-not (Test-Path (Join-Path (Split-Path $Exe) "dxcompiler.dll"))) {
    Write-Host "ECHEC : dxcompiler.dll absente, le jeu ne marcherait pas sans pilote Vulkan" -ForegroundColor Red; exit 1
}

Write-Host "==> lancement headless (40 ticks)"
$p = Start-Process -FilePath $Exe -ArgumentList "--headless", "--ticks", "40", "--fast" -Wait -PassThru -NoNewWindow
if ($p.ExitCode -ne 0) {
    $log = Join-Path $env:LOCALAPPDATA ("SimpleEngine\" + [IO.Path]::GetFileNameWithoutExtension($Exe) + "\last_error.txt")
    if (Test-Path $log) { Get-Content $log }
    Write-Host "ECHEC : l'exe distribué s'arrête avec le code $($p.ExitCode)" -ForegroundColor Red; exit 1
}
Write-Host "Exe distribué OK" -ForegroundColor Green
