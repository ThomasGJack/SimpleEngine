#!/usr/bin/env bash
# Validation locale de la phase 40 : déploiement Docker depuis l'éditeur (même chemin que
# le bouton « Déployer » et l'outil MCP deploy_server), puis handshake réseau et HEALTHCHECK.
#
#   ./scripts/test-deploy-local.sh                 # image en cache (cas normal)
#   ./scripts/test-deploy-local.sh --from-scratch  # vide le cache Docker de l'image d'abord
#
# Derrière un proxy HTTPS (conteneur cloud) : SE_DEPLOY_CA_FILE=/chemin/ca.crt et
# SE_DEPLOY_BUILD_NETWORK=host. Rien n'est envoyé chez un hébergeur : tout reste local.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v docker >/dev/null || { echo "docker introuvable" >&2; exit 1; }
docker info >/dev/null 2>&1 || { echo "le démon Docker ne répond pas (dockerd lancé ?)" >&2; exit 1; }
if [ "${1:-}" = "--from-scratch" ]; then
  docker rm -f se-p40-validation >/dev/null 2>&1 || true
  docker rmi -f simpleengine-server:validation >/dev/null 2>&1 || true
  docker builder prune -af >/dev/null
fi
# Le script de déploiement Linux doit au moins passer en simulation.
cargo build -q -p server
./scripts/deploy-linux.sh --dry-run --binary target/debug/server --game-dir assets >/dev/null
cargo test -p editor --test deploy_docker -- --ignored --nocapture
