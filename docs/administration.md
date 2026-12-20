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
