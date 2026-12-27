#!/usr/bin/env bash
# Installe ou met à jour la réception des rapports de l'éditeur (phase 226) sur le dédié.
#
#   cargo build --release -p se_creator --features server --bin se_creator
#   sudo bash site/deploy/rapports/install.sh target/release/se_creator
#
# Ne touche QU'À : l'utilisateur se-rapports, /opt/se-rapports, /var/lib/se-rapports,
# /root/se-rapports-jeton et l'unité se-rapports.service. L'adresse publique
# (https://se.simplegames.fr/rapports) est dans site/deploy/se.simplegames.fr.caddy.
#
# Le jeton de l'équipe est écrit dans /root/se-rapports-jeton, jamais affiché. Relancer le script
# garde les données et le jeton. Une sauvegarde de /var/lib/se-rapports ne doit pas vivre plus de
# 14 jours : c'est le délai d'effacement annoncé aux personnes.
set -euo pipefail

BINAIRE="${1:?chemin du programme se_creator manquant}"
ICI="$(cd "$(dirname "$0")" && pwd)"
OPT=/opt/se-rapports
DATA=/var/lib/se-rapports
JETON=/root/se-rapports-jeton
PORT=7950

[ "$(id -u)" = 0 ] || { echo "lancer en root (sudo)" >&2; exit 1; }
[ -f "$BINAIRE" ] || { echo "programme « $BINAIRE » introuvable" >&2; exit 1; }
if ! systemctl is-active --quiet se-rapports && ss -Hltn "sport = :$PORT" | grep -q .; then
  echo "le port $PORT est déjà pris par un autre programme : rien n'a été installé" >&2
  exit 1
fi

id se-rapports >/dev/null 2>&1 \
  || useradd --system --home-dir "$OPT" --shell /usr/sbin/nologin se-rapports
install -d -m 0755 "$OPT"
install -m 0755 "$BINAIRE" "$OPT/se_creator.nouveau"
install -d -m 0700 -o se-rapports -g se-rapports "$DATA"

if [ ! -f "$DATA/jeux.json" ]; then
  # Une inscription refaite changerait le jeton : seulement la première fois.
  (umask 077; runuser -u se-rapports -- "$OPT/se_creator.nouveau" --root "$DATA" --moteur \
    | tail -n 1 > "$JETON")
  [ -s "$JETON" ] || { echo "inscription de l'éditeur en échec" >&2; exit 1; }
fi
mv "$OPT/se_creator.nouveau" "$OPT/se_creator"

install -m 0644 "$ICI/se-rapports.service" /etc/systemd/system/se-rapports.service
systemctl daemon-reload
systemctl enable --quiet se-rapports
systemctl restart se-rapports
for _ in $(seq 20); do
  if curl -fsS -o /dev/null "http://127.0.0.1:$PORT/equipe" 2>/dev/null; then
    echo "se-rapports répond sur 127.0.0.1:$PORT ; jeton de l'équipe dans $JETON"
    exit 0
  fi
  sleep 0.5
done
echo "se-rapports ne répond pas : journalctl -u se-rapports" >&2
exit 1
