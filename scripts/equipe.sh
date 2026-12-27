#!/bin/sh
# Installe, met à jour ou retire le serveur d'équipe SimpleEngine sur un Linux avec systemd.
#
#   curl -fsSL https://github.com/ThomasGJack/SimpleEngine/releases/latest/download/equipe.sh | sudo sh
#   curl -fsSL …/equipe.sh | sudo sh -s -- --adresse equipe.exemple.fr
#
# Options :
#   --adresse A       IP ou nom de domaine tapé par l'équipe (défaut : l'IP de cette machine)
#   --port N          port TCP (défaut : 443, ou 8443 s'il est pris)
#   --derriere-un-proxy  un serveur web de cette machine (Caddy, nginx) tient le port 443 et
#                     transmet au port de l'équipe, fermé de l'extérieur ; voir docs/wiki
#   --version X.Y.Z   version à installer (défaut : la dernière publiée)
#   --archive F       archive déjà téléchargée, au lieu de GitHub
#   --mise-a-jour     remplace le programme, sans rien demander ni toucher aux réglages
#   --desinstaller    retire le programme ; les données restent sur le disque
#
# Relancer la commande met à jour. Rien n'est écrit hors de :
#   /opt/simpleengine-equipe       programme (root)
#   /var/lib/simpleengine-equipe   données (utilisateur simpleengine-equipe, sans mot de passe)
#   /etc/systemd/system/simpleengine*  et  /usr/local/bin/se_team
#
# Tout est dans des fonctions lancées à la dernière ligne : un téléchargement coupé n'exécute rien.
set -eu
# Le dossier du programme ne doit être modifiable que par root, quel que soit le réglage du shell.
umask 022

NAME=simpleengine-equipe
# Sans tiret : un tiret la rangerait sous une autre tranche, où sa priorité ne compterait plus.
SLICE=simpleengine_essais.slice
PREFIX=/opt/simpleengine-equipe
DATA=/var/lib/simpleengine-equipe
UNITS=/etc/systemd/system
# Ports des serveurs de test, si `trial_ports` n'est pas dans equipe.toml.
TRIAL_PORTS="27100 27109"
RELEASES="${SE_EQUIPE_DEPOT:-https://github.com/ThomasGJack/SimpleEngine/releases}"

say() { printf '%s\n' "$*"; }
die() { printf 'erreur : %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

fetch() { # adresse fichier
  if have curl; then curl -fsSL --retry 3 -o "$2" "$1"; else wget -q -O "$2" "$1"; fi \
    || die "téléchargement impossible : $1"
}

latest_version() {
  # La page « latest » renvoie vers « …/tag/vX.Y.Z ».
  if have curl; then
    url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$RELEASES/latest")
  else
    url=$(wget -S --spider "$RELEASES/latest" 2>&1 | sed -n 's/^ *[Ll]ocation: *\([^ ]*\).*/\1/p' | tail -1)
  fi
  version=${url##*/v}
  case "$version" in
    [0-9]*.[0-9]*.[0-9]*) say "$version" ;;
    *) die "dernière version introuvable sur $RELEASES ; en choisir une avec --version" ;;
  esac
}

port_taken() { # port
  hex=$(printf ':%04X' "$1")
  cat /proc/net/tcp /proc/net/tcp6 2>/dev/null | awk -v p="$hex" '
    $4 == "0A" && substr($2, length($2) - 4) == p { found = 1 } END { exit !found }'
}

local_address() {
  if have ip; then
    ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p' | head -1
  else
    hostname -I 2>/dev/null | awk '{ print $1 }'
  fi
}

setting() { sed -n "s/^$1 = \"\{0,1\}\([^\"]*\)\"\{0,1\}\$/\1/p" "$DATA/equipe.toml"; }

as_service() { runuser -u "$NAME" -- "$PREFIX/se_team" --donnees "$DATA" "$@"; }

responds() { # port
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    if have curl; then
      curl -fsk --noproxy '*' -o /dev/null "https://127.0.0.1:$1/v1/info" 2>/dev/null && return 0
    else
      wget -q --no-proxy --no-check-certificate -O /dev/null "https://127.0.0.1:$1/v1/info" 2>/dev/null && return 0
    fi
    sleep 1
  done
  return 1
}

