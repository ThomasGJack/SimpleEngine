#!/usr/bin/env bash
# Publie les pages de docs/wiki/ sur le wiki GitHub (voir publish-wiki.ps1 pour la première fois).
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
git clone https://github.com/ThomasGJack/SimpleEngine.wiki.git "$tmp"
rm -f "$tmp"/*.md
cp docs/wiki/*.md "$tmp/"
# Les images des pages : https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/…
rm -rf "$tmp/images"
cp -r docs/wiki/images "$tmp/"
cd "$tmp"
git add -A
if git diff --cached --quiet; then
  echo "Wiki déjà à jour."
  exit 0
fi
# set -e arrête le script si le commit (identité git manquante) ou le push échoue.
git commit -m "Wiki : synchronisation depuis docs/wiki"
git push
echo "Wiki publié : https://github.com/ThomasGJack/SimpleEngine/wiki"
