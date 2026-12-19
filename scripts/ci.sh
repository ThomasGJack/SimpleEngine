#!/usr/bin/env bash
# CI locale SimpleEngine : format, lint, build, tests.
# Usage : ./scripts/ci.sh  (depuis n'importe quel dossier du dépôt)
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> cargo fmt --check"
cargo fmt --all -- --check
echo "==> cargo clippy -D warnings"
cargo clippy --workspace --all-targets -- -D warnings
echo "==> cargo build"
cargo build --workspace
echo "==> cargo test"
cargo test --workspace
echo "CI locale OK"
