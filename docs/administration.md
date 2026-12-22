# Administration du serveur (phase 39)

Trois portes d'entrée, **un seul code** (`crates/server/src/admin.rs`, fonction `call`) :

| Porte | Qui | Comment |
|---|---|---|
| MCP | l'IA (Claude…) | outils `admin_*` : « trouve le joueur qui a 1 million d'or, rends-lui son inventaire d'avant et bannis-le » |
| Console web | administrateurs | `http://127.0.0.1:7900/` (jeton d'`admin.toml`) ; à distance : `ssh -L 7900:127.0.0.1:7900 serveur` |
| Panneau en jeu | administrateurs connectés | `client --connect … --admin-token JETON`, **F10** ; ↑↓, K, B, M, R, U |
| Console du serveur | accès local | `/kick nom raison`, `/ban nom 2h raison`, `/unban`, `/mute`, `/unmute`, `/rollback nom 5m`, `/announce …` |

## `admin.toml`

À côté du `.seserver` (ou `--admin-config F`). Aucun jeton en clair : seulement son
empreinte (`server --hash-admin-token JETON`).

```toml
version = 1
history_interval = 5      # un état par joueur toutes les 5 s (rollback)
history_keep = 360        # 30 min d'historique
tick_alert_ms = 25.0      # alerte Discord si le tick moyen dépasse 25 ms

[web]
port = 7900               # 127.0.0.1 seulement ; --admin-port, --no-admin-web

[discord]
webhook_env = "SE_DISCORD_WEBHOOK"   # l'URL du webhook est lue dans cette variable

[[admins]]
name = "Thomas"
role = "owner"            # owner, admin, moderator, support (ou rôle ajouté)
token_sha256 = "…"

[[roles]]
name = "animateur"
permissions = ["view", "announce"]
```

Permissions : `view`, `kick`, `ban`, `mute`, `rollback`, `announce`, `manage_roles`.
`moderator` = view + kick + mute + announce ; `admin` = tout sauf manage_roles.

## Sanctions

Bans et mutes dans `<save-dir>/admin/sanctions.json` (versionné, réécrit à chaque
changement) : un ban vise le **nom et le jeton de session**. Le joueur banni est expulsé
avec la raison, puis sa connexion est refusée (« Tu es banni de ce serveur encore 1 h :
insultes »). Le client ne se reconnecte pas seul après un kick ou un ban.

## Rollback

Le serveur garde les composants de chaque joueur (position, `Data` qui porte
l'inventaire, stats…). `admin_player_history` montre les états et ce qui a changé ;
`admin_rollback` réapplique un état par des `Command::SetComponent` (journal, annulable).

## Métriques et alertes

- `GET /metrics` (jeton) au format Prometheus : joueurs, bots, tick, débit, sanctions,
  compteurs de kicks / bans / rollbacks. `deploy/prometheus.yml` + tableau de bord Grafana
  `deploy/grafana/simpleengine-dashboard.json` (Importer dans Grafana).
- Alertes Discord (bans, serveur surchargé ; triche en phase 41) via le webhook de
  `SE_DISCORD_WEBHOOK`, au plus une par règle et par minute ; aussi visibles dans la
  console web et par `admin_alerts`.

## Protocole

Version 5 : message client `admin`, message serveur `notice` (annonce, kick, ban, mute,
réponse admin, info), refus `banned`.

## Anti-triche, modération et RGPD (phase 41)

### Anti-triche

Le serveur observe chaque joueur et bot (`se_admin::guard`) et reconnaît 13 types de triche :
vitesse, téléportation, sortie du monde (`bounds`), or ou objets gagnés trop vite, vie ou
inventaire impossibles, actions trop rapides (`stats.actions`), rafales de paquets d'entrées,
paquets illisibles ou falsifiés, spam et insultes dans le chat, jetons d'admin faux, gestes et tirs impossibles
(porte ouverte de très loin, tir hors de portée ou « dans le futur » :
`impossible_actions_per_minute`, 5 par défaut). Chaque
détection lève une alerte (Discord si configuré) ; après `ban_after` avertissements
(3 par défaut, en 10 min) le joueur est banni automatiquement (`auto_ban_seconds`).

```toml
[anticheat]
bounds = [-600.0, -600.0, 600.0, 600.0]
gold_path = "inventaire.or"      # chemins dans le composant Data
gold_per_minute = 5000.0
ban_after = 3
```

L'IA lit les détections avec `anticheat_reports` (filtres `player`, `kind`).

### Chat et modération

Les messages du chat passent par le serveur : muet ? trop de messages ? insulte, menace ou
lien ? Les messages refusés ou douteux vont dans une file que l'IA lit (`moderation_queue`)
et tranche (`moderation_decide` : ignore, warn, mute, ban). Les joueurs peuvent signaler
quelqu'un (`NetClient::send_report`) ; l'IA les voit avec `list_reports` et les clôt avec
`resolve_report`.

### Chiffrement

Avec `secure = true` dans le `.seserver`, netcode chiffre et authentifie chaque paquet et
n'accepte que les clients porteurs d'un jeton de connexion signé par la clé du serveur
(`SE_NET_KEY`, créée avec `server --new-net-key`). Le jeton est émis par
`NetServer::issue_connect_token` et remis au client par un canal sûr (service de connexion,
Steam) ; le client le passe dans `ClientOptions::connect_token` (`client --connect-token HEX`).
L'outil `admin_connect_token` émet ce jeton depuis la console web (`POST /api/call`) ou le MCP :
un service de connexion n'a besoin que du rôle intégré `login` (permission `connect`). Pour
un joueur navigateur (`transport` = `webtransport` ou `websocket`), la réponse contient
`page_query`, à ajouter à l'adresse de la page.

### RGPD

- `gdpr_export_player` : tout ce que le serveur garde sur un joueur (compte, état, sanctions,
  historique, messages, signalements, détections), écrit aussi dans `<save-dir>/admin/exports/`.
- `gdpr_delete_player` (`confirm: true`) : supprime le compte en base, la session,
  l'historique, les messages et les détections, et déconnecte le joueur. Les bans en cours
  restent sous un pseudonyme (intérêt légitime : empêcher le retour d'un tricheur). Un joueur
  hors ligne s'efface avec son `token`. Réservé au rôle `owner` (permission `privacy`).
