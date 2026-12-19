#!/usr/bin/env bash
# PostgreSQL local jetable pour le développement et les tests de se_persist.
#
# Usage : ./scripts/dev-postgres.sh [start|stop|url]   (défaut : start)
#   start : crée (si besoin) un cluster dans $SE_PG_DIR (défaut /tmp/se-postgres) et le lance
#           sur le port $SE_PG_PORT (défaut 5433), utilisateur/base « se », mot de passe « se ».
#   stop  : arrête le cluster.
#   url   : affiche l'URL à mettre dans SE_DATABASE_URL / SE_TEST_DATABASE_URL.
#
# Ensuite :
#   export SE_TEST_DATABASE_URL=$(./scripts/dev-postgres.sh url)
#   cargo test -p se_persist
#
# Windows : installer PostgreSQL (https://www.postgresql.org/download/windows/), puis dans
# psql : CREATE USER se PASSWORD 'se'; CREATE DATABASE se OWNER se;
# et $env:SE_TEST_DATABASE_URL = "postgres://se:se@127.0.0.1:5432/se"
set -euo pipefail

DIR="${SE_PG_DIR:-/tmp/se-postgres}"
PORT="${SE_PG_PORT:-5433}"
URL="postgres://se:se@127.0.0.1:${PORT}/se"

find_bin() {
    if command -v pg_ctl >/dev/null 2>&1; then
        dirname "$(command -v pg_ctl)"
        return
    fi
    for d in /usr/lib/postgresql/*/bin; do
        if [ -x "$d/pg_ctl" ]; then echo "$d"; return; fi
    done
    echo "pg_ctl introuvable : installe PostgreSQL (ex. apt install postgresql)" >&2
    exit 1
}

# initdb refuse de tourner en root : on passe par l'utilisateur « postgres » si besoin.
as_owner() {
    if [ "$(id -u)" = "0" ]; then
        su postgres -s /bin/bash -c "$*"
    else
        bash -c "$*"
    fi
}

cmd="${1:-start}"
case "$cmd" in
    url) echo "$URL" ;;
    stop)
        BIN="$(find_bin)"
        as_owner "'$BIN/pg_ctl' -D '$DIR' stop -m fast" || true
        ;;
    start)
        BIN="$(find_bin)"
        if [ ! -f "$DIR/PG_VERSION" ]; then
            mkdir -p "$DIR"
            [ "$(id -u)" = "0" ] && chown postgres "$DIR"
            pwfile="$(mktemp)"
            echo "se" > "$pwfile"
            chmod 644 "$pwfile"
            as_owner "'$BIN/initdb' -D '$DIR' -U se --pwfile='$pwfile' -A scram-sha-256 >/dev/null"
            rm -f "$pwfile"
        fi
        if ! as_owner "'$BIN/pg_ctl' -D '$DIR' status" >/dev/null 2>&1; then
            as_owner "'$BIN/pg_ctl' -D '$DIR' -o \"-p $PORT -k /tmp -c listen_addresses=127.0.0.1\" -l '$DIR/log' -w start" >/dev/null
        fi
        # Base « se » (ignore l'erreur si elle existe déjà).
        PGPASSWORD=se "$BIN/psql" -h 127.0.0.1 -p "$PORT" -U se -d postgres -tAc \
            "SELECT 1 FROM pg_database WHERE datname='se'" | grep -q 1 \
            || PGPASSWORD=se "$BIN/psql" -h 127.0.0.1 -p "$PORT" -U se -d postgres -c "CREATE DATABASE se" >/dev/null
        echo "PostgreSQL prêt : $URL"
        ;;
    *) echo "commande inconnue « $cmd » ; commandes : start, stop, url" >&2; exit 2 ;;
esac
