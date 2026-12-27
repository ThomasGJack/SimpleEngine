#!/usr/bin/env bash
# Fabrique l'archive du serveur d'équipe : programme, serveur de jeu des essais, client
# navigateur des démos, installeur et licences.
# Le programme est lié à musl, sans bibliothèque du système : il se lance sur tout Linux x86_64.
# Demande : musl-tools (musl-gcc) et `rustup target add x86_64-unknown-linux-musl`.
# Le serveur de jeu, lui, demande une glibc aussi récente que celle de cette machine.
# Le client navigateur demande wasm-bindgen et `rustup target add wasm32-unknown-unknown`.
# SE_SERVEUR_JEU=chemin : le prendre déjà compilé, au lieu de le compiler.
# SE_CLIENT_WEB=dossier : le client navigateur déjà construit par `sebuild --web`.
# Usage : ./scripts/package-equipe.sh [version] [dossier_de_sortie]
set -euo pipefail
cd "$(dirname "$0")/.."
version="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
out="${2:-dist}"
target=x86_64-unknown-linux-musl
cargo build --release --locked -p se_build --bin sebuild
cp target/release/sebuild target/sebuild-paquet
target/sebuild-paquet --cargo build --profile dist --locked --target "$target" -p se_team --features server
target/sebuild-paquet --check "target/$target/dist/se_team"

game="${SE_SERVEUR_JEU:-}"
if [ -z "$game" ]; then
  target/sebuild-paquet --cargo build --release --locked -p server
  game=target/release/server
fi

web="${SE_CLIENT_WEB:-}"
if [ -z "$web" ]; then
  web=target/equipe-web
  target/sebuild-paquet --web --out "$web"
fi

stage="$(mktemp -d)"
trap 'rm -rf "${stage:?}"' EXIT
install -m 0755 "target/$target/dist/se_team" scripts/equipe.sh "$stage/"
install -m 0755 "$game" "$stage/server"
install -m 0644 LICENSE TRADEMARK.md "$stage/"
target/sebuild-paquet --licences equipe "$stage/LICENCES-TIERS.txt"
# Le reste du dossier sert à héberger un seul jeu ; ici, chaque démo a sa page.
mkdir -p "$stage/web/assets"
install -m 0644 "$web"/{se_web.js,se_web_bg.wasm,LICENCES.txt} "$stage/web/"
cp -r "$web/assets/fonts" "$stage/web/assets/"
gzip -9 -n -k "$stage/web/se_web.js" "$stage/web/se_web_bg.wasm"
mkdir -p "$out"
archive="$out/SimpleEngine-Equipe-$version-linux-x64.tar.gz"
tar -czf "$archive" --owner=0 --group=0 --numeric-owner -C "$stage" .
# À côté, le script que la commande d'installation télécharge.
install -m 0755 scripts/equipe.sh "$out/equipe.sh"
echo "Serveur d'équipe prêt : $archive"
