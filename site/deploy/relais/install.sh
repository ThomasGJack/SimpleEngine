#!/usr/bin/env bash
# Installe, met à jour ou retire le relais des parties entre amis (phase 215) sur le dédié.
#
#   cargo build --profile dist --target x86_64-unknown-linux-musl \
#     -p se_invite --features relay --bin serelais
#   sudo bash site/deploy/relais/install.sh target/x86_64-unknown-linux-musl/dist/serelais
#   sudo bash site/deploy/relais/install.sh --retirer
#
# Ne touche QU'À : l'utilisateur se-relais, /opt/se-relais, /var/lib/se-relais, l'unité
# se-relais.service, la règle 4700/udp d'ufw s'il est actif, et le bloc « /relais » du fichier
# Caddy du site : le reste de ce fichier est gardé tel qu'il est sur le serveur. Il est vérifié
# avant d'être rechargé, sinon l'ancien est remis.
#
# La clé /var/lib/se-relais/serelais.key fait partie de l'adresse du relais : la perdre oblige à
# changer l'adresse dans tous les jeux. --retirer la garde.
set -euo pipefail

ICI="$(cd "$(dirname "$0")" && pwd)"
OPT=/opt/se-relais
UNITE=/etc/systemd/system/se-relais.service
CADDY="${SE_CADDY_SITE:-/etc/caddy/sites/se.simplegames.fr.caddy}"
CADDYFILE="${SE_CADDYFILE:-/etc/caddy/Caddyfile}"
PORT=4700

# Écrit sur la sortie le fichier Caddy sans le bloc, ou avec le bloc à jour.
caddy_reecrit() {
  awk -v bloc="$1" '
    /^\t# Relais des parties entre amis/ { saute = 1 }
    saute { if ($0 == "\t}") fin = 1; else if (fin && $0 == "") { saute = fin = 0 }; next }
    /^\t# Données en direct/ && bloc != "" {
      while ((getline ligne < bloc) > 0) print ligne
      pose = 1
    }
    { print }
    END { if (bloc != "" && !pose) exit 3 }
  ' "$CADDY"
}

caddy_change() {
  local nouveau ancien
  nouveau="$(mktemp)"; ancien="$(mktemp)"
  caddy_reecrit "$1" > "$nouveau" || {
    echo "repère « Données en direct » introuvable dans $CADDY : fichier laissé tel quel" >&2
    return 1
  }
  cmp -s "$nouveau" "$CADDY" && return 0
  cp "$CADDY" "$ancien"
  # cat, et non mv : le propriétaire et les droits du fichier restent.
  cat "$nouveau" > "$CADDY"
  if caddy validate --config "$CADDYFILE" >/dev/null 2>&1 && systemctl reload caddy; then
    echo "Caddy rechargé"
  else
    cat "$ancien" > "$CADDY"
    echo "configuration Caddy refusée : l'ancienne est remise" >&2
    return 1
  fi
}

ufw_actif() { command -v ufw >/dev/null && LC_ALL=C ufw status | grep -q '^Status: active'; }

[ "$(id -u)" = 0 ] || { echo "lancer en root (sudo)" >&2; exit 1; }

if [ "${1:-}" = "--retirer" ]; then
  caddy_change ""
  if ufw_actif; then ufw delete allow "$PORT/udp" || true; fi
  systemctl disable --now se-relais 2>/dev/null || true
  rm -f "$UNITE" "$OPT/serelais"
  systemctl daemon-reload
  echo "relais retiré ; sa clé reste dans /var/lib/se-relais"
  exit 0
fi

BINAIRE="${1:?chemin du programme serelais manquant (ou --retirer)}"
[ -f "$BINAIRE" ] || { echo "programme « $BINAIRE » introuvable" >&2; exit 1; }
if ! systemctl is-active --quiet se-relais \
  && { ss -Hltn "sport = :$PORT"; ss -Hlun "sport = :$PORT"; } | grep -q .; then
  echo "le port $PORT est déjà pris par un autre programme : rien n'a été installé" >&2
  exit 1
fi

id se-relais >/dev/null 2>&1 \
  || useradd --system --home-dir "$OPT" --shell /usr/sbin/nologin se-relais
install -d -m 0755 "$OPT"
install -m 0755 "$BINAIRE" "$OPT/serelais.nouveau"
mv "$OPT/serelais.nouveau" "$OPT/serelais"
install -m 0644 "$ICI/se-relais.service" "$UNITE"
systemctl daemon-reload
systemctl enable --quiet se-relais
systemctl restart se-relais

pret=""
for _ in $(seq 20); do
  if ss -Hlun "sport = :$PORT" | grep -q . && ss -Hltn "sport = :$PORT" | grep -q .; then
    pret=1
    break
  fi
  sleep 0.5
done
[ -n "$pret" ] || { echo "se-relais ne répond pas : journalctl -u se-relais" >&2; exit 1; }

if ufw_actif; then
  ufw allow "$PORT/udp" comment 'SimpleEngine relais' >/dev/null
else
  echo "ufw absent ou inactif : vérifier que le pare-feu laisse entrer $PORT/udp"
fi
caddy_change "$ICI/bloc.caddy"
echo "relais installé ; son adresse à mettre dans un jeu :"
journalctl -u se-relais -o cat --no-pager | grep '^relay = ' | tail -n 1
