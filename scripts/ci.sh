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
# Phase 103 : cargo-nextest lance tous les tests de tous les binaires en parallèle
# (`cargo install cargo-nextest --locked`) ; sinon repli sur `cargo test`.
if cargo nextest --version >/dev/null 2>&1; then
  echo "==> cargo nextest run"
  cargo nextest run --workspace
  echo "==> cargo test --doc"
  cargo test --workspace --doc
else
  echo "==> cargo test (installer cargo-nextest pour aller plus vite)"
  cargo test --workspace
fi
echo "CI locale OK"
