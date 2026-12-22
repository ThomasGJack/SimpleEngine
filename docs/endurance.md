# Essai d'endurance de 24 h : fiche de lancement

Critère de la phase 142 : 1000 bots pendant 24 h, mémoire stable, aucune perte d'inventaire, tick sous 50 ms. Cette fiche sert à lancer l'essai sur un serveur Linux partagé avec d'autres services, sans les gêner.

## Ce qu'il faut

| | |
|---|---|
| Version | Le commit de `main` ou du lot d'intégration à valider, noté dans le compte rendu |
| Processeur | 4 cœurs au plus (limite ci-dessous) |
| Mémoire | 3 Go au plus, base comprise |
| Disque | 5 Go pour la compilation, moins de 1 Go pour l'essai |
| Réseau | Rien d'ouvert : tout écoute sur `127.0.0.1` |

Avant de commencer, lire le registre des services de la machine, puis vérifier avec `ss -ltn` que le port 5439 est libre, et avec `free -g`, `df -h` et `uptime` qu'il reste de la place.

## 1. Compiler, en priorité basse

```bash
git clone https://github.com/ThomasGJack/SimpleEngine ~/se-endurance/src
cd ~/se-endurance/src && git checkout <commit>
CARGO_BUILD_JOBS=4 nice -n 19 ionice -c 3 cargo build --release -p server --bin server
```

## 2. Une base PostgreSQL à part

```bash
docker run -d --name se-endurance-pg --cpus 1 --memory 1g \
  -e POSTGRES_USER=se -e POSTGRES_PASSWORD=se -e POSTGRES_DB=se \
  -p 127.0.0.1:5439:5432 postgres:17
```

L'essai coupe la base par un relais interne : ce conteneur n'est jamais arrêté, et aucune autre base n'est touchée.

## 3. Lancer

```bash
mkdir -p ~/se-endurance/essai
sudo systemd-run --unit=se-endurance --uid="$USER" \
  -p CPUWeight=20 -p CPUQuota=400% -p MemoryMax=2G -p TasksMax=512 \
  -p IOWeight=20 -p LimitFSIZE=1G -p WorkingDirectory="$HOME/se-endurance/src" \
  -E SE_DATABASE_URL=postgres://se:se@127.0.0.1:5439/se \
  "$HOME/se-endurance/src/target/release/server" --endurance "$HOME/se-endurance/essai/24h"
```

Pour vérifier l'installation en dix minutes, ajouter `--endurance-seconds 600` et un autre dossier (`essai/10min`). Faire cet essai avant celui de 24 h.

## 4. Suivre

```bash
journalctl -u se-endurance -n 20
python3 -c "import json,os;r=json.load(open(os.path.expanduser('~/se-endurance/essai/24h/rapport.json')));print({k:r[k] for k in ('elapsed','passed','verdict','items_seen','items_lost','late_ticks','ticks','problems')})"
```

`rapport.html`, dans le même dossier, se lit dans un navigateur. Il est réécrit toutes les 20 secondes.

Si un service de la machine ralentit, arrêter l'essai. Si seul le critère du tick échoue, regarder d'abord si la machine était chargée à ce moment-là : l'essai passe après les autres services.

## 5. Arrêter avant la fin

```bash
touch ~/se-endurance/essai/24h/arreter     # propre : sauvegarde, vérification, rapport (2 min au plus)
sudo systemctl stop se-endurance           # tout de suite, sans rapport final
```

## 6. Nettoyer

Garder `rapport.json`, `rapport.html` et `serveur.log`, puis :

```bash
sudo systemctl reset-failed se-endurance 2>/dev/null
docker rm -f -v se-endurance-pg
rm -rf ~/se-endurance/src ~/se-endurance/essai
```
