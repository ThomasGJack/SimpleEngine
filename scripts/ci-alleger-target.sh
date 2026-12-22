#!/usr/bin/env bash
# Retire d'un dossier target tout ce qui vient de nos crates, et garde les dépendances compilées.
# Usage : scripts/ci-alleger-target.sh DOSSIER_TARGET
# Nos crates changent à chaque lot : les garder remplit le disque (ou le cache de GitHub) sans
# rien accélérer. Les dépendances ne changent qu'avec Cargo.lock : elles valent la peine.
set -euo pipefail
target="${1:?dossier target absent}"
cd "$(dirname "$0")/.."

if [ ! -f "$target/CACHEDIR.TAG" ]; then
  echo "« $target » n'est pas un dossier target de Cargo : rien n'est retiré."
  exit 0
fi

# Compatible avec le vieux bash de macOS (3.2) : ni `mapfile`, ni options propres à GNU.
nous=()
while IFS= read -r nom; do
  nous+=("$nom")
done < <(git ls-files -z '*Cargo.toml' | xargs -0 sed -n 's/^name = "\([^"]*\)".*/\1/p' | tr -d '\r' | sort -u)
[ "${#nous[@]}" -gt 0 ] || { echo "Aucun crate trouvé dans le dépôt." >&2; exit 1; }

# Un profil (debug, release, dist, <cible>/dist…) est un dossier qui contient `.cargo-lock` ou
# `build/` ; ses paquets sont dans build/<paquet>/<empreinte>/.
while IFS= read -r build; do
  profil="$(dirname "$build")"
  for nom in "${nous[@]}"; do
    rm -rf -- "${build:?}/${nom:?}"
  done
  rm -rf -- "${profil:?}/incremental"
  # Exécutables et bibliothèques finals, recopiés par Cargo depuis build/.
  find "$profil" -maxdepth 1 -type f ! -name '.cargo-lock' -delete
done < <(find "$target" -maxdepth 4 -type d -name build -not -path '*/build/*')
du -sh "$target"
