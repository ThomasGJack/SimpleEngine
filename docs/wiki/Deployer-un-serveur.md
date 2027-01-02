# Déployer un serveur

À la fin de cette page, le serveur de ton jeu tournera sur ton ordinateur ou sur une machine louée, avec des sauvegardes, et tes joueurs pourront le rejoindre par Internet.

Si ton jeu n'est pas encore en ligne, commence par [Multijoueur](Multijoueur).

## Quelle méthode choisir

| Ton besoin | Méthode |
|---|---|
| Jouer entre amis | lancer le dossier `serveur/` du build |
| Un serveur Linux allumé en permanence | le script `deploy-linux.sh` |
| Un PC Windows qui reste allumé | le script `install-service.ps1` |
| Docker | Docker Compose, ou le bouton **Déployer** |

Toutes ces méthodes, sauf la première, demandent les [sources du moteur](Compiler-depuis-les-sources).

## Le plus simple : le dossier du build

1. Dans l'éditeur, clique sur **Exporter → Jeu pour ordinateur**. Pour un jeu en ligne, le résultat contient `game/`, à donner aux joueurs, et `serveur/`.
2. Copie `serveur/` sur la machine qui accueille la partie.
3. Ouvre `Lancer le serveur.bat` sous Windows, ou `lancer-serveur.sh` sous Linux et macOS.
4. Écris l'adresse de cette machine dans `game/multijoueur.toml` avant de distribuer le jeu. Un jeu qui s'ouvre sur « Jouer entre amis » montre alors aussi **Rejoindre le serveur du jeu**.

Le programme du serveur est fait pour le système qui l'a construit : pour une machine Linux, lance le build sous Linux.

## Rendre le serveur joignable

Le jeu utilise par défaut le port **UDP 5000**. Un port est une porte numérotée de la machine ; UDP est le mode d'envoi utilisé par le jeu.

1. Autorise ce port dans le pare-feu de la machine.
2. Chez toi, redirige-le dans les réglages de ta box vers le PC du serveur. Chez un hébergeur, ouvre-le dans son interface si elle a un pare-feu.
3. Si la machine est derrière une box, déclare l'adresse publique dans le `.seserver`, sinon les joueurs extérieurs sont refusés :

```toml
public_addresses = ["203.0.113.10:5000"]
```

