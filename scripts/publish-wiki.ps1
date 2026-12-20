# Publie les pages de docs/wiki/ sur le wiki GitHub de SimpleEngine.
# Le wiki GitHub est un dépôt Git à part (SimpleEngine.wiki.git). Avant la toute première
# publication, crée une page quelconque sur https://github.com/ThomasGJack/SimpleEngine/wiki
# (bouton « Create the first page ») : GitHub crée alors ce dépôt.
# Usage : .\scripts\publish-wiki.ps1
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$tmp = Join-Path $env:TEMP "simpleengine-wiki"
if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
git clone https://github.com/ThomasGJack/SimpleEngine.wiki.git $tmp
if ($LASTEXITCODE -ne 0) { Write-Host "Clone impossible : crée d'abord la première page du wiki sur GitHub." -ForegroundColor Red; exit 1 }
Get-ChildItem $tmp -Filter *.md | Remove-Item
Copy-Item docs\wiki\*.md $tmp
Push-Location $tmp
git add -A
git commit -m "Wiki : synchronisation depuis docs/wiki"
if ($LASTEXITCODE -eq 0) { git push } else { Write-Host "Wiki déjà à jour." }
Pop-Location
Write-Host "Wiki publié : https://github.com/ThomasGJack/SimpleEngine/wiki" -ForegroundColor Green