download() { # dossier : y pose le programme vérifié
  if [ -n "$ARCHIVE" ]; then
    [ -f "$ARCHIVE" ] || die "archive « $ARCHIVE » introuvable"
    cp "$ARCHIVE" "$1/equipe.tar.gz"
  else
    [ -n "$VERSION" ] || VERSION=$(latest_version) || exit 1
    file="SimpleEngine-Equipe-$VERSION-linux-x64.tar.gz"
    say "Téléchargement de la version $VERSION"
    fetch "$RELEASES/download/v$VERSION/$file" "$1/equipe.tar.gz"
    fetch "$RELEASES/download/v$VERSION/SHA256SUMS.txt" "$1/sommes"
    expected=$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$1/sommes")
    [ -n "$expected" ] || die "$file absent de SHA256SUMS.txt"
    found=$(sha256sum "$1/equipe.tar.gz" | cut -d ' ' -f 1)
    [ "$expected" = "$found" ] || die "empreinte de $file incorrecte : rien n'a été installé"
  fi
  tar -xzf "$1/equipe.tar.gz" -C "$1" --no-same-owner
  chmod 0755 "$1/se_team"
  "$1/se_team" version >/dev/null || die "ce programme ne se lance pas sur cette machine"
  if have ldd && ldd "$1/server" 2>&1 | grep -q 'not found'; then
    say "Attention : il manque à ce Linux de quoi lancer des serveurs de test (Ubuntu 22.04 ou"
    say "Debian 12 au moins, avec le paquet libstdc++6). Tout le reste fonctionne."
  fi
}

