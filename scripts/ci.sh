#!/usr/bin/env bash
# CI locale SimpleEngine : format, lint, build, tests.
# Usage : ./scripts/ci.sh  (depuis n'importe quel dossier du dépôt)
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> cargo fmt --check"
cargo fmt --all -- --check
echo "==> cargo clippy -D warnings"
cargo clippy --workspace --all-targets -- -D warnings
# Le navigateur compile autrement : une erreur qui lui est propre échappe aux autres étapes.
if rustup target list --installed 2>/dev/null | grep -qx wasm32-unknown-unknown; then
  echo "==> cargo clippy (navigateur)"
  cargo clippy -p se_web --target wasm32-unknown-unknown -- -D warnings
else
  echo "==> navigateur non vérifié : rustup target add wasm32-unknown-unknown"
fi
echo "==> cargo build"
cargo build --workspace
# Les tests écrivent des centaines de dossiers : ils vont dans un dossier à part, effacé à la
# fin, au lieu de remplir le dossier temporaire du système (1,7 Go en une journée).
TMPDIR="$(mktemp -d)"
export TMPDIR
trap 'rm -rf -- "${TMPDIR:?}"' EXIT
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
