#!/usr/bin/env bash
# Fabrique l'installeur SimpleEngine pour Linux (même pipeline que package-installer.ps1).
# Usage : ./scripts/package-installer.sh [version] [dossier_de_sortie]
set -euo pipefail
cd "$(dirname "$0")/.."
version="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
out="${2:-dist}"
case "$(uname -m)" in
  aarch64|arm64) target="linux-arm64" ;;
  *) target="linux-x64" ;;
esac
echo "==> SimpleEngine $version ($target)"
# « sebuild --cargo » : cargo, sans les chemins personnels de cette machine dans les binaires.
cargo build --release --locked -p se_build --bin sebuild
cp target/release/sebuild target/sebuild-paquet
target/sebuild-paquet --cargo build --release --locked -p editor -p client -p server
# À part : l’installeur ne doit pas recevoir le modèle « Jeu de voiture » (et le moteur avec).
target/sebuild-paquet --cargo build --release --locked -p installer
# Runtime des jeux : le bouton « Build » de l'éditeur installé le copie, sans Rust.
target/sebuild-paquet --cargo build --profile dist --locked -p client --no-default-features
# Serveur compilé d'après de vraies parties (scripts/serveur-guide.sh), s'il a été fabriqué avant.
if [ -f target/serveur-guide/server ]; then
  install -m 0755 target/serveur-guide/server target/release/server
else
  echo "attention : target/serveur-guide absent, serveur compilé sans profil" >&2
fi
target/sebuild-paquet --check target/release/{editor,client,server,simpleengine-setup} target/dist/client

stage="$out/SimpleEngine-$version-$target"
rm -rf "$stage"
mkdir -p "$stage/bin/runtime" "$stage/tools"
for b in editor client server; do cp "target/release/$b" "$stage/bin/$b"; done
cp target/dist/client "$stage/bin/runtime/client"
# Le hub, pour qu'une mise à jour remplace aussi celui déjà installé.
cp target/release/simpleengine-setup "$stage/bin/"
# Runtime Android (phase 147), fabriqué avant par « sebuild --android-runtime target/android-runtime »
# sur une machine qui a le NDK. Sans lui, l'éditeur installé ne construit pas de jeu Android.
if [ -d target/android-runtime ]; then
  cp -r target/android-runtime "$stage/bin/runtime/android"
else
  echo "attention : target/android-runtime absent, installeur sans build Android" >&2
fi
# Moteur pour navigateur (phase 214), fabriqué avant par « scripts/moteur-navigateur.sh ». Sans lui,
# l'éditeur installé ne publie pas de jeu.
if [ -d target/moteur-navigateur ]; then
  cp -r target/moteur-navigateur "$stage/bin/runtime/navigateur"
else
  echo "attention : target/moteur-navigateur absent, installeur sans le bouton « Publier »" >&2
fi
cp -r assets examples "$stage/"
cp -r tools/blender "$stage/tools/blender"
cp LICENSE EXCEPTION-JEUX.md TRADEMARK.md README.md CHANGELOG.md demo.seproj "$stage/"
target/sebuild-paquet --licences editeur "$stage/LICENCES-TIERS.txt"

target/release/simpleengine-setup --pack "$stage" --version "$version" --target "$target" --out "$out"
echo "Installeur prêt : $out/SimpleEngine-Setup-$version-$target"
