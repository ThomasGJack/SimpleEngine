#!/usr/bin/env bash
# Installe ou met à jour le serveur d'équipe sur une machine où Caddy tient déjà le port 443.
#
#   sudo bash site/deploy/equipe/install.sh SimpleEngine-Equipe-X.Y.Z-linux-x64.tar.gz equipe.exemple.fr
#
# Ne touche QU'À ce que pose scripts/equipe.sh, à /etc/caddy/sites/simpleengine-equipe.caddy et à
# /etc/caddy/simpleengine-equipe/. Le Caddyfile principal doit importer /etc/caddy/sites/*.caddy.
# À relancer après la restauration d'une sauvegarde : le certificat de l'équipe peut changer.
#
# Reste à ouvrir à la main, dans le pare-feu : 27100 à 27109 en UDP, pour les serveurs de test.
set -euo pipefail

ARCHIVE="${1:?archive de l’équipe manquante}"
ADRESSE="${2:?adresse publique manquante, par exemple equipe.exemple.fr}"
ICI="$(cd "$(dirname "$0")" && pwd)"
DATA=/var/lib/simpleengine-equipe
PORT=8443
CERTS=/etc/caddy/simpleengine-equipe
SITE=/etc/caddy/sites/simpleengine-equipe.caddy

[ "$(id -u)" = 0 ] || { echo "lancer en root (sudo)" >&2; exit 1; }
command -v openssl >/dev/null || { echo "openssl manquant" >&2; exit 1; }
[[ "$ADRESSE" =~ ^[a-z0-9.-]+$ ]] || { echo "adresse « $ADRESSE » invalide" >&2; exit 1; }
[ -d /etc/caddy/sites ] || { echo "dossier /etc/caddy/sites introuvable" >&2; exit 1; }
if [ ! -f "$SITE" ] && grep -rqsF "$ADRESSE" /etc/caddy/sites /etc/caddy/Caddyfile; then
  echo "l'adresse $ADRESSE sert déjà à un autre site : rien n'a été installé" >&2
  exit 1
fi

if [ -d /opt/simpleengine-equipe ]; then
  bash "$ICI/../../../scripts/equipe.sh" --mise-a-jour --archive "$ARCHIVE"
else
  bash "$ICI/../../../scripts/equipe.sh" --archive "$ARCHIVE" --adresse "$ADRESSE" \
    --port "$PORT" --derriere-un-proxy
fi

# Une équipe installée sans proxy a son adresse publique dans son certificat : Caddy croirait
# l'adresse déjà couverte et n'en demanderait pas de public.
if ! openssl x509 -in "$DATA/tls/interne.pem" -noout -checkhost "$ADRESSE" | grep -q 'NOT match'; then
  cat >&2 <<FIN
le certificat de l'équipe porte $ADRESSE : Caddy n'est pas modifié. Arrêter simpleengine-equipe,
mettre de côté $DATA/tls/interne.pem et interne.cle.pem, le redémarrer, puis relancer ce script.
Les éditeurs déjà connectés demanderont d'accepter la nouvelle empreinte.
FIN
  exit 1
fi

# Caddy montre aux éditeurs le certificat de l'équipe : il en lit une copie, lui seul.
install -d -o root -g caddy -m 0750 "$CERTS"
install -o root -g caddy -m 0640 "$DATA/tls/interne.pem" "$DATA/tls/interne.cle.pem" "$CERTS/"

AVANT="$(mktemp)"
trap 'rm -f "$AVANT"' EXIT
[ ! -f "$SITE" ] || cp "$SITE" "$AVANT"
sed "s/^ADRESSE {/$ADRESSE {/" "$ICI/equipe.caddy" > "$SITE"
chmod 0644 "$SITE"
if ! runuser -u caddy -- caddy validate --config /etc/caddy/Caddyfile >/dev/null 2>"$AVANT.err"; then
  tail -n 5 "$AVANT.err" >&2
  rm -f "$AVANT.err"
  if [ -s "$AVANT" ]; then cat "$AVANT" > "$SITE"; else rm -f "$SITE"; fi
  echo "Caddy refuse ces réglages : son fichier est remis comme avant, rien n'a été rechargé" >&2
  exit 1
fi
rm -f "$AVANT.err"
systemctl reload caddy
# Le certificat public arrive en quelques secondes.
public=0
for _ in $(seq 30); do
  if curl -fsS --noproxy '*' --resolve "$ADRESSE:443:127.0.0.1" -o /dev/null \
    "https://$ADRESSE/v1/info" 2>/dev/null; then
    public=1
    break
  fi
  sleep 2
done
[ "$public" = 1 ] \
  || echo "Attention : pas encore de certificat public, un navigateur avertira (journalctl -u caddy)" >&2
echo "Panneau : https://$ADRESSE"
