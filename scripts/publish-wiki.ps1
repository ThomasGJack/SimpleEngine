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
# Les images des pages : https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/…
if (Test-Path "$tmp\images") { Remove-Item -Recurse -Force "$tmp\images" }
Copy-Item -Recurse docs\wiki\images $tmp
Push-Location $tmp
git add -A
git diff --cached --quiet
if ($LASTEXITCODE -eq 0) { Write-Host "Wiki déjà à jour."; Pop-Location; exit 0 }
git commit -m "Wiki : synchronisation depuis docs/wiki"
if ($LASTEXITCODE -ne 0) {
  Write-Host "Commit impossible : configure git une fois avec user.name et user.email (voir docs/depot.md)." -ForegroundColor Red
  Pop-Location; exit 1
}
git push
if ($LASTEXITCODE -ne 0) {
  Write-Host "Push refusé : vérifie l'authentification (git config --global credential.helper manager)." -ForegroundColor Red
  Pop-Location; exit 1
}
Pop-Location
Write-Host "Wiki publié : https://github.com/ThomasGJack/SimpleEngine/wiki" -ForegroundColor Green
