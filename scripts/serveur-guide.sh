#!/usr/bin/env bash
# Compile le serveur d'après de vraies parties (PGO) : un premier serveur note ce qu'il fait le plus
# souvent, puis le compilateur s'en sert. Même simulation, tick 6 à 9 % plus court.
# Le profil ne sert qu'au système qui l'a fait, et seulement au serveur : il n'a rien vu du rendu.
# Deux compilations complètes, à part, sans toucher à target/release.
# Usage : ./scripts/serveur-guide.sh DOSSIER    (Linux, ou Git Bash sous Windows)
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:?dossier de sortie attendu}"
mkdir -p "$out" target/guide
out="$(cd "$out" && pwd)"
unset CARGO_TARGET_DIR
base="${RUSTFLAGS:-}"
exe=""
ici="$(pwd)"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    exe=".exe"
    ici="$(pwd -W)"
    base="$base -C target-feature=+crt-static"
    ;;
esac
travail="$ici/target/guide"
rustup component add llvm-tools
outils="$(rustc --print target-libdir)/../bin"

cargo build --release --locked -p se_build --bin sebuild
cp "target/release/sebuild$exe" "target/guide/sebuild$exe"

rm -rf target/guide/brut target/guide/parties
RUSTFLAGS="$base -Cprofile-generate=$travail/brut" \
  "target/guide/sebuild$exe" --cargo build --release --locked -p server --target-dir target/guide/note
# Les macros, observées elles aussi pendant la compilation, n'apprennent rien sur le jeu.
rm -rf target/guide/brut
# 30 secondes de jeu chacune : ville vivante, village 3D, carte 2D.
port=5960
jouer() {
  echo "==> partie : $*"
  "target/guide/note/release/server$exe" --headless --no-database --no-admin-web --bind 127.0.0.1 \
    --port "$port" --save-dir target/guide/parties --ticks 600 "$@"
  port=$((port + 10))
}
jouer --config assets/ville_rp.seserver
jouer --config assets/server3d.seserver --bots 60
jouer --config assets/server.seserver --bots 200
"$outils/llvm-profdata$exe" merge -sparse -o "$travail/serveur.profdata" "$travail/brut"
rm -rf target/guide/note target/guide/brut

RUSTFLAGS="$base -Cprofile-use=$travail/serveur.profdata" \
  "target/guide/sebuild$exe" --cargo build --release --locked -p server --target-dir target/guide/final
"target/guide/sebuild$exe" --check "target/guide/final/release/server$exe"
cp "target/guide/final/release/server$exe" "$out/server$exe"
echo "Serveur prêt : $out/server$exe"
