#!/usr/bin/env bash
# Construit la page des démos du site : ./scripts/demos-navigateur.sh [dossier] (target/demos).
# Demande la cible wasm32-unknown-unknown et wasm-bindgen (voir crates/build/src/web.rs).
# Essai local : python3 -m http.server -d target/demos 8080, puis http://localhost:8080/.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-target/demos}"
target="${CARGO_TARGET_DIR:-target}"

# Calcul vectoriel : tous les navigateurs qui ont WebGPU ou WebGL2 l'ont aussi. Les chemins de
# la machine ne partent pas dans le fichier publié.
RUSTFLAGS="-C target-feature=+simd128 --remap-path-prefix=$PWD=se --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo" \
  cargo build --profile web -p se_demos --target wasm32-unknown-unknown
mkdir -p "$out/images"
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section \
  --out-dir "$out" "$target/wasm32-unknown-unknown/web/se_demos.wasm"
cp crates/demos/page/*.{html,css,js} "$out/"
cp crates/demos/page/images/*.jpg "$out/images/" 2>/dev/null || true
cp assets/models/personnage_lod{0,1,2}.glb "$out/"
cargo run -p se_build --bin sebuild -- --licences demos "$out/licences.txt"

# Tailles lues par la barre de chargement : octets décompressés, et compressés sur le réseau.
{
  echo "export const TAILLES = {"
  for f in "$out"/*.wasm "$out"/*.glb; do
    echo "  \"$(basename "$f")\": { reel: $(wc -c <"$f"), reseau: $(gzip -9c "$f" | wc -c) },"
  done
  echo "};"
} >"$out/tailles.js"
du -sh "$out"
