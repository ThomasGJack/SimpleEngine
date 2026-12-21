#!/usr/bin/env bash
# Contrôle de performance (phase 63) : compare la scène de 1000 sprites à la référence
# de cette machine. Première exécution : crée la référence.
# Usage : ./scripts/perf-check.sh [seuil en %, défaut 25]
set -euo pipefail
cd "$(dirname "$0")/.."
threshold="${1:-25}"
ref="perf/baseline-$(uname -s)-$(uname -m).seperf"
if [ -f "$ref" ]; then
    cargo run --release -q -p client --example perf_bench -- --check "$ref" --threshold "$threshold"
else
    mkdir -p perf
    cargo run --release -q -p client --example perf_bench -- --out "$ref"
    echo "référence créée : $ref (relancer le script pour comparer)"
fi
