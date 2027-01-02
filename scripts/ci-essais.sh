#!/usr/bin/env bash
# Tous les tests du workspace, en deux passages (voir docs/ci.md, « Deux passages ») :
#   scripts/ci-essais.sh charge   tout sauf les tests chronométrés, sur tous les cœurs
#   scripts/ci-essais.sh calme    les tests chronométrés : la machine doit être au calme
#   scripts/ci-essais.sh rejouer  les tests ratés des deux passages, un par un, machine libre
#   scripts/ci-essais.sh          tout, l'un après l'autre
#   scripts/ci-essais.sh compiler seulement compiler ce que les passages lanceront
# SE_PART=3/10 : seulement la troisième de dix parts, pour plusieurs machines à la fois. Chacune ne
# compile que ses programmes d'essai (scripts/ci-parts.py).
# Les arguments suivants vont à cargo-nextest (`--locked`, `-p server`…).
set -euo pipefail
cd "$(dirname "$0")/.."

passage="${1:-tout}"
[ "$#" -eq 0 ] || shift

# Le premier passage est l'exact contraire du second : un test est forcément dans l'un des deux.
config=.config/nextest.toml
filtre="$(tr -d '\r' <"$config" | sed -n "s/^default-filter = '\(.*\)'$/\1/p")"
if [ -z "$filtre" ] || [ "$(grep -cF "'$filtre'" "$config")" -ne 2 ]; then
  echo "ERREUR : dans $config, le filtre des tests chronométrés doit être le même, mot pour mot," >&2
  echo "dans profile.default.overrides et dans default-filter du profil ci-calme." >&2
  exit 1
fi

# Un test qui joue une partie au rythme de l'horloge échoue au hasard sur une machine chargée : il
# doit être dans le second passage. (`server` et `se_net` y sont d'office.)
oublies=""
while IFS= read -r fichier; do
  nom="$(basename "$fichier" .rs)"
  case "$filtre" in *"binary($nom)"*) ;; *) oublies="$oublies $fichier" ;; esac
done < <(grep -lE 'until_next_tick' crates/*/tests/*.rs | grep -vE '^crates/(server|net)/')
if [ -n "$oublies" ]; then
  echo "ERREUR : tests en temps réel absents du filtre des tests chronométrés de $config :" >&2
  echo "$oublies" >&2
  exit 1
fi

# nextest écrit ses rapports dans le `target` du dépôt, même quand CARGO_TARGET_DIR est ailleurs.
rapports="target/nextest"

# Les parts réunies font exactement la suite entière : chaque programme d'essai n'est que dans une.
SE_PART="${SE_PART:-1/1}"
if [[ ! "$SE_PART" =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]] || [ "${BASH_REMATCH[1]}" -gt "${BASH_REMATCH[2]}" ]; then
  echo "ERREUR : SE_PART vaut « $SE_PART », il faut une part et leur nombre, comme 2/4." >&2
  exit 2
fi
parts="${BASH_REMATCH[2]}"
choix=()
partage=()
if [ "$parts" -gt 1 ]; then
  # Une part sans test chronométré n'est pas une erreur.
  partage=(--no-tests pass)
  lignes="$(scripts/ci-parts.py "$SE_PART")"
  while IFS= read -r ligne; do
    case "$ligne" in
      --partition | slice:*) partage+=("$ligne") ;;
      *) choix+=("$ligne") ;;
    esac
  done <<<"$lignes"
fi
# Au-delà de 10 tests ratés sur toute la suite, ce n'est plus la charge de la machine.
rates_max=$(((10 + parts - 1) / parts))

compiler() {
  echo "==> Compilation des tests"
  cargo nextest run --workspace --no-run ${choix[@]+"${choix[@]}"} "$@"
}
# nextest n'écrit aucun rapport quand il n'a rien à lancer.
rapport_vide() {
  [ -s "$1" ] || { mkdir -p "$(dirname "$1")" && echo '<testsuites></testsuites>' >"$1"; }
}
charge() {
  # Le dossier target du PC fixe reste d'une CI à l'autre : ne jamais relire un ancien rapport.
  rm -f "$rapports/ci/junit.xml"
  echo "==> Tests, sauf les chronométrés"
  cargo nextest run --workspace --profile ci -E "not ($filtre)" ${choix[@]+"${choix[@]}"} ${partage[@]+"${partage[@]}"} "$@"
  rapport_vide "$rapports/ci/junit.xml"
}
calme() {
  rm -f "$rapports/ci-calme/junit.xml"
  echo "==> Tests chronométrés (machine au calme)"
  cargo nextest run --workspace --profile ci-calme ${choix[@]+"${choix[@]}"} ${partage[@]+"${partage[@]}"} "$@"
  rapport_vide "$rapports/ci-calme/junit.xml"
}

# Un test raté parce que la machine était chargée ne doit pas coûter une CI entière. Chaque raté est
# rejoué une fois, seul. Raté de nouveau : la CI est rouge. Réussi : elle passe, et le test est
# signalé, car il dépend de la charge ou échoue par moments.
rejouer() {
  local rapport liste="" nombre=0 classe nom
  for rapport in "$rapports/ci/junit.xml" "$rapports/ci-calme/junit.xml"; do
    if [ ! -s "$rapport" ]; then
      echo "ERREUR : $rapport absent, un passage n'est pas allé au bout." >&2
      return 1
    fi
    while IFS=$'\t' read -r classe nom; do
      [ -n "$nom" ] || continue
      nombre=$((nombre + 1))
      liste="${liste:+$liste | }(binary_id(=$classe) & test(=$nom))"
      echo "::warning title=Test raté, rejoué seul::$classe $nom"
      echo "- Test raté, rejoué seul : \`$classe $nom\`" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
    done < <(tr -d '\r' <"$rapport" | awk '
      /<testcase / {
        nom = $0; sub(/.*<testcase name="/, "", nom); sub(/".*/, "", nom)
        classe = $0; sub(/.* classname="/, "", classe); sub(/".*/, "", classe)
      }
      /<(failure|error)[ >\/]/ { if (nom != "") print classe "\t" nom; nom = "" }')
  done
  if [ "$nombre" -eq 0 ]; then
    # Un passage en échec sans test raté : compilation cassée, nextest arrêté…
    case "${SE_PASSAGES:-}" in
      *failure*) echo "ERREUR : un passage a échoué sans test raté dans son rapport." >&2; return 1 ;;
    esac
    echo "Aucun test raté."
    return 0
  fi
  if [ "$nombre" -gt "$rates_max" ]; then
    echo "ERREUR : $nombre tests ratés, ce n'est pas la charge de la machine." >&2
    return 1
  fi
  echo "==> $nombre test(s) raté(s), rejoué(s) un par un"
  cargo nextest run --workspace --profile default --no-fail-fast --retries 0 -j 1 -E "$liste" ${choix[@]+"${choix[@]}"} "$@"
}

case "$passage" in
  compiler) compiler "$@" ;;
  charge) charge "$@" ;;
  calme) calme "$@" ;;
  rejouer) rejouer "$@" ;;
  tout)
    # Un échec d'un passage n'empêche pas la suite : tous les tests cassés d'un coup.
    SE_PASSAGES=""
    charge "$@" || SE_PASSAGES="failure"
    calme "$@" || SE_PASSAGES="failure"
    rejouer "$@"
    ;;
  *)
    echo "Passage « $passage » inconnu : compiler, charge, calme, rejouer ou tout." >&2
    exit 2
    ;;
esac
