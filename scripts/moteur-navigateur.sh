#!/usr/bin/env bash
# Compile le moteur d'un jeu solo pour une page web : ./scripts/moteur-navigateur.sh [dossier]
# (target/moteur-navigateur). Le dossier sert ensuite à tous les jeux : publier un jeu ne compile rien.
#
# Demande la cible wasm32-wasip1, wasm-bindgen (version de Cargo.lock) et, sous Ubuntu :
#   sudo apt install clang llvm lld wasi-libc libc++-18-dev-wasm32 libc++abi-18-dev-wasm32
# PROFIL=essai : compilation rapide, fichier plus gros. ETAPE=check : vérifie sans compiler.
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
out="${1:-target/moteur-navigateur}"
profile="${PROFIL:-web}"
page="$root/crates/page"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR_PAGE:-$root/target/page}"

# Mêmes versions que le reste du moteur.
cp Cargo.lock "$page/Cargo.lock"
cargo fetch --locked --quiet
registry="$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/ | sed -n 1p)"
version() { grep -A1 "^name = \"$1\"$" Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p' | sed -n 1p; }
stamp="$(for c in wasm-bindgen js-sys winit cpal renet2_netcode wgpu-hal; do version "$c"; done | tr '\n' ' ')4"
if [ "$(cat "$page/patched/version" 2>/dev/null)" != "$stamp" ]; then
  rm -rf "$page/patched"
  mkdir -p "$page/patched"
  for c in wasm-bindgen wasm-bindgen-macro-support js-sys winit cpal renet2_netcode wgpu-hal; do
    cp -r "$registry$c-$(version "$c")" "$page/patched/$c"
  done
  cd "$page/patched"
  # wasm-bindgen met de côté tout ce qui est WASI : ici, c'est notre page qui fournit WASI.
  grep -rl --include='*.rs' 'target_os = "wasi"' wasm-bindgen wasm-bindgen-macro-support js-sys |
    xargs sed -i 's/target_os = "wasi"/target_os = "none"/g'
  sed -i 's/all(target_family = "wasm", target_os = "unknown")/target_family = "wasm"/' winit/build.rs
  grep -rl 'target_os = "unknown"' cpal/src cpal/Cargo.toml | xargs sed -i 's/target_os = "unknown"/target_os = "wasi"/g'
  # Les types du réseau UDP existent, même si une page ne peut pas ouvrir de connexion UDP.
  sed -i 's/all(feature = "native_transport", not(target_family = "wasm"))/feature = "native_transport"/' renet2_netcode/src/lib.rs
  # WebGL2, pour les jeux 2D dans un navigateur sans WebGPU.
  sed -i 's/target_vendor = "unknown", target_os = "unknown"/target_vendor = "unknown", target_os = "wasi"/' wgpu-hal/build.rs
  echo "$stamp" >version
  cd "$root"
fi

clangxx="$(command -v clang++ clang++-18 | sed -n 1p)"
llvm="$(dirname "$(readlink -f "$(command -v wasm-ld wasm-ld-18 | sed -n 1p)")")/.."
export CC_wasm32_wasip1="${clangxx/++/}" CXX_wasm32_wasip1="$clangxx"
export AR_wasm32_wasip1="$llvm/bin/llvm-ar"
export CXXSTDLIB=static=c++ LUAU_INCLUDE_DIRS="$page/luau"
export LUAU_CXXFLAGS="-isystem $llvm/include/wasm32-wasi/c++/v1 -isystem /usr/include/wasm32-wasi/c++/v1 -isystem /usr/include/wasm32-wasi -DLUA_USE_LONGJMP=1 -mllvm -wasm-enable-sjlj -mexception-handling -fignore-exceptions"
# Calcul vectoriel : tous les navigateurs qui ont WebGPU ou WebGL2 l'ont aussi. Les chemins de la
# machine ne partent pas dans le fichier publié.
export RUSTFLAGS="-C target-feature=+simd128 --cfg tokio_unstable -L native=$llvm/lib/wasm32-wasi --remap-path-prefix=$root=se --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"

cd "$page"
if [ "${ETAPE:-}" = check ]; then
  exec cargo check --profile essai --target wasm32-wasip1 "${@:2}"
fi
cargo build --profile "$profile" --target wasm32-wasip1
cd "$root"
mkdir -p "$out"
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section \
  --out-dir "$out" "$CARGO_TARGET_DIR/wasm32-wasip1/$profile/se_page.wasm"
sed -i 's#from "wasi_snapshot_preview1"#from "./wasi.js"#' "$out/se_page.js"
# Compressé une fois pour toutes : la page le décompresse elle-même, chez n'importe quel hébergeur.
gzip -9 -n -c "$out/se_page_bg.wasm" >"$out/se_page.wasm.gz"
# Près d'un tiers plus léger, pour les navigateurs qui le lisent : le service choisit. Facultatif.
rm -f "$out/se_page.wasm.br"
if [ "$profile" = web ] && command -v node >/dev/null; then
  node -e 'const { readFileSync, writeFileSync } = require("fs"), z = require("zlib");
    const data = readFileSync(process.argv[1]), k = z.constants;
    writeFileSync(process.argv[2], z.brotliCompressSync(data, { params: {
      [k.BROTLI_PARAM_QUALITY]: 11, [k.BROTLI_PARAM_LGWIN]: 24, [k.BROTLI_PARAM_SIZE_HINT]: data.length } }));' \
    "$out/se_page_bg.wasm" "$out/se_page.wasm.br"
fi
rm "$out/se_page_bg.wasm"
cp "$page"/web/* "$out/"
du -sh "$out"
