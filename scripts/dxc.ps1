# Compilateur de shaders de Microsoft (DXC), livre avec l'editeur et les jeux Windows : sans pilote
# Vulkan, le moteur passe par DirectX 12, et celui que Windows fournit (FXC) refuse nos shaders.
# Telecharge le paquet officiel de Microsoft, verifie son empreinte et en sort la DLL.
# Usage : .\scripts\dxc.ps1 [-Out target\dxc]
param([string]$Out = "")
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
# Changer de version : refaire l'empreinte, puis les textes crates\build\data\licences\textes\dxc-*.txt.
$version = "1.9.2609.5"
$packageHash = "73cfa082245918c2cc1ec6740250eb7377e83a757b3b3a3e16e0d71535bfbfc3"
$dllHash = "0689e2fee0a1c9df8662a59680469f24e2a3ad7ce6bbbcc9284f7a83172bfc59"

if ($Out -eq "") { $Out = Join-Path $PSScriptRoot "..\target\dxc" }
$dll = Join-Path $Out "dxcompiler.dll"
if ((Test-Path $dll) -and ((Get-FileHash $dll -Algorithm SHA256).Hash -eq $dllHash)) { exit 0 }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$package = Join-Path $Out "dxc.zip"
$url = "https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.dxc/$version/microsoft.direct3d.dxc.$version.nupkg"
Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $package
if ((Get-FileHash $package -Algorithm SHA256).Hash -ne $packageHash) {
    Write-Host "ECHEC : empreinte inattendue pour $url" -ForegroundColor Red; exit 1
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $package).Path)
try {
    $entry = $zip.GetEntry("build/native/bin/x64/dxcompiler.dll")
    $target = Join-Path (Resolve-Path $Out).Path "dxcompiler.dll"
    [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $target, $true)
} finally { $zip.Dispose() }
Remove-Item $package
if ((Get-FileHash $dll -Algorithm SHA256).Hash -ne $dllHash) {
    Write-Host "ECHEC : empreinte inattendue pour $dll" -ForegroundColor Red; exit 1
}
Write-Host "DXC $version : $dll"
exit 0
