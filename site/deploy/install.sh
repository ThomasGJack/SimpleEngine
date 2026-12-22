#!/usr/bin/env bash
# Installe ou met à jour le site se.simplegames.fr sur le dédié SimpleGames.
#
# À lancer depuis une copie du dépôt SimpleEngine (le script lit site/, docs/images,
# docs/videos, assets/branding et ROADMAP.md) :
#   sudo bash site/deploy/install.sh            # installation complète (idempotente)
#   bash site/deploy/install.sh --build DOSSIER # construit seulement le site statique
#
# Ne touche QU'À : l'utilisateur se-site, /var/www/se.simplegames.fr, /opt/se-site,
# /var/lib/se-site, les unités se-site-sync.{service,timer} et
# /etc/caddy/sites/se.simplegames.fr.caddy (validé, sinon l'ancien est remis).
set -euo pipefail

DEPOT="$(cd "$(dirname "$0")/../.." && pwd)"
SITE="$DEPOT/site"
WEB=/var/www/se.simplegames.fr
OPT=/opt/se-site
DATA=/var/lib/se-site/data
CADDY_SITE=/etc/caddy/sites/se.simplegames.fr.caddy

construire() {
  local dest="$1"
  rm -rf "$dest"
  mkdir -p "$dest/img/branding" "$dest/fonts" "$dest/media"
  cp -r "$SITE"/public/* "$dest/"
  cp "$DEPOT"/docs/images/*.jpg "$dest/img/"
  rm -f "$dest"/img/ville_rp*  # capture de la démo : jamais publiée
  cp "$DEPOT"/docs/videos/intro_simpleengine.mp4 "$dest/media/"
  # Clips vidéo du moteur (section « En action »), listés dans public/medias.json
  if [ -d "$SITE/media" ]; then cp -r "$SITE"/media/. "$dest/media/"; fi
  cp "$DEPOT"/assets/branding/favicon/* "$dest/"
  rm -f "$dest/a_coller_dans_le_head.html"
  cp "$DEPOT"/assets/branding/svg/logo_horizontal.svg "$DEPOT"/assets/branding/svg/icone.svg "$dest/img/branding/"
  cp "$DEPOT"/assets/branding/png/reseaux/github_apercu_social_1280x640.png "$dest/img/branding/"
  cp "$DEPOT"/assets/branding/png/fonds/ecran_demarrage_editeur_1200x675.png "$dest/img/branding/ecran_demarrage_1200x675.png"
  cp "$DEPOT"/assets/branding/police/ChakraPetch-Bold.ttf "$DEPOT"/assets/branding/police/ChakraPetch-Medium.ttf "$dest/fonts/"
  cp "$DEPOT"/assets/fonts/Manrope.ttf "$dest/fonts/"
  cp "$DEPOT"/crates/editor/assets/fonts/JetBrainsMono-Regular.ttf "$dest/fonts/"
  echo "site construit dans $dest ($(du -sh "$dest" | cut -f1))"
}

if [ "${1:-}" = "--build" ]; then
  construire "${2:?dossier de destination manquant}"
  exit 0
fi

[ "$(id -u)" = 0 ] || { echo "lancer en root (sudo), ou --build DOSSIER" >&2; exit 1; }

# 1) Utilisateur sans droits (écrit seulement les données en direct)
id se-site >/dev/null 2>&1 || useradd --system --home-dir "$OPT" --shell /usr/sbin/nologin se-site

# 2) Site statique : construit à côté puis échangé d'un coup
construire "$WEB.new"
chown -R root:root "$WEB.new"
chmod -R a+rX "$WEB.new"
rm -rf "$WEB.ancien"
[ -d "$WEB" ] && mv "$WEB" "$WEB.ancien"
mv "$WEB.new" "$WEB"
rm -rf "$WEB.ancien"

# 3) Synchronisation GitHub (releases, feuille de route)
install -d -m 0755 "$OPT"
install -m 0755 "$SITE/sync/se_sync.py" "$OPT/se_sync.py"
install -d -m 0755 -o se-site -g se-site /var/lib/se-site "$DATA"
# Feuille de route amorcée depuis la copie locale (remplacée à la 1re synchro)
[ -f "$DATA/roadmap.json" ] || sudo -u se-site python3 "$OPT/se_sync.py" "$DATA" --roadmap-file "$DEPOT/ROADMAP.md" || true
install -m 0644 "$SITE/deploy/se-site-sync.service" /etc/systemd/system/se-site-sync.service
install -m 0644 "$SITE/deploy/se-site-sync.timer" /etc/systemd/system/se-site-sync.timer
systemctl daemon-reload
systemctl enable --now se-site-sync.timer
systemctl start se-site-sync.service || echo "avertissement : première synchro GitHub en échec (le site garde les données locales)"

# 4) Caddy : uniquement notre fichier, validé, sinon retour à l'ancien
ANCIEN=""
if [ -f "$CADDY_SITE" ]; then ANCIEN="$(mktemp)"; cp "$CADDY_SITE" "$ANCIEN"; fi
install -m 0644 "$SITE/deploy/se.simplegames.fr.caddy" "$CADDY_SITE"
if caddy validate --config /etc/caddy/Caddyfile >/dev/null 2>&1; then
  systemctl reload caddy
  echo "Caddy rechargé"
else
  echo "configuration Caddy invalide : retour à l'ancienne" >&2
  caddy validate --config /etc/caddy/Caddyfile 2>&1 | tail -5 >&2 || true
  if [ -n "$ANCIEN" ]; then cp "$ANCIEN" "$CADDY_SITE"; else rm -f "$CADDY_SITE"; fi
  exit 1
fi
[ -n "$ANCIEN" ] && rm -f "$ANCIEN"
echo "se.simplegames.fr installé"
