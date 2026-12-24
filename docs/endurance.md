# Essai d'endurance de 24 h : fiche de lancement

Critère de la phase 142 : 1000 bots pendant 24 h, mémoire stable, aucune perte d'inventaire, tick sous 50 ms. Cette fiche sert à lancer l'essai sur un serveur Linux partagé avec d'autres services, sans les gêner.

## Ce qu'il faut

| | |
|---|---|
| Version | Le commit de `main` ou du lot d'intégration à valider, noté dans le compte rendu |
| Processeur | 4 cœurs au plus : 3 pour l'essai, 1 pour la base, et toujours après les autres services |
| Mémoire | 3 Go au plus, base comprise, sans fichier d'échange ; si la machine en manque, l'essai s'arrête avant les autres services |
| Disque | 15 Go libres au départ : 5 pour la compilation, 2 au plus pour l'essai ; il s'arrête s'il reste moins de 10 Go |
| Réseau | Rien d'ouvert : tout écoute sur `127.0.0.1` |

Avant de commencer, lire le registre des services de la machine, puis vérifier avec `ss -ltn` que le port 5439 est libre, et avec `free -g`, `df -h` et `uptime` qu'il reste de la place.

## 1. Compiler, en priorité basse

```bash
git clone https://github.com/ThomasGJack/SimpleEngine ~/se-endurance/src
cd ~/se-endurance/src && git checkout <commit>
sudo systemd-run --pipe --wait --collect --uid="$USER" --setenv=PATH="$PATH" --setenv=HOME="$HOME" \
  -p CPUWeight=10 -p CPUQuota=400% -p IOWeight=10 -p Nice=19 \
  -p MemoryMax=8G -p MemorySwapMax=0 -p OOMScoreAdjust=900 -p WorkingDirectory="$PWD" \
  cargo build --release --jobs 4 -p server --bin server
```

S'il reste moins de 10 Go de mémoire libre, passer à `--jobs 2` et `MemoryMax=4G`, ou compiler ailleurs et copier le binaire.

## 2. Une base PostgreSQL à part

```bash
docker run -d --name se-endurance-pg --cpus 1 --cpu-shares 128 \
  --memory 1g --memory-swap 1g --pids-limit 200 --oom-score-adj 900 \
  --log-opt max-size=10m --log-opt max-file=2 \
  -e POSTGRES_USER=se -e POSTGRES_PASSWORD=se -e POSTGRES_DB=se \
  -p 127.0.0.1:5439:5432 postgres:17 -c max_wal_size=256MB
```

L'essai coupe la base par un relais interne : ce conteneur n'est jamais arrêté, et aucune autre base n'est touchée.

## 3. Lancer

```bash
mkdir -p ~/se-endurance/essai
sudo systemd-run --unit=se-endurance --uid="$USER" \
  -p CPUWeight=20 -p CPUQuota=300% -p MemoryMax=2G -p MemorySwapMax=0 \
  -p OOMScoreAdjust=900 -p TasksMax=512 -p IOWeight=20 -p LimitFSIZE=1G -p WorkingDirectory="$HOME/se-endurance/src" \
  -E SE_DATABASE_URL=postgres://se:se@127.0.0.1:5439/se \
  -E MALLOC_MMAP_THRESHOLD_=131072 \
  "$HOME/se-endurance/src/target/release/server" --endurance "$HOME/se-endurance/essai/24h"
```

`MALLOC_MMAP_THRESHOLD_` fait reprendre tout de suite à Linux les gros blocs rendus : la mémoire mesurée est alors celle dont le serveur se sert, sans celle que Linux met de côté. `scripts/deploy-linux.sh` pose le même réglage.

L'historique des joueurs met 30 minutes à se remplir ; après, la courbe doit rester plate. Une pente qui dure vient d'une liste jamais vidée : `cargo test --release -p server --test memoire_longue_partie -- --nocapture` la cherche en quelques minutes, sans attendre des heures (`SE_TICKS` et `SE_BOTS` pour aller plus loin).

Juste après, la garde du disque : toutes les cinq minutes, elle arrête l'essai proprement s'il reste moins de 10 Go.

```bash
cat > ~/se-endurance/garde.sh <<'FIN'
#!/bin/sh
libre=$(df --output=avail -k "$HOME" | tail -1)
[ "$libre" -gt 10485760 ] || touch "$HOME/se-endurance/essai/24h/arreter"
FIN
sudo systemd-run --unit=se-endurance-garde --on-active=5min --on-unit-active=5min \
  --uid="$USER" --setenv=HOME="$HOME" /bin/sh "$HOME/se-endurance/garde.sh"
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
sudo systemctl stop se-endurance-garde.timer
sudo systemctl reset-failed se-endurance 2>/dev/null
docker rm -f -v se-endurance-pg
rm -rf ~/se-endurance/src ~/se-endurance/essai ~/se-endurance/garde.sh
```
