#!/usr/bin/env bash
# Installation du serveur SimpleEngine sur Linux avec un service systemd (phase 40).
#
# Usage (en root, idempotent : relancer = mise à jour) :
#   sudo ./scripts/deploy-linux.sh --binary target/release/server --game-dir assets
#   ./scripts/deploy-linux.sh --dry-run --binary … --game-dir …   # affiche sans rien faire
#
# Options :
#   --binary F        binaire `server` compilé (obligatoire)
#   --game-dir D      dossier du jeu côté serveur : son .seserver, ses scènes, ses ressources (obligatoire)
#   --prefix D        dossier d'installation (défaut /opt/simpleengine)
#   --port N          port UDP du jeu (défaut 5000)
#   --user NOM        utilisateur système (défaut simpleengine)
#   --service NOM     nom du service systemd (défaut simpleengine)
#   --systemd-dir D   dossier des unités (défaut /etc/systemd/system)
#   --extra "ARGS"    options supplémentaires du serveur (ex. "--backup-every 60")
#   --no-start        installe sans (re)démarrer le service
#   --dry-run         affiche chaque commande sans l'exécuter
#
# Le service tourne avec --update-exit : après `update` ou un redémarrage planifié, le
# serveur sort (code 75) et systemd le relance avec --restore (monde sauvegardé relu).
set -euo pipefail

BINARY="" GAME_DIR="" PREFIX="/opt/simpleengine" PORT=5000 RUN_USER="simpleengine"
SERVICE="simpleengine" SYSTEMD_DIR="/etc/systemd/system" EXTRA="" START=1 DRY=0

die() { echo "deploy-linux : $*" >&2; exit 1; }
run() {
  if [ "$DRY" = 1 ]; then printf '[dry-run]'; printf ' %q' "$@"; echo; else "$@"; fi
}

while [ $# -gt 0 ]; do
  case "$1" in
    --binary) BINARY="${2:-}"; shift 2 ;;
    --game-dir) GAME_DIR="${2:-}"; shift 2 ;;
    --prefix) PREFIX="${2:-}"; shift 2 ;;
    --port) PORT="${2:-}"; shift 2 ;;
    --user) RUN_USER="${2:-}"; shift 2 ;;
    --service) SERVICE="${2:-}"; shift 2 ;;
    --systemd-dir) SYSTEMD_DIR="${2:-}"; shift 2 ;;
    --extra) EXTRA="${2:-}"; shift 2 ;;
    --no-start) START=0; shift ;;
    --dry-run) DRY=1; shift ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) die "option inconnue « $1 » ; options : --binary --game-dir --prefix --port --user --service --systemd-dir --extra --no-start --dry-run" ;;
  esac
done

[ -n "$BINARY" ] || die "--binary manquant (binaire server compilé : cargo build --release -p server)"
[ -f "$BINARY" ] || die "binaire « $BINARY » introuvable"
[ -n "$GAME_DIR" ] || die "--game-dir manquant (dossier assets du jeu, avec son .seserver)"
# Même règle que l'option --game du serveur : server.seserver, serveur.seserver ou le seul présent.
if [ ! -f "$GAME_DIR/server.seserver" ] && [ ! -f "$GAME_DIR/serveur.seserver" ]; then
  FOUND=$(find "$GAME_DIR" -maxdepth 1 -name '*.seserver' 2>/dev/null | wc -l)
  [ "$FOUND" -le 1 ] || die "« $GAME_DIR » contient $FOUND fichiers .seserver : nommer « serveur.seserver » celui à lancer"
fi
[ -n "$(find "$GAME_DIR" -maxdepth 1 -name '*.seserver' 2>/dev/null)" ] || die "aucun fichier .seserver dans « $GAME_DIR » ; fichiers présents : $(ls "$GAME_DIR" 2>/dev/null | tr '\n' ' ')"
case "$PORT" in ''|*[!0-9]*) die "--port invalide : « $PORT » (entier attendu)" ;; esac

if [ "$DRY" = 0 ] && [ "$(id -u)" != 0 ] && [ "$PREFIX" = /opt/simpleengine ]; then
  die "lancer en root (sudo), ou choisir --prefix / --systemd-dir accessibles, ou --dry-run"
fi

HAVE_SYSTEMD=0
command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ] && HAVE_SYSTEMD=1

# Utilisateur système (ignoré hors root : installation de test dans un préfixe).
if [ "$(id -u)" = 0 ] || [ "$DRY" = 1 ]; then
  if ! id "$RUN_USER" >/dev/null 2>&1; then
    run useradd --system --home-dir "$PREFIX/data" --shell /usr/sbin/nologin "$RUN_USER"
  fi
fi

run mkdir -p "$PREFIX/bin" "$PREFIX/game" "$PREFIX/data"
# Copie atomique : le binaire en service n'est jamais à moitié écrit.
run install -m 0755 "$BINARY" "$PREFIX/bin/server.new"
run mv -f "$PREFIX/bin/server.new" "$PREFIX/bin/server"
run rm -rf "$PREFIX/game.new"
run cp -r "$GAME_DIR" "$PREFIX/game.new"
run rm -rf "$PREFIX/game"
run mv "$PREFIX/game.new" "$PREFIX/game"
if [ "$(id -u)" = 0 ]; then run chown -R "$RUN_USER:" "$PREFIX/data"; fi

UNIT="$SYSTEMD_DIR/$SERVICE.service"
UNIT_TEXT="[Unit]
Description=Serveur de jeu SimpleEngine ($SERVICE)
After=network-online.target postgresql.service
Wants=network-online.target

[Service]
Type=simple
User=$RUN_USER
WorkingDirectory=$PREFIX/data
# Linux reprend tout de suite les gros blocs rendus (128 Kio et plus) : sans cela, un serveur
# qui tourne longtemps garde de la mémoire dont il ne se sert plus.
Environment=MALLOC_MMAP_THRESHOLD_=131072
EnvironmentFile=-$PREFIX/server.env
ExecStart=$PREFIX/bin/server --headless --game $PREFIX/game --port $PORT --save-dir $PREFIX/data/save --restore --update-exit --health-file $PREFIX/data/health.json $EXTRA
Restart=always
RestartSec=2
# SIGTERM : le serveur enregistre joueurs et monde avant de s'arrêter (60 s au plus).
KillSignal=SIGTERM
TimeoutStopSec=60
# Code 75 = fin normale après une mise à jour : relance immédiate.
SuccessExitStatus=75
NoNewPrivileges=true
ProtectSystem=full
ProtectHome=true
PrivateTmp=true
ReadWritePaths=$PREFIX/data

[Install]
WantedBy=multi-user.target
"
run mkdir -p "$SYSTEMD_DIR"
if [ "$DRY" = 1 ]; then
  echo "[dry-run] écrirait $UNIT :"; echo "$UNIT_TEXT"
else
  printf '%s' "$UNIT_TEXT" > "$UNIT"
fi

if [ "$HAVE_SYSTEMD" = 1 ] && [ "$SYSTEMD_DIR" = /etc/systemd/system ]; then
  run systemctl daemon-reload
  run systemctl enable "$SERVICE"
  if [ "$START" = 1 ]; then run systemctl restart "$SERVICE"; fi
  echo "service « $SERVICE » installé ; journal : journalctl -u $SERVICE -f"
else
  echo "unité écrite dans $UNIT (systemd absent ou dossier de test : service non démarré)"
fi
echo "serveur installé dans $PREFIX (port UDP $PORT)"
