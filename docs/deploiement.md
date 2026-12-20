# Déploiement du serveur (phase 40)

Tout se pilote depuis l'éditeur (bouton **Déployer**) ou par l'IA via MCP
(`set_deploy_target`, `deploy_server`, `deploy_status`, `backup_now`, `list_backups`).
Les deux passent par le même code (`se_deploy::DeployJob`).

## Cibles `.sedeploy`

Fichier TOML versionné dans le dossier du projet (aucun secret dedans) :

```toml
version = 1
name = "prod"
kind = "docker"          # ou "ssh"
game_dir = "assets"      # dossier contenant server.seserver + scènes

[docker]
port = 5000
host = ""                # vide = Docker local ; "ssh://user@vps" = Docker distant
server_args = ["--backup-every", "60"]
pass_env = ["SE_S3_ENDPOINT", "SE_S3_BUCKET", "SE_S3_ACCESS_KEY", "SE_S3_SECRET_KEY"]

[ssh]                    # kind = "ssh" : binaire + scripts/deploy-linux.sh, service systemd
host = "user@vps"
port = 22
prefix = "/opt/simpleengine"
game_port = 5000
```

Sans fichier : Docker local sur le port 5000.

## Ce que fait un déploiement Docker

1. Docker joignable ? 2. Construction de l'image (`Dockerfile`, caches BuildKit Cargo) ;
3. arrêt de l'ancien conteneur ; 4. démarrage (`--restart unless-stopped`, volume `/data`) ;
5. **vrai handshake réseau `se_net`** : « en ligne » veut dire qu'un joueur peut entrer.

Mesures (conteneur de dev, test `crates/editor/tests/deploy_docker.rs`) :
image en cache → **13 s** ; code modifié (recompilation des crates touchés) → **2 min** ;
tout premier build sans aucun cache → plusieurs minutes de compilation Rust (à faire une
fois, ou à remplacer par une image construite par la CI).

## Autres façons d'installer

| Plateforme | Commande |
|---|---|
| Docker Compose (serveur + PostgreSQL) | `docker compose up -d --build` |
| Linux + systemd | `sudo ./scripts/deploy-linux.sh --binary target/release/server --game-dir assets` (`--dry-run` pour voir) |
| Windows | `scripts\install-service.ps1 -Binary target\release\server.exe -GameDir assets` (tâche planifiée au démarrage, relance auto, pare-feu UDP) ; `-Uninstall` |

Dans tous les cas le serveur tourne avec `--update-exit --restore` : après une mise à jour
ou un redémarrage planifié il sort (code 75), le superviseur le relance et il relit le monde.

## Redémarrages planifiés (`.seserver`)

```toml
restart_schedule = ["04:00", "16:00"]   # HH:MM
restart_utc_offset = "+01:00"           # défaut : UTC
restart_warning = 300                   # compte à rebours annoncé aux joueurs (s)
```

Même mécanisme que la commande console `update` (phase 13) : annonce, sauvegarde,
relance, reconnexion automatique des joueurs.

## Sauvegardes S3

`backup_every = 60` (minutes) dans le `.seserver`, `--backup-every 60`, la commande console
`backup` ou l'outil MCP `backup_now` : archive zip du dossier de sauvegarde (+ `pg_dump`
si une base est configurée et l'outil présent), copie locale, envoi vers tout stockage
compatible S3 (signature SigV4 maison, `sha2` + `ureq`), rétention des `backup_keep`
dernières. Variables : `SE_S3_ENDPOINT`, `SE_S3_BUCKET`, `SE_S3_ACCESS_KEY`,
`SE_S3_SECRET_KEY`, facultatives `SE_S3_REGION`, `SE_S3_PREFIX`.

Testé contre un faux serveur S3 (`crates/deploy/tests/s3_backup.rs`) et, si
`SE_TEST_S3_*` est défini, contre un vrai service compatible S3 lancé en local.
Aucun hébergeur réel n'est contacté par les tests.
