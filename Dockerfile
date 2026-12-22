# syntax=docker/dockerfile:1.7
# Image du serveur de jeu SimpleEngine (phase 40).
#
#   docker build -t simpleengine-server .
#   docker run -d --name se -p 5000:5000/udp -v se-data:/data simpleengine-server
#
# Ton propre jeu, sans le copier ici :
#   docker build --build-context game=/chemin/mon-jeu/assets -t mon-jeu .
#
# Console d'administration (si le jeu a un admin.toml), sur cette machine seulement :
#   docker run … -p 127.0.0.1:7900:7900/tcp simpleengine-server --admin-bind 0.0.0.0
#
# Options du serveur ajoutées après l'image (ex. `--port 6000 --backup-every 60`) ;
# sauvegardes S3 : `-e SE_S3_ENDPOINT -e SE_S3_BUCKET -e SE_S3_ACCESS_KEY -e SE_S3_SECRET_KEY`.
#
# Étape 1 : compilation release du seul binaire `server` (caches BuildKit pour le registre
# Cargo et `target/` : une reconstruction après une petite modification ne recompile que
# les crates touchés).
# Étape 2 : Debian slim + binaire + scènes, utilisateur non-root, volume /data.

ARG RUST_IMAGE=rust:1-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

FROM ${RUST_IMAGE} AS build
WORKDIR /src
# `gilrs` (manettes, tiré par se_input via se_mcp) lie libudev. Le serveur ne l'utilise
# pas, mais le crate `libudev-sys` doit trouver la bibliothèque à l'édition de liens : on
# déclare la libudev1 déjà présente dans l'image (pas besoin d'apt ni de libudev-dev).
RUN set -eux; \
    multiarch="$(gcc -print-multiarch)"; \
    libdir="/usr/lib/${multiarch}"; \
    [ -e "${libdir}/libudev.so" ] || ln -s "${libdir}/libudev.so.1" "${libdir}/libudev.so"; \
    mkdir -p "${libdir}/pkgconfig"; \
    [ -e "${libdir}/pkgconfig/libudev.pc" ] || printf 'Name: libudev\nDescription: libudev (liaison seule)\nVersion: 252\nLibs: -L%s -ludev\nCflags:\n' "${libdir}" > "${libdir}/pkgconfig/libudev.pc"
COPY . .
# Le secret facultatif `ca` (certificat d'un proxy d'entreprise) est utilisé par Cargo s'il
# est fourni : docker build --secret id=ca,src=/chemin/ca.crt …
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    --mount=type=secret,id=ca,required=false \
    set -eux; \
    if [ -s /run/secrets/ca ]; then export CARGO_HTTP_CAINFO=/run/secrets/ca; fi; \
    CARGO_INCREMENTAL=0 cargo build --release --locked -p server; \
    mkdir -p /out; \
    cp target/release/server /out/server

# Le jeu à servir : ses assets, avec leur .seserver. Un jeu rangé ailleurs se donne par
# `--build-context game=/chemin/mon-jeu/assets`, qui remplace cette étape.
FROM scratch AS game
ARG GAME_DIR=assets
COPY ${GAME_DIR}/ /

FROM ${RUNTIME_IMAGE}
ARG SE_PORT=5000
LABEL org.opencontainers.image.title="SimpleEngine server" \
      org.opencontainers.image.description="Serveur de jeu SimpleEngine (headless, autoritaire)"
RUN set -eux; \
    groupadd --system simpleengine; \
    useradd --system --gid simpleengine --home-dir /data --shell /usr/sbin/nologin simpleengine; \
    mkdir -p /opt/simpleengine/bin /opt/simpleengine/game /data; \
    chown simpleengine:simpleengine /data
COPY --from=build /out/server /opt/simpleengine/bin/server
COPY --from=game / /opt/simpleengine/game/
ENV SE_PORT=${SE_PORT}
USER simpleengine
WORKDIR /data
VOLUME ["/data"]
EXPOSE ${SE_PORT}/udp
# Le serveur réécrit /data/health.json toutes les 5 s : un fichier vieux de plus de 30 s
# veut dire que la boucle de jeu est bloquée.
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --retries=3 \
    CMD ["/opt/simpleengine/bin/server", "--check-health", "/data/health.json"]
# --update-exit : après `update` ou un redémarrage planifié, le serveur sort avec le code
# 75 et Docker le relance (--restart unless-stopped) ; --restore relit le monde sauvegardé.
ENTRYPOINT ["/opt/simpleengine/bin/server", "--headless", \
            "--game", "/opt/simpleengine/game", \
            "--save-dir", "/data/save", "--restore", "--update-exit", \
            "--health-file", "/data/health.json"]
