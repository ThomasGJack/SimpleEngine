#!/usr/bin/env bash
# Build de distribution (Linux, pour tester) : même pipeline que build-release.ps1.
# Usage : ./scripts/build-release.sh [projet.seproj] [options sebuild…]
set -euo pipefail
cd "$(dirname "$0")/.."
project="${1:-demo.seproj}"
shift || true
cargo run --release -p se_build --bin sebuild -- "$project" "$@"
