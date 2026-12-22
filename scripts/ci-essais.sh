#!/usr/bin/env bash
# Tous les tests du workspace, en deux passages (voir docs/ci.md, « Deux passages ») :
#   scripts/ci-essais.sh charge   tout sauf les tests chronométrés, sur tous les cœurs
#   scripts/ci-essais.sh calme    les tests chronométrés : la machine doit être au calme
#   scripts/ci-essais.sh          les deux, l'un après l'autre
# Les arguments suivants vont à cargo-nextest (`--locked`, `-p server`…).
set -euo pipefail
cd "$(dirname "$0")/.."

passage="${1:-tout}"
[ "$#" -eq 0 ] || shift

# Le premier passage est l'exact contraire du second : un test est forcément dans l'un des deux.
config=.config/nextest.toml
filtre="$(sed -n "s/^default-filter = '\(.*\)'$/\1/p" "$config")"
if [ -z "$filtre" ] || [ "$(grep -cF "'$filtre'" "$config")" -ne 2 ]; then
  echo "ERREUR : dans $config, le filtre des tests chronométrés doit être le même, mot pour mot," >&2
  echo "dans profile.default.overrides et dans default-filter du profil ci-calme." >&2
  exit 1
fi

charge() {
  echo "==> Tests, sauf les chronométrés"
  cargo nextest run --workspace --profile ci -E "not ($filtre)" "$@"
}
calme() {
  echo "==> Tests chronométrés (machine au calme)"
  cargo nextest run --workspace --profile ci-calme "$@"
}

case "$passage" in
  charge) charge "$@" ;;
  calme) calme "$@" ;;
  tout)
    # Un échec du premier passage n'empêche pas le second : tous les tests cassés d'un coup.
    code=0
    charge "$@" || code=$?
    calme "$@" || code=$?
    exit "$code"
    ;;
  *)
    echo "Passage « $passage » inconnu : charge, calme ou tout." >&2
    exit 2
    ;;
esac