Avec des mods, ouvre aussi le port TCP de même numéro. Pour jouer depuis une page web, voir [Plateformes](Plateformes#navigateur).

Avant d'ouvrir à des inconnus, lis [Administrer un serveur](Administrer-un-serveur) : tu y crées ton accès d'administrateur.

## Sur un serveur Linux

Le script installe le serveur comme un service : il démarre avec la machine et se relance après un arrêt. Depuis les sources du moteur, sur le serveur :

```bash
cargo build --release -p server
sudo ./scripts/deploy-linux.sh --binary target/release/server --game-dir mon-jeu --dry-run
sudo ./scripts/deploy-linux.sh --binary target/release/server --game-dir mon-jeu
```

`--dry-run` montre ce qui serait fait, sans rien changer. `mon-jeu` est le dossier `assets` de ton projet. Il doit contenir un fichier `.seserver`, créé par **Rendre jouable à plusieurs** ; ses ressources sont prises avec lui.

| À faire | Commande |
|---|---|
| Lire le journal | `journalctl -u simpleengine -f` |
| Redémarrer | `sudo systemctl restart simpleengine` |
| Donner un mot de passe ou une clé | l'écrire dans `/opt/simpleengine/server.env` |

## Sur un PC Windows

Dans PowerShell, en administrateur :

```powershell
cargo build --release -p server
scripts\install-service.ps1 -Binary target\release\server.exe -GameDir mon-jeu -DryRun
scripts\install-service.ps1 -Binary target\release\server.exe -GameDir mon-jeu
```

Le script crée une tâche lancée au démarrage et ouvre le port dans le pare-feu. `-Extra` ajoute des options au serveur et `-Uninstall` retire tout. Le jeu doit avoir un fichier `.seserver` ici aussi.

## Avec Docker

Docker fait tourner un programme dans une boîte isolée, appelée conteneur. À la racine des sources :

```bash
docker compose up -d --build
```

Cette commande lance le serveur et une base PostgreSQL, avec une sauvegarde par heure. Elle sert le jeu de démonstration du moteur ; pour le tien, indique le dossier de ses assets dans `docker-compose.yml`, à la ligne `additional_contexts`.

> [!WARNING]
> Le mot de passe de la base est public dans [docker-compose.yml](https://github.com/ThomasGJack/SimpleEngine/blob/main/docker-compose.yml). Change-le avant une mise en ligne.

### Depuis l'éditeur

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/editeur_deploiement.jpg" alt="Fenêtre de déploiement de l'éditeur, avec les étapes et le journal" width="760"></p>

Le bouton **Déployer** ouvre une fenêtre avec tes cibles. **Simuler** montre les étapes sans rien lancer. Un déploiement Docker construit l'image, remplace l'ancien conteneur, puis vérifie qu'un joueur peut réellement entrer. Compte quelques minutes la première fois ; ensuite, 13 secondes ont été mesurées quand rien n'est à recompiler.

Une cible est un fichier `.sedeploy` dans ton projet :

```toml
version = 1
name = "prod"
kind = "docker"
game_dir = "assets"

[docker]
host = "ssh://utilisateur@mon-serveur.fr"   # vide : Docker de ce PC
port = 5000
```

C'est ton projet ouvert qui part en ligne, avec ses ressources. S'il a un `admin.toml`, la console d'administration est à l'adresse `http://127.0.0.1:7900/` sur la machine du serveur ([l'ouvrir de loin](Administrer-un-serveur)).

Une IA dispose de `set_deploy_target`, `deploy_server` (avec `dry_run` pour simuler) et `deploy_status`.

Limites actuelles :

- il faut un éditeur lancé depuis les sources ;
- la cible `kind = "ssh"` compile sur ton PC, qui doit donc être sous Linux ;
- les tests automatiques déploient en local, jamais chez un hébergeur.

## Sauvegarder

Dans le `.seserver` :

```toml
backup_every = 60     # minutes
backup_keep = 24      # nombre d'archives gardées
```

Tu peux aussi taper `backup` dans la fenêtre du serveur, ou demander `backup_now` puis `list_backups` à ton IA.

L'archive reste sur la machine du serveur. Pour en garder une copie ailleurs, donne au serveur les variables d'un stockage compatible S3 : `SE_S3_ENDPOINT`, `SE_S3_BUCKET`, `SE_S3_ACCESS_KEY` et `SE_S3_SECRET_KEY`.

## Mettre à jour et redémarrer

Pour changer seulement les scripts, `restart <ressource>` suffit et personne n'est déconnecté : voir [Ressources et mises à jour à chaud](Ressources-et-mises-a-jour-a-chaud).

Pour changer le programme, la commande `update 60 Mise à jour` prévient les joueurs, attend 60 secondes, sauvegarde le monde et arrête le serveur. Installé par l'une des méthodes ci-dessus, il se relance seul et les joueurs se reconnectent.

Un redémarrage chaque nuit s'écrit ainsi :

```toml
restart_schedule = ["04:00"]
restart_utc_offset = "+01:00"
restart_warning = 300       # secondes d'avertissement
```

## Base de données

Pour garder les personnages dans PostgreSQL, donne l'adresse de la base dans la variable `SE_DATABASE_URL` ou avec l'option `--database`. Pendant le développement, `scripts/dev-postgres.sh start` lance une base sur ton PC et `scripts/dev-postgres.sh url` donne son adresse.

**Suite :** [Administrer un serveur](Administrer-un-serveur) · [Multijoueur](Multijoueur) · [Détails techniques du déploiement](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/deploiement.md)