put_files() { # dossier
  for f in se_team server; do
    if [ -f "$PREFIX/$f" ]; then cp -p "$PREFIX/$f" "$PREFIX/$f.precedent"; fi
  done
  for f in se_team server equipe.sh; do
    install -o root -g root -m 0755 "$1/$f" "$PREFIX/$f.nouveau"
    mv -f "$PREFIX/$f.nouveau" "$PREFIX/$f"
  done
  # Jeu dans le navigateur, pour la page des démos : il va avec cette version du serveur de jeu.
  # Chemins écrits en entier : aucune variable vide ne peut élargir ces suppressions.
  if [ -d "$1/web" ]; then
    rm -rf /opt/simpleengine-equipe/web.precedent
    if [ -d "$PREFIX/web" ]; then mv "$PREFIX/web" "$PREFIX/web.precedent"; fi
    chown -R root:root "$1/web"
    chmod -R u=rwX,go=rX "$1/web"
    mv "$1/web" "$PREFIX/web"
  fi
  for f in LICENSE TRADEMARK.md LICENCES-TIERS.txt; do
    if [ -f "$1/$f" ]; then install -o root -g root -m 0644 "$1/$f" "$PREFIX/$f"; fi
  done

  cat > "$UNITS/$NAME.service" <<EOF
[Unit]
Description=Serveur d'équipe SimpleEngine
After=network-online.target
Wants=network-online.target

[Service]
User=$NAME
Group=$NAME
Environment=SE_TEAM_MISE_A_JOUR=1
Environment=SE_TEAM_ESSAIS=/run/$NAME-essai.sock
ExecStart=$PREFIX/se_team --donnees $DATA servir
Restart=always
RestartSec=2
# Un port sous 1024, et aucun autre pouvoir.
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
RestrictSUIDSGID=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
SystemCallFilter=@system-service
SystemCallArchitectures=native
ReadWritePaths=$DATA
UMask=0077
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
EOF
  # Le serveur n'a pas le droit de se remplacer : il pose une demande, que root exécute.
  cat > "$UNITS/$NAME-maj.path" <<EOF
[Unit]
Description=Demande de mise à jour du serveur d'équipe SimpleEngine

[Path]
PathExists=$DATA/mise-a-jour.demande

[Install]
WantedBy=multi-user.target
EOF
  cat > "$UNITS/$NAME-maj.service" <<EOF
[Unit]
Description=Mise à jour du serveur d'équipe SimpleEngine

[Service]
Type=oneshot
ExecStart=$PREFIX/equipe.sh --mise-a-jour
EOF
  # Serveurs de test : chaque connexion à cette prise lance un service neuf, avec un utilisateur
  # jetable. Un jeu fou n'y voit ni les projets, ni les comptes, et ne prend pas toute la machine.
  cat > "$UNITS/$NAME-essai.socket" <<EOF
[Unit]
Description=Lancement des serveurs de test SimpleEngine

[Socket]
ListenStream=/run/$NAME-essai.sock
SocketUser=$NAME
SocketMode=0600
Accept=yes
MaxConnections=50
RemoveOnStop=yes

[Install]
WantedBy=sockets.target
EOF
  cat > "$UNITS/$SLICE" <<EOF
[Unit]
Description=Serveurs de test SimpleEngine, tous ensemble

[Slice]
CPUWeight=20
MemoryMax=75%
EOF
  cat > "$UNITS/$NAME-essai@.service" <<EOF
[Unit]
Description=Serveur de test SimpleEngine
CollectMode=inactive-or-failed

[Service]
Slice=$SLICE
DynamicUser=yes
ExecStart=$PREFIX/se_team essai
StandardInput=socket
StandardOutput=socket
StandardError=journal
Environment=TMPDIR=/var/tmp
Nice=10
CPUQuota=200%
MemorySwapMax=0
TasksMax=256
LimitNOFILE=4096
LimitCORE=0
OOMScoreAdjust=800
TimeoutStopSec=10
CapabilityBoundingSet=
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
ProtectProc=invisible
InaccessiblePaths=-$DATA
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
RestrictSUIDSGID=yes
LockPersonality=yes
SystemCallFilter=@system-service
SystemCallArchitectures=native
UMask=0077
EOF
  cat > /usr/local/bin/se_team <<'EOF'
#!/bin/sh
# Commandes du serveur d'équipe, lancées avec son utilisateur. Écrit par equipe.sh.
set -eu
NAME=simpleengine-equipe
DATA=/var/lib/simpleengine-equipe
[ "$(id -u)" = 0 ] || { echo "à lancer avec sudo : sudo se_team $*" >&2; exit 1; }
run() { runuser -u "$NAME" -- /opt/simpleengine-equipe/se_team --donnees "$DATA" "$@"; }
case "${1:-}" in
  restaurer|reinitialiser|sauvegarder)
    if [ "$1" = restaurer ]; then
      [ -f "${2:-}" ] || { echo "erreur : sauvegarde « ${2:-} » introuvable" >&2; exit 1; }
      install -o "$NAME" -g "$NAME" -m 0600 "$2" "$DATA/a-restaurer.zip"
      set -- restaurer "$DATA/a-restaurer.zip"
    fi
    systemctl stop "$NAME"
    trap 'rm -f /var/lib/simpleengine-equipe/a-restaurer.zip; systemctl start "$NAME"' EXIT
    run "$@" ;;
  *) run "$@" ;;
esac
EOF
  # Un fichier déjà là garderait ses anciens droits.
  chmod 0644 "$UNITS/$NAME.service" "$UNITS/$NAME-maj.path" "$UNITS/$NAME-maj.service" \
    "$UNITS/$NAME-essai.socket" "$UNITS/$NAME-essai@.service" "$UNITS/$SLICE"
  chmod 0755 /usr/local/bin/se_team
}

start() { # port ; revient au programme précédent si le nouveau ne répond pas
  systemctl daemon-reload
  systemctl enable -q "$NAME.service" "$NAME-maj.path" "$NAME-essai.socket"
  systemctl start "$NAME-essai.socket" \
    || say "Attention : les serveurs de test ne pourront pas se lancer (journalctl -u $NAME-essai.socket)."
  systemctl restart "$NAME.service"
  if responds "$1"; then
    systemctl start "$NAME-maj.path"
    rm -f /opt/simpleengine-equipe/se_team.precedent /opt/simpleengine-equipe/server.precedent
    rm -rf /opt/simpleengine-equipe/web.precedent
    return
  fi
  journalctl -u "$NAME" -n 15 --no-pager 2>/dev/null >&2 || true
  if [ -f "$PREFIX/se_team.precedent" ]; then
    mv -f "$PREFIX/se_team.precedent" "$PREFIX/se_team"
    if [ -f "$PREFIX/server.precedent" ]; then mv -f "$PREFIX/server.precedent" "$PREFIX/server"; fi
    if [ -d "$PREFIX/web.precedent" ]; then
      rm -rf /opt/simpleengine-equipe/web
      mv "$PREFIX/web.precedent" "$PREFIX/web"
    fi
    systemctl restart "$NAME.service"
    systemctl start "$NAME-maj.path"
    die "la nouvelle version ne démarre pas : l'ancienne est remise en service"
  fi
  die "le serveur ne démarre pas ; détail ci-dessus et dans : journalctl -u $NAME"
}

