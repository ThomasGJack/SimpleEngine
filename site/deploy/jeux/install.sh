#!/usr/bin/env bash
# Installe ou met à jour le service de publication des jeux (phase 214) sur le dédié.
#
#   cargo build --release -p se_publish --features server --bin se_publish
#   bash scripts/moteur-navigateur.sh
#   sudo bash site/deploy/jeux/install.sh target/release/se_publish target/moteur-navigateur \
#     jeux.exemple.fr [autre-adresse…]
#
# La première adresse est écrite dans les liens ; les autres mènent aux mêmes jeux. Toutes doivent
# déjà pointer vers cette machine : Caddy demande leurs certificats.
#
# Ne touche QU'À : l'utilisateur se-jeux, /opt/se-jeux, /var/lib/se-jeux, /etc/se-jeux.env,
# /root/se-jeux-moderation, l'unité se-jeux.service et /etc/caddy/sites/se-jeux.caddy (validé,
# sinon l'ancien est remis). Relancer le script garde les jeux, les limites et la clé.
#
# Tout retirer : supprimer /etc/caddy/sites/se-jeux.caddy puis « systemctl reload caddy » ;
# « systemctl disable --now se-jeux » ; supprimer l'unité, /etc/se-jeux.env, /opt/se-jeux,
# /root/se-jeux-moderation, et /var/lib/se-jeux (les jeux publiés) en dernier.
set -euo pipefail

BINAIRE="${1:?chemin du programme se_publish manquant}"
MOTEUR="${2:?dossier du moteur pour navigateur manquant}"
ADRESSE="${3:?adresse publique manquante}"
shift 2
ICI="$(cd "$(dirname "$0")" && pwd)"
OPT=/opt/se-jeux
DATA=/var/lib/se-jeux
CLE=/root/se-jeux-moderation
CADDY=/etc/caddy/sites/se-jeux.caddy
PORT=7960

[ "$(id -u)" = 0 ] || { echo "lancer en root (sudo)" >&2; exit 1; }
[ -f "$BINAIRE" ] || { echo "programme « $BINAIRE » introuvable" >&2; exit 1; }
[ -f "$MOTEUR/se_page.wasm.gz" ] || { echo "moteur « $MOTEUR » incomplet" >&2; exit 1; }
for nom in "$@"; do
  [[ "$nom" =~ ^[a-z0-9.-]+$ ]] || { echo "adresse « $nom » refusée : un nom seul, sans https://" >&2; exit 1; }
done
if ! systemctl is-active --quiet se-jeux && ss -Hltn "sport = :$PORT" | grep -q .; then
  echo "le port $PORT est déjà pris par un autre programme : rien n'a été installé" >&2
  exit 1
fi

id se-jeux >/dev/null 2>&1 \
  || useradd --system --home-dir "$OPT" --shell /usr/sbin/nologin se-jeux
install -d -m 0755 "$OPT"
install -m 0755 "$BINAIRE" "$OPT/se_publish.nouveau"
install -d -m 0700 -o se-jeux -g se-jeux "$DATA"
# Le moteur est lu par l'utilisateur du service : une copie à lui, le temps de la ranger.
COPIE="$(mktemp -d)"
trap 'rm -rf "$COPIE"' EXIT
cp "$MOTEUR"/* "$COPIE/"
chown -R se-jeux:se-jeux "$COPIE"
runuser -u se-jeux -- "$OPT/se_publish.nouveau" --root "$DATA" --moteur "$COPIE"
[ -f "$DATA/service.toml" ] \
  || install -m 0600 -o se-jeux -g se-jeux "$ICI/service.toml" "$DATA/service.toml"
if [ ! -f "$DATA/moderation.json" ]; then
  # Une clé refaite fermerait la page de relecture à qui a l'ancienne : la première fois seulement.
  (umask 077; runuser -u se-jeux -- "$OPT/se_publish.nouveau" --root "$DATA" --moderation \
    | tail -n 1 > "$CLE")
  [ -s "$CLE" ] || { echo "clé de modération non créée" >&2; exit 1; }
fi
mv "$OPT/se_publish.nouveau" "$OPT/se_publish"
echo "ADRESSE=https://$ADRESSE" > /etc/se-jeux.env

install -m 0644 "$ICI/se-jeux.service" /etc/systemd/system/se-jeux.service
systemctl daemon-reload
systemctl enable --quiet se-jeux
systemctl restart se-jeux
pret=
for _ in $(seq 20); do
  if curl -fsS -o /dev/null "http://127.0.0.1:$PORT/regles" 2>/dev/null; then pret=1; break; fi
  sleep 0.5
done
[ -n "$pret" ] || { echo "se-jeux ne répond pas : journalctl -u se-jeux" >&2; exit 1; }

ANCIEN=""
if [ -f "$CADDY" ]; then ANCIEN="$COPIE/caddy"; cp "$CADDY" "$ANCIEN"; fi
noms="$(printf '%s, ' "$@")"
sed "s/@ADRESSES@/${noms%, }/" "$ICI/jeux.caddy" > "$CADDY"
chmod 0644 "$CADDY"
if caddy validate --config /etc/caddy/Caddyfile >/dev/null 2>&1; then
  systemctl reload caddy
else
  echo "configuration Caddy invalide : retour à l'ancienne" >&2
  if [ -n "$ANCIEN" ]; then cp "$ANCIEN" "$CADDY"; else rm -f "$CADDY"; fi
  exit 1
fi
echo "se-jeux répond sur https://$ADRESSE ; clé de modération dans $CLE, page /relecture"
