# Administrer un serveur

À la fin de cette page, tu sauras qui joue sur ton serveur, comment expulser ou bannir quelqu'un, réparer un inventaire et être prévenu quand quelque chose va mal.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/admin_console_web.jpg" alt="Console web : joueurs, mesures, sanctions, alertes et annonce" width="760"></p>
<p align="center"><em>La console web livrée avec le serveur, ici avec 24 joueurs simulés.</em></p>

## Créer le premier administrateur

1. Invente un jeton long et difficile à deviner, puis calcule son empreinte :

```bash
server --hash-admin-token "ton-jeton-tres-long"
```

Depuis les sources, remplace `server` par `cargo run --release -p server --`.

2. Crée `admin.toml` à côté de ton fichier `.seserver` et colle l'empreinte affichée :

```toml
version = 1

[[admins]]
name = "Alex"
role = "owner"
token_sha256 = "colle-ici-les-64-caracteres"
```

3. Redémarre le serveur. Le jeton lui-même n'est écrit nulle part : garde-le dans un gestionnaire de mots de passe.

## Ouvrir la console web

Sur la machine du serveur, ouvre `http://127.0.0.1:7900/` et entre ton jeton. Cette adresse ne répond que sur la machine elle-même.

Depuis chez toi, crée un tunnel SSH, puis ouvre la même adresse dans ton navigateur :

```bash
ssh -L 7900:127.0.0.1:7900 utilisateur@mon-serveur.fr
```

L'option `--admin-port` change le port, et `--no-admin-web` ferme la console.

> [!NOTE]
> Dans Docker, la console n'écoute qu'à l'intérieur du conteneur et le tunnel ne suffit pas. Utilise alors le panneau en jeu, ou installe le serveur sans Docker.

## Agir pendant la partie

### Depuis le jeu

Lance le jeu avec ton jeton, puis appuie sur **F10** :

```bash
client --connect mon-jeu.fr:5000 --admin-token "ton-jeton-tres-long"
```

Le jeton peut aussi être dans la variable `SE_ADMIN_TOKEN`. Le panneau liste les joueurs visibles.

| Touche | Action |
|---|---|
| Haut, bas | choisir un joueur |
| K | expulser |
| B | bannir 1 heure |
| M | rendre muet 10 minutes |
| R | revenir 1 minute en arrière |
| U | lever la sanction |

### Depuis la fenêtre du serveur

```
/kick NOM [raison]
/ban NOM [durée] [raison]
/unban NOM
/mute NOM [durée] [raison]
/unmute NOM
/rollback NOM DURÉE
/announce MESSAGE
```

Une durée s'écrit `30s`, `10m`, `2h` ou `7j`. Sans durée, un bannissement ou une mise en sourdine est définitif.

### Avec une IA

Connecte l'IA au serveur lancé avec `--mcp` (voir [Connecter une IA](Connecter-une-IA)), puis demande par exemple :

> Trouve le joueur qui a un million de pièces, montre-moi ce qui a changé depuis dix minutes et propose une solution.

Elle utilise `admin_find_player`, `admin_player_history`, `admin_kick`, `admin_ban`, `admin_mute`, `admin_rollback`, `admin_announce` et `admin_sanctions`. Toutes les voies exécutent le même code et donnent le même résultat.

## Revenir en arrière

Le serveur garde l'état de chaque joueur toutes les 5 secondes, pendant 30 minutes : position, inventaire et statistiques. `/rollback Nina 5m` rend à Nina ce qu'elle avait il y a cinq minutes. Le joueur doit être connecté.

Pour changer ces durées dans `admin.toml`, place ces lignes avant toute section entre crochets :

```toml
history_interval = 5      # secondes entre deux états
history_keep = 360        # nombre d'états par joueur
```

## Donner des droits à une équipe

| Rôle | Peut |
|---|---|
| `owner` | tout, dont exporter et effacer les données d'un joueur |
| `admin` | voir, expulser, bannir, rendre muet, revenir en arrière, annoncer |
| `moderator` | voir, expulser, rendre muet, annoncer |
| `support` | voir seulement |
| `login` | délivrer des jetons de connexion ; réservé à un service, pas à une personne |

