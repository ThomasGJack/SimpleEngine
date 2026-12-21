# Architecture

```mermaid
flowchart LR
    IA["🤖 IA (Claude, etc.)"] -- MCP --> CMD
    ED["🛠️ Éditeur egui"] --> CMD
    LU["📜 Scripts Luau"] --> CMD
    CMD["Système de commandes<br/>undo · redo · journal IA"] --> ECS[("ECS<br/>bevy_ecs")]
    ECS --> RENDER["Rendu wgpu<br/>2D · 3D · HDR"]
    ECS --> NET["Réseau renet2<br/>AOI · deltas · shards"]
    NET <--> SRV["Serveur autoritaire<br/>20 Hz · headless"]
    SRV --> DB[("PostgreSQL")]
```

## Le workspace

Le moteur est un workspace Cargo d'une cinquantaine de crates. Les bibliothèques s'appellent `se_<nom>` (ex. `se_core`), les programmes ont un nom court.

| Programme | Rôle |
|---|---|
| `editor` | L'éditeur (egui) avec serveur MCP intégré |
| `client` | Le runtime du jeu (fenêtre, ou `--headless`) |
| `server` | Le serveur de jeu autoritaire, sans fenêtre |
| `sebuild` | Le build de distribution d'un jeu (`.sepak`, Steam) |
| `simpleengine-setup` | L'installeur et hub de mises à jour du moteur |

| Famille de crates | Exemples |
|---|---|
| Cœur | `se_core` (boucle, scènes), `se_ecs` (composants), `se_command` (commandes, undo) |
| Rendu | `se_render` (wgpu, 3D, HDR), `se_render2d` (lumières 2D), `se_tilemap`, `se_shader` |
| Scripts et IA | `se_script` (Luau), `se_mcp` (outils MCP), `se_agents`, `se_gen`, `se_gamegen`, `se_brain` (Instinct, mini IA) |
| Réseau | `se_net`, `se_shard`, `se_lobby`, `se_chat`, `se_voice`, `se_persist` (PostgreSQL) |
| Monde | `se_terrain`, `se_world` (streaming), `se_populate`, `se_nav`, `se_building`, `se_vehicle` |
| Personnages | `se_anim`, `se_character`, `se_cloth` |
| Contenu | `se_resources`, `se_assets`, `se_assetpipe`, `se_pixel`, `se_cine`, `se_ui`, `se_i18n`, `se_audio` |
| Gameplay | `se_gameplay`, `se_combat`, `se_physics` |
| Exploitation | `se_admin`, `se_deploy`, `se_build`, `se_platform` (Steam) |

La carte complète, module par module et fonction par fonction, est dans [`INDEX.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/INDEX.md). Les décisions techniques validées sont dans [`docs/decisions.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/decisions.md).

## Développé phase par phase

Le moteur avance par **phases**, organisées par système (cœur, physique, rendu, animation, audio, réseau…) dans [`ROADMAP.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/ROADMAP.md), la ligne directrice actuelle ; les phases terminées sont dans [`docs/roadmap-archive.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/roadmap-archive.md). Chaque phase a un **critère de validation chiffré** vérifié par un test automatisé (par exemple « 1000 bots à 20 Hz, tick moyen sous 5 ms »), et chaque nouveauté doit pouvoir être créée et vérifiée par l'IA via MCP à partir d'une phrase simple. L'avancement est affiché sur [se.simplegames.fr](https://se.simplegames.fr/#roadmap).