open_trial_ports() { # les joueurs entrent par là ; rouvrir un port déjà ouvert ne change rien
  # `trial_ports = [27100, 27109]`, s'il est dans les réglages.
  # shellcheck disable=SC2046,SC2086 # deux nombres à séparer
  set -- $(sed -n 's/^trial_ports = \[ *\([0-9]*\), *\([0-9]*\) *\].*/\1 \2/p' "$DATA/equipe.toml") $TRIAL_PORTS
  [ "$1" != 0 ] || return 0
  if have ufw && ufw status 2>/dev/null | grep -q '^Status: active'; then
    ufw allow "$1:$2/udp" >/dev/null && say "Pare-feu : ports $1 à $2 (UDP) ouverts pour les serveurs de test (ufw)"
  elif have firewall-cmd && firewall-cmd -q --state 2>/dev/null; then
    firewall-cmd -q --permanent --add-port="$1-$2/udp" && firewall-cmd -q --reload \
      && say "Pare-feu : ports $1 à $2 (UDP) ouverts pour les serveurs de test (firewalld)"
  fi
}

open_firewall() { # port
  if have ufw && ufw status 2>/dev/null | grep -q '^Status: active'; then
    ufw allow "$1/tcp" >/dev/null && say "Pare-feu : port $1 ouvert (ufw)"
  elif have firewall-cmd && firewall-cmd -q --state 2>/dev/null; then
    firewall-cmd -q --permanent --add-port="$1/tcp" && firewall-cmd -q --reload \
      && say "Pare-feu : port $1 ouvert (firewalld)"
  fi
}

uninstall() {
  systemctl disable -q --now "$NAME.service" "$NAME-maj.path" "$NAME-essai.socket" 2>/dev/null || true
  systemctl stop "$SLICE" 2>/dev/null || true
  # Chemins écrits en entier : aucune variable vide ne peut élargir ces suppressions.
  rm -f /etc/systemd/system/simpleengine-equipe.service \
    /etc/systemd/system/simpleengine-equipe-maj.path \
    /etc/systemd/system/simpleengine-equipe-maj.service \
    /etc/systemd/system/simpleengine-equipe-essai.socket \
    /etc/systemd/system/simpleengine-equipe-essai@.service \
    /etc/systemd/system/simpleengine_essais.slice \
    /usr/local/bin/se_team
  rm -rf /opt/simpleengine-equipe
  systemctl daemon-reload
  say "Serveur d'équipe retiré. Les données (comptes, projets, sauvegardes) restent dans $DATA."
}

