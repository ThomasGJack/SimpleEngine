#!/usr/bin/env bash
# Le commit de fusion HEAD contient-il exactement ce que la CI de sa PR d'intégration ou de version a testé ?
# HEAD : la fusion arrivée dans main, ou la fusion d'essai que GitHub prépare pour une PR marquée prête.
# Écrit `oui=true` dans $GITHUB_OUTPUT si c'est sûr, rien sinon : la CI complète tourne alors.
# Usage : scripts/ci-deja-teste.sh [WORKFLOW], ci.yml par défaut. Appelé par le job « Contenu déjà
# testé » de ci.yml et par les builds de distribution (Windows, Linux, macOS, Android), lancés en même
# temps que la suite.
set -euo pipefail

workflow="${1:-ci.yml}"
repo="${GITHUB_REPOSITORY:?dépôt absent}"

full() {
  echo "CI complète : $1"
  exit 0
}

read -r -a parents <<<"$(git show -s --format=%P HEAD)"
[ "${#parents[@]}" -eq 2 ] || full "HEAD n'est pas une fusion de deux commits."
base="${parents[0]}"
head="${parents[1]}"

[ "$(git rev-parse 'HEAD^{tree}')" = "$(git rev-parse "$head^{tree}")" ] ||
  full "le contenu de main diffère de celui de la PR ($head)."
# La CI d'une PR teste sa fusion avec main : c'est la PR elle-même si main y était déjà.
git merge-base --is-ancestor "$base" "$head" ||
  full "main avait avancé depuis la PR."

runs="$(gh api "repos/$repo/actions/workflows/$workflow/runs?head_sha=$head&per_page=50" \
  --jq "[.workflow_runs[]
         | select(.conclusion == \"success\"
                  and (.event == \"pull_request\" or .event == \"workflow_dispatch\")
                  and .head_repository.full_name == \"$repo\"
                  and (.head_branch | startswith(\"chore/integration-lot-\") or startswith(\"chore/version-\")))] | length")" ||
  full "la liste des CI n'a pas pu être lue."
[ "$runs" -ge 1 ] 2>/dev/null || full "aucune CI réussie d'une PR d'intégration ou de version sur $head."

echo "Contenu déjà testé par la CI de la PR d'intégration ($head) : tests non refaits."
echo "oui=true" >>"${GITHUB_OUTPUT:-/dev/stdout}"
