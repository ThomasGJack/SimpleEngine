#!/usr/bin/env bash
# Tableau de fidélité (phase 192) : le moteur comparé à toutes ses références.
# Usage : ./scripts/fidelite.sh            mode court, tous les jours
#         ./scripts/fidelite.sh --full --page docs/fidelite.md     avant une version
set -euo pipefail
cd "$(dirname "$0")/.."
cargo run --release -q -p client --example fidelite -- "$@"