install_all() {
  have tar && have sha256sum && have runuser || die "outils manquants : tar, sha256sum ou runuser"
  have curl || have wget || die "installer curl ou wget d'abord"
  # Pas dans /tmp : beaucoup de serveurs interdisent d'y lancer un programme.
  install -d -o root -g root -m 0755 "$PREFIX"
  work=$(mktemp -d "$PREFIX/.travail.XXXXXX")
  trap 'rm -rf "${work:?}"' EXIT
  download "$work"

  if [ ! -f "$DATA/equipe.toml" ]; then
    if [ -z "$PORT" ]; then
      PORT=443
      if port_taken 443; then
        PORT=8443
        port_taken 8443 && die "ports 443 et 8443 déjà pris : en choisir un avec --port"
        say "Le port 443 est déjà utilisé : le panneau sera sur le port 8443."
      fi
    elif port_taken "$PORT"; then
      die "port $PORT déjà pris"
    fi
    [ -n "$ADDRESS" ] || ADDRESS=$(local_address)
  fi
  id "$NAME" >/dev/null 2>&1 \
    || useradd --system --user-group --home-dir "$DATA" --no-create-home --shell /usr/sbin/nologin "$NAME"
  install -d -o "$NAME" -g "$NAME" -m 0700 "$DATA"
  if [ ! -f "$DATA/equipe.toml" ]; then
    printf 'version = 1\naddress = "%s"\nport = %s\n' "$ADDRESS" "$PORT" > "$work/equipe.toml"
    [ "$PROXY" = 0 ] \
      || printf 'bind = "127.0.0.1"\npublic_port = 443\nbehind_proxy = true\n' >> "$work/equipe.toml"
    install -o "$NAME" -g "$NAME" -m 0600 "$work/equipe.toml" "$DATA/equipe.toml"
  else
    if [ -n "$ADDRESS" ]; then sed -i "s/^address = .*/address = \"$ADDRESS\"/" "$DATA/equipe.toml"; fi
    if [ -n "$PORT" ]; then sed -i "s/^port = .*/port = $PORT/" "$DATA/equipe.toml"; fi
    chown "$NAME:$NAME" "$DATA/equipe.toml"
  fi
  port=$(setting port)
  put_files "$work"
  start "$port"
  open_trial_ports
  [ "$UPDATE" = 0 ] || { say "Serveur d'équipe à jour : $("$PREFIX/se_team" version)"; return; }
  [ "$(setting behind_proxy)" = true ] || open_firewall "$port"

  say ""
  say "Serveur d'équipe installé : $("$PREFIX/se_team" version)"
  if as_service code 2>/dev/null; then
    say ""
    say "Ouvrir le lien direct dans un navigateur pour créer le compte administrateur."
    say "Si le navigateur affiche un avertissement, c'est que le certificat public n'est pas"
    say "encore là, ou que cette adresse ne peut pas en avoir ; la connexion est chiffrée."
  else
    say "Les comptes et les projets existants sont gardés."
  fi
  case "$(setting address)" in
    10.*|192.168.*|172.1[6-9].*|172.2[0-9].*|172.3[01].*|127.*|"")
      say ""
      say "Cette adresse ne marche que sur votre réseau local. Pour une équipe à distance :"
      say "  sudo $PREFIX/equipe.sh --adresse IP_PUBLIQUE" ;;
  esac
}

main() {
  ADDRESS="" PORT="" VERSION="" ARCHIVE="" UPDATE=0 REMOVE=0 PROXY=0
  while [ $# -gt 0 ]; do
    case "$1" in
      --adresse|--port|--version|--archive)
        [ $# -ge 2 ] || die "$1 : valeur manquante"
        case "$1" in
          --adresse) ADDRESS=$2 ;;
          --port) PORT=$2 ;;
          --version) VERSION=${2#v} ;;
          --archive) ARCHIVE=$2 ;;
        esac
        shift 2 ;;
      --mise-a-jour) UPDATE=1; shift ;;
      --derriere-un-proxy) PROXY=1; shift ;;
      --desinstaller) REMOVE=1; shift ;;
      *) die "option « $1 » inconnue ; options : --adresse --port --derriere-un-proxy --version --archive --mise-a-jour --desinstaller" ;;
    esac
  done
  case "$ADDRESS" in *[!A-Za-z0-9.:-]*) die "--adresse : une IP ou un nom de domaine, sans https:// ni port" ;; esac
  case "$PORT" in *[!0-9]*) die "--port : un nombre" ;; esac
  [ "$(id -u)" = 0 ] || die "à lancer avec les droits d'administrateur (sudo)"
  # D'abord : une demande qui resterait relancerait la mise à jour sans fin.
  [ "$UPDATE" = 0 ] || rm -f /var/lib/simpleengine-equipe/mise-a-jour.demande
  [ -d /run/systemd/system ] || die "ce Linux n'utilise pas systemd : installation automatique impossible"
  if [ "$REMOVE" = 1 ]; then uninstall; return; fi
  [ "$(uname -m)" = x86_64 ] || die "processeur $(uname -m) pas encore pris en charge ; il faut un x86_64"
  install_all
}

main "$@"
