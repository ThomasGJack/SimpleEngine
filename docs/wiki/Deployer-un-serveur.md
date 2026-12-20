# Déployer un serveur

## En local

```bash
server --headless                       # config par défaut : assets/server.seserver
server --headless --config mon_jeu.seserver
```

Le fichier `.seserver` (TOML) règle le port, le nombre de places, la fréquence de tick et `respawn_mode`.

## En un clic depuis l'éditeur

L'éditeur sait déployer le serveur sur une machine distante (cibles `.sedeploy`) : **Docker** ou **SSH + systemd**, avec sauvegardes vers un stockage S3 et redémarrages planifiés. Mesuré : serveur en ligne en 13 secondes.

## Documentation détaillée

- [Déploiement](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/deploiement.md) : Docker, `docker-compose.yml`, service Linux, PostgreSQL.
- [Administration](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/administration.md) : console web, modération, métriques.

## Base de données

La persistance utilise PostgreSQL. Pour développer : `scripts/dev-postgres.sh` lance une base locale.
