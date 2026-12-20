#!/usr/bin/env bash
# Publie les pages de docs/wiki/ sur le wiki GitHub (voir publish-wiki.ps1 pour la première fois).
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
git clone https://github.com/ThomasGJack/SimpleEngine.wiki.git "$tmp"
rm -f "$tmp"/*.md
cp docs/wiki/*.md "$tmp/"
cd "$tmp"
git add -A
if git commit -m "Wiki : synchronisation depuis docs/wiki"; then git push; else echo "Wiki déjà à jour."; fi
echo "Wiki publié : https://github.com/ThomasGJack/SimpleEngine/wiki"
