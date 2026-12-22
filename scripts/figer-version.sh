#!/usr/bin/env bash
# Phase 157 : à lancer avant de publier une version (voir docs/compatibilite.md).
# Fige l'API publique et les projets d'exemple de la version du workspace : les versions
# suivantes devront continuer à les ouvrir, à les jouer et à les compiler.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
temoin="tests/temoins/$version"
if [ -e "$temoin" ] || [ -e "crates/compat/api/$version.json" ]; then
  echo "la version $version est déjà figée : augmenter « version » dans Cargo.toml" >&2
  exit 1
fi
if ! git diff --quiet HEAD -- assets examples demo.seproj; then
  echo "des exemples ne sont pas commités : les commiter avant de figer" >&2
  exit 1
fi
echo "==> projets témoins : $temoin"
mkdir -p "$temoin"
# Le kit de marque et les poids NeDO ne servent à aucun exemple, sauf les icônes.
git archive HEAD demo.seproj examples assets \
  | tar x -C "$temoin" --exclude=assets/branding --exclude=assets/nedo
git archive HEAD assets/branding/png/icone | tar x -C "$temoin"
echo "==> API publique : crates/compat/api/$version.json"
SE_FREEZE_API=1 cargo test -p server --test public_api
echo "==> relecture des témoins"
cargo test -p server --test temoins
echo "version $version figée ; commiter $temoin et crates/compat/api/$version.json"