Tu peux créer un rôle :

```toml
[[roles]]
name = "animateur"
permissions = ["view", "announce"]
```

Permissions possibles : `view`, `kick`, `ban`, `mute`, `rollback`, `announce`, `manage_roles`, `privacy`, `connect`.

> [!IMPORTANT]
> Un client MCP ayant la permission `run` n'a pas de rôle dans `admin.toml`. Ne donne son jeton qu'à une personne à qui tu confierais tout le serveur.

## Anti-triche

Il est actif d'office. Il repère 13 types d'anomalies : vitesse, téléportation, sortie du monde, or ou objets gagnés trop vite, statistiques impossibles, actions trop rapides, rafales ou paquets falsifiés, spam et insultes, jetons d'administrateur faux, gestes hors de portée.

Après trois avertissements en dix minutes, le joueur est banni une heure. À régler selon ton jeu, car un pouvoir de téléportation ou une grosse récompense peut ressembler à de la triche :

```toml
[anticheat]
bounds = [-600.0, -600.0, 600.0, 600.0]   # limites du monde (m) ; absent : aucune
gold_path = "inventaire.or"               # où ton jeu range l'or, dans le composant Data
gold_per_minute = 5000.0
ban_after = 3                             # 0 : jamais de bannissement automatique
auto_ban_seconds = 3600
```

Commence avec `ban_after = 0` et lis les détections avec `anticheat_reports` avant d'activer les sanctions.

## Modérer la discussion

Le serveur refuse les insultes connues, les liens et plus de 5 messages en 10 secondes. Les messages refusés ou douteux attendent une décision : `moderation_queue` les liste et `moderation_decide` choisit entre ignorer, avertir, rendre muet et bannir.

```toml
[moderation]
messages_per_window = 5
window_seconds = 10.0
blocked_words = ["motinterdit"]
block_links = true
```

Le protocole transporte aussi les signalements entre joueurs, lus par `list_reports` et clos par `resolve_report`. Le client fourni n'a pas encore de bouton pour en envoyer.

## Être prévenu

**Discord.** Crée un webhook dans ton salon et mets son adresse dans la variable d'environnement `SE_DISCORD_WEBHOOK` du serveur. Tu reçois les bannissements, la triche détectée et les ralentissements, à partir d'un tick moyen de 25 ms (`tick_alert_ms`). `admin_alerts` les liste aussi.

**Grafana.** L'adresse `/metrics` de la console donne les mesures au format Prometheus, avec le jeton d'un administrateur. Le dépôt contient une [configuration Prometheus](https://github.com/ThomasGJack/SimpleEngine/blob/main/deploy/prometheus.yml) et un [tableau de bord](https://github.com/ThomasGJack/SimpleEngine/blob/main/deploy/grafana/simpleengine-dashboard.json) à importer.

## Exiger une connexion chiffrée

Avec `secure = true` dans le `.seserver`, les échanges sont chiffrés et un joueur n'entre qu'avec un jeton signé par ton serveur, valable 5 minutes. Sans cette ligne, ils ne sont pas chiffrés.

1. Crée la clé avec `server --new-net-key` et mets-la dans la variable `SE_NET_KEY` du serveur.
2. Ton service de connexion demande un jeton par joueur avec l'outil `admin_connect_token`, sous le rôle `login`.
3. Le joueur entre avec `client --connect-token JETON`.

Ce service, qui vérifie l'identité des joueurs, est à écrire toi-même : le moteur ne le fournit pas.

## Données personnelles

Un joueur peut te demander une copie de ses données ou leur effacement :

- `gdpr_export_player` réunit tout ce que le serveur garde sur lui, dans `admin/exports/` du dossier de sauvegarde ;
- `gdpr_delete_player` efface son compte, son historique et ses messages. Les bannissements en cours restent, sous un pseudonyme. L'effacement est définitif.

Pense aussi à tes archives de sauvegarde, que cet outil ne modifie pas.

**Suite :** [Déployer un serveur](Deployer-un-serveur) · [Multijoueur](Multijoueur) · [Suivre son jeu](Suivre-son-jeu)
