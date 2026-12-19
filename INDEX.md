# INDEX — SimpleEngine

À lire **en premier** à chaque session. Dit où se trouve chaque crate, module et fonction publique.
**À mettre à jour dans le même commit** que tout ajout, renommage ou déplacement.

Dernière mise à jour : phase 8 (terminée)

---

## Crates

| Crate | Rôle | Phase | Statut |
|---|---|---|---|
| `core` (paquet `se_core`) | Boucle à pas fixe, temps, scènes | 0–2 | Phase 2 faite (moteur, pas fixe, interpolation, `.sescene`, headless) |
| `ecs` (paquet `se_ecs`) | Composants de base, sérialisation | 2 | Phase 2 faite (`Transform`, `Sprite`, `Name`, registre) |
| `command` (paquet `se_command`) | Commandes, undo/redo, journal | 3 | Phase 3 faite (`Command`, `CommandHistory`, `Journal`, `EntityId`) |
| `render` (paquet `se_render`) | wgpu, sprites, caméra, capture | 1 | Phase 1 faite (fenêtre, sprites, caméra 2D, filtrage, rendu hors écran) |
| `script` (paquet `se_script`) | Luau, sandbox, hot reload | 4 | Phase 4 faite (`ScriptHost`, composant `Script`, API `entity`/`world`/`log`) |
| `mcp` (paquet `se_mcp`) | Serveur MCP et outils | 5 | Phase 5 faite (HTTP 127.0.0.1 + stdio, jeton, permissions, 16 outils) |
| `physics` (paquet `se_physics`) | AABB maison + `rapier2d` | 15 | Phase 15 faite (`RigidBody`, `Collider`, `Physics`, déterministe, 500 objets à 20 Hz) |
| `editor` (paquet `editor`, binaire) | Éditeur egui | 0, 6 | Créé (squelette) |
| `input` | Système d'actions | 7 | À créer |
| `audio` | kira | 7 | À créer |
| `ui` | UI en jeu (taffy) | 7 | À créer |
| `i18n` | Localisation | 7 | À créer |
| `net` (paquet `se_net`) | Protocole, réplication, prédiction, AOI | 8–9 | Phase 8 faite (renet2, handshake versionné, jetons de session, réplication des composants marqués, prédiction, interpolation, latence simulée) |
| `server` (paquet `server`, binaire) | Serveur headless autoritaire | 8 | Phase 8 faite (`.seserver`, scène répliquée, physique, 20 Hz) |
| `client` (paquet `client`, binaire + bibliothèque) | Runtime du jeu | 2, 8 | Phase 2 : affiche une scène ou tourne en `--headless` ; phase 8 : mode multijoueur `--connect` |
| `persist` | PostgreSQL | 10 | À créer |
| `resources` | Ressources, hot reload | 11, 13 | À créer |
| `assets` | Cache, hash, streaming, .sepak | 12 | À créer |
| `pixel` | Éditeur pixel art | 14 | À créer |
| `platform` | Steam | 16 | À créer |

---

## Modules et fonctions publiques

Format : une section par crate, un tableau par module.

<!-- Exemple à suivre :

### core

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `time` | `crates/core/src/time.rs` | `FixedClock`, `FixedClock::tick()` | Pas fixe + accumulateur |
| `scene` | `crates/core/src/scene.rs` | `load_scene()`, `save_scene()` | Lecture/écriture .sescene |

-->

### Racine du dépôt

| Fichier | Rôle |
|---|---|
| `Cargo.toml` | Workspace (membres, MSRV 1.95, `[workspace.package]`, dépendances partagées, lints communs : `unwrap_used`/`expect_used` interdits, `unsafe_code` interdit) |
| `clippy.toml` | Autorise `unwrap`/`expect` dans les tests |
| `rust-toolchain.toml` | Rust stable + `rustfmt` + `clippy` |
| `scripts/ci.sh` / `scripts/ci.ps1` | CI locale : `fmt --check`, `clippy -D warnings`, `build`, `test` |

Convention de nommage : dossier `crates/<nom>`, paquet `se_<nom>` pour les bibliothèques (évite le conflit avec le crate `core` de Rust), nom court pour les binaires (`editor`, `server`, `client`) afin que `cargo run -p editor` fonctionne.

### core (`se_core`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/core/src/lib.rs` | `ENGINE_NAME`, `ENGINE_VERSION`, ré-exports ci-dessous | Identité du moteur |
| `engine` | `crates/core/src/engine.rs` | `Engine` (`new`, `world`, `registry`, `add_fixed_systems`, `tick`, `run_ticks`, `advance`, `alpha`, `step`, `tick_count`, `load_scene`, `save_scene`), `Tick`, `FixedStep`, `DEFAULT_TICK_RATE` (20 Hz) | Monde ECS + logique à pas fixe, exécutée sur un seul fil (déterministe) |
| `time` | `crates/core/src/time.rs` | `FixedClock` (`from_hz`, `accumulate`, `alpha`, `step`, `DEFAULT_MAX_TICKS_PER_UPDATE`) | Accumulateur de temps ; rattrapage plafonné à 5 ticks par image |
| `interpolation` | `crates/core/src/interpolation.rs` | `PreviousTransform`, `snapshot_previous_transforms`, `interpolated_transform` | `Transform` du tick précédent, mélange pour le rendu |
| `scene` | `crates/core/src/scene.rs` | `SceneFile`, `SceneEntity`, `SceneOrder`, `SCENE_VERSION`, `SCENE_EXTENSION`, `load_scene`, `load_scene_str`, `save_scene`, `scene_to_string`, `world_to_scene`, `scene_entities` | Lecture/écriture `.sescene` (tout ou rien, sortie déterministe) |
| `headless` | `crates/core/src/headless.rs` | `run_headless`, `HeadlessOptions` (`max_ticks`, `fast`), `HeadlessReport` | Boucle sans fenêtre, temps réel ou accélérée |
| `error` | `crates/core/src/error.rs` | `CoreError` | Erreurs lisibles (ex. « scène « x », entité n° 1 (« arbre ») : composant « Sprite » invalide… ») |

### ecs (`se_ecs`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/ecs/src/lib.rs` | ré-export `bevy_ecs`, éléments ci-dessous | Point d'entrée, sans dépendance graphique |
| `components` | `crates/ecs/src/components.rs` | `Transform` (`translation`, `rotation`, `scale`, `IDENTITY`, `from_xy`, `lerp`), `Sprite` (`image`, `size`, `color`, `filter`, `new`), `SpriteFilter`, `Name` | Composants de base sérialisables |
| `registry` | `crates/ecs/src/registry.rs` | `ComponentRegistry` (`with_base_components`, `register`, `names`, `contains`, `get`, `serialize_entity`, `insert`, `remove`, `has_any`), `SerializedComponents` | Nom de composant (fichiers, futur MCP) ↔ type Rust |
| `error` | `crates/ecs/src/error.rs` | `EcsError` | « composant « Vie » inconnu ; composants enregistrés : Name, Sprite, Transform » |

### command (`se_command`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `command` | `crates/command/src/command.rs` | `Command` (`CreateEntity`, `DeleteEntity`, `SetComponent`, `RemoveComponent`, `Batch` ; `apply`, `kind`), `CommandOutput` | Modification du monde, JSON `{"type": "set_component", …}` ; `apply` renvoie l'inverse ; tout ou rien |
| `history` | `crates/command/src/history.rs` | `CommandHistory` (`execute`, `undo`, `redo`, `undo_len`, `redo_len`, `next_undo_source`, `clear`, champ `journal`), `DEFAULT_HISTORY_LIMIT` | Exécution + piles undo/redo (1000 pas) |
| `journal` | `crates/command/src/journal.rs` | `Journal` (`entries`, `since`, `len`), `JournalEntry`, `JournalAction`, `CommandSource` (`Editor`, `Mcp`, `Script`, `Engine`), `DEFAULT_JOURNAL_LIMIT` | Journal IA : source, commande, résultat |
| `id` | `crates/command/src/id.rs` | `EntityId`, `IdAllocator`, `assign_ids`, `entity_by_id`, `id_of`, `existing_ids`, `world_snapshot` | IDs stables (jamais réutilisés, conservés par undo) |
| `error` | `crates/command/src/error.rs` | `CommandError` | « entité 42 introuvable ; IDs existants : 1, 3 » |

Test de validation : `crates/command/tests/undo_redo.rs` (50 commandes aléatoires puis 50 undo → état identique, puis 50 redo).

### script (`se_script`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `host` | `crates/script/src/host.rs` | `ScriptHost` (`new`, `watch`, `reload`, `check`, `poll_changes`, `run_tick`, `loaded`, `reload_count`, `load_error`, `set_budget`, champ `logs`), `run_scripts` (système exclusif), `DEFAULT_TICK_BUDGET` | Machine Luau sandboxée, un environnement gelé par script, `on_tick(self, dt)` par ordre d'ID |
| `api` | `crates/script/src/api.rs` | (interne) `entity.get/set/remove/create/delete/exists`, `world.query/tick`, `log.info/warn/error` | API exposée ; écritures = `Command::apply` |
| `component` | `crates/script/src/component.rs` | `Script` (`path`), `register_script_component` | Composant « Script » |
| `convert` | `crates/script/src/convert.rs` | (interne) `json_to_lua`, `lua_to_json` | JSON des composants ↔ tables Luau |
| `log` | `crates/script/src/log.rs` | `ScriptLogs` (`push`, `push_lua_error`, `entries`, `since`), `ScriptLog`, `LogLevel` | Console : fichier + ligne |
| `watch` | `crates/script/src/watch.rs` | (interne) `ScriptWatcher` | `notify` sur le dossier des scripts |
| `error` | `crates/script/src/error.rs` | `ScriptError` | Erreurs lisibles |

Test de validation : `crates/script/tests/hot_reload.rs`. Démo : `cargo run -p client -- assets/scenes/script_demo.sescene` puis modifier `assets/scripts/orbit.luau`.

### mcp (`se_mcp`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `server` | `crates/mcp/src/server.rs` | `McpServer` (`start_http`, `start_stdio`, `addr`, `url`, `stop`, champ `requests`), `client_config_snippet` | `rmcp` + `axum` dans un fil `tokio` ; jeton vérifié avant le protocole ; permissions par outil |
| `dispatch` | `crates/mcp/src/dispatch.rs` | `handle_request`, `ToolContext`, `RunState`, `ScreenshotRequest`, `ScreenshotFn` | Exécution des outils sur le fil du moteur ; modifications via `CommandHistory` (source `Mcp`) |
| `tools` | `crates/mcp/src/tools.rs` | `tool_defs`, `ToolDef` | Nom, description, schéma JSON, permission de chaque outil |
| `bridge` | `crates/mcp/src/bridge.rs` | `McpRequest`, `ToolContent` (`Text`, `Json`, `Png`), `ToolReply` | Messages fil MCP ↔ fil moteur |
| `config` | `crates/mcp/src/config.rs` | `McpConfig` (`load_or_create`, `save`, `with_client`, `client_by_token`), `ClientEntry`, `Permission`, `generate_token`, `DEFAULT_PORT` (7878) | Configuration TOML versionnée |
| `journal` | `crates/mcp/src/journal.rs` | `McpLog`, `McpLogEntry` | Journal IA (client, outil, paramètres, résultat) |

Outils : `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene`, `undo`, `redo`, `run`, `pause`, `step`, `screenshot`, `get_logs`, `write_script`, `reload_script`.
Test : `crates/mcp/tests/http_tools.rs` (vrai serveur HTTP, 3 entités, capture, permissions, undo moteur).

### client (binaire `client`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `main` | `crates/client/src/main.rs` | `main()` | Physique installée après les scripts. `cargo run -p client [-- scène.sescene]` ; options `--headless`, `--ticks N`, `--fast`, `--tick-rate HZ`, `--save F`, `--demo-spin`, `--seconds N`, `--filter`, `--no-vsync`, `--assets D`, `--scripts D` (défaut `<assets>/scripts`), `--mcp`, `--mcp-config F`, `--mcp-port N`, `--mcp-stdio CLIENT`, `--paused` ; touches `Ctrl+Z`/`Ctrl+Y`, `Espace` |
| `view` | `crates/client/src/view.rs` | `SceneTextures` (`new`, `get_or_load`, `len`), `collect_sprites`, `find_asset_root`, `sprite_bounds` | Monde ECS → sprites du rendu (interpolés), cache des textures par chemin |
| `capture` | `crates/client/src/capture.rs` | `Capturer` (`new`, `capture`) | Capture PNG hors écran (outil `screenshot`) |
| `mcp_runtime` | `crates/client/src/mcp_runtime.rs` | `McpRuntime` (`pump`, champs `server`, `history`, `run`, `log`, `capturer`) | Branche le serveur MCP sur la boucle du client |
| `net_game` | `crates/client/src/net_game.rs` | `run`, `NetOptions` (`parse`), `NetSession` (`new`, `frame`, `status`, `screenshot`, `player_position`, `finished`), `BotPattern` | Mode multijoueur : `client --connect IP:PORT [--name, --latency-ms, --jitter-ms, --loss, --interp-ms, --bot carre, --protocol-version, --token, --seconds, --headless, --screenshot]` ; ZQSD/flèches |
| `demo` | `crates/client/src/demo.rs` | `spin_scene`, `SPIN_SPEED` | Système de démo qui fait tourner la scène (montre l'interpolation) |

Tests, outils et données :

| Fichier | Rôle |
|---|---|
| `crates/client/tests/headless.rs` | Validation : `--headless` 600 ticks puis arrêt propre ; resauvegarde identique octet pour octet ; cadence temps réel ; erreur lisible |
| `crates/client/tests/render_scene.rs` | Validation : la scène de 1000 sprites se charge et s'affiche (GPU réel) ; interpolation entre deux ticks |
| `crates/client/examples/generate_scene.rs` | `cargo run -p client --example generate_scene -- sortie.sescene [N]` : grille de N sprites |
| `assets/scenes/sprites_1000.sescene` | Scène de validation (1000 sprites) |
| `assets/scenes/demo.sescene` | Petite scène (12 sprites) |
| `assets/scenes/empty.sescene` | Scène vide (point de départ pour l'IA) |
| `assets/scenes/script_demo.sescene` + `assets/scripts/orbit.luau` | Démo phase 4 : sprite piloté par un script rechargé à chaud |

### render (`se_render`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/render/src/lib.rs` | ré-exports ci-dessous | Point d'entrée du crate |
| `window` | `crates/render/src/window.rs` | `WindowRenderer` (`new`, `resize`, `render`, `set_vsync`, `load_png_file`, `sprites_mut`), `FrameStatus` | Surface wgpu d'une fenêtre `winit` ; minimisation (taille 0) et surface perdue gérées |
| `offscreen` | `crates/render/src/offscreen.rs` | `OffscreenRenderer` (`new`, `load_texture`, `render` → `ImageData`) | Rendu sans fenêtre + relecture des pixels (tests, futur `screenshot`) |
| `sprite` | `crates/render/src/sprite.rs`, `sprite.wgsl` | `Sprite` (`texture`, `position`, `size`, `rotation`, `color`, `filter`), `SpriteRenderer` (`load_texture`, `load_png_file`, `draw`, `set_default_filter`, `clear_color`) | Pipeline instancié, un appel de dessin par suite de sprites de même texture + filtrage |
| `camera` | `crates/render/src/camera.rs` | `Camera2d` (`position`, `view_height`, `view_projection`, `visible_size`, `screen_to_world`) | Caméra orthographique, Y vers le haut, 1 unité = 1 m, hauteur visible fixe |
| `filter` | `crates/render/src/filter.rs` | `TextureFilter` (`Nearest`, `Linear`, `toggled`, `FromStr` « nearest »/« linear ») | Filtrage par défaut du projet, surchargeable par sprite |
| `texture` | `crates/render/src/texture.rs` | `ImageData` (dont `to_png`) (`from_png_file`, `from_png_bytes`, `from_rgba`, `pixel`), `TextureId` | Décodage PNG (crate `image`) et envoi au GPU (sRGB) |
| `gpu` | `crates/render/src/gpu.rs` | `GpuContext` (`create_instance`, `default_backends`, `new_headless`, `from_instance`, `adapter_summary`) | Instance, adaptateur, périphérique, file wgpu |
| `error` | `crates/render/src/error.rs` | `RenderError` | Erreurs lisibles (ex. « texture 5 introuvable ; textures chargées : 0, 1 ») |

Tests et démo :

| Fichier | Rôle |
|---|---|
| `crates/render/tests/offscreen.rs` | Rendu GPU réel hors écran : nearest ≠ linear, Y vers le haut, rotation anti-horaire, 1000 sprites, texture inconnue. Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1` |
| `crates/render/examples/sprite.rs` | Démo phase 1 : `cargo run -p se_render --example sprite`. `F`/`Espace` = nearest↔linear, flèches/ZQSD = caméra, molette = zoom, `V` = vsync, FPS dans le titre. Options `--filter`, `--no-vsync`, `--seconds N`, `--stress-resize` |
| `assets/test/smiley_16.png` | Sprite pixel art 16×16 de test |

### physics (`se_physics`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/physics/src/lib.rs` | ré-exports ci-dessous, `rapier2d` | Point d'entrée, sans GPU |
| `aabb` | `crates/physics/src/aabb.rs` | `Aabb` (`new`, `from_center`, `center`, `half_extents`, `translated`, `intersects`, `contains_point`, `penetration`, `move_and_slide`), `AabbHits`, `SlideResult` | Collisions AABB maison (déplacement qui glisse, sans traverser) |
| `components` | `crates/physics/src/components.rs` | `RigidBody` (`new`, `dynamic`, `fixed`, `kinematic` ; champs `kind`, `velocity`, `angular_velocity`, `gravity_scale`, `linear_damping`, `angular_damping`, `lock_rotation`, `ccd`), `BodyKind`, `Collider` (`cuboid`, `circle`, `validate` ; `shape`, `friction`, `restitution`, `density`, `sensor`), `ColliderShape` (`Box`, `Circle`) | Composants « RigidBody » et « Collider » (JSON) |
| `world` | `crates/physics/src/world.rs` | `Physics` (`step`, `body_count`, `collider_count`, `warnings`, `entities_at_point`, `rapier`), `PhysicsConfig` (`gravity`), `DEFAULT_GRAVITY`, `physics_step` (système exclusif), `register_physics_components`, `add_physics_systems`, `install_physics` | Monde `rapier2d` synchronisé avec l'ECS à chaque tick, ordre stable par `EntityId` |
| `error` | `crates/physics/src/error.rs` | `PhysicsError` (`InvalidCollider`, `EntitySkipped`) | « entité 12 ignorée par la physique : RigidBody sans Collider… » |

Tests et démo :

| Fichier | Rôle |
|---|---|
| `crates/physics/tests/determinism.rs` | Validation : 500 objets, 400 ticks à 20 Hz, deux exécutions identiques, budget 50 ms/tick vérifié en release |
| `crates/physics/tests/sync.rs` | Chute, sol, téléportation, vitesse, cinématique qui pousse, suppression, avertissements, sauvegarde → rechargement |
| `crates/physics/tests/mcp.rs` | Pilotage par l'IA : `create_entity` (sol + caisse), `step`, `get_component`, `set_component` (vitesse), erreur lisible |
| `crates/physics/tests/common/mod.rs` | Scène de test : bac + N objets (générateur pseudo-aléatoire déterministe) |
| `crates/physics/examples/physics_demo.rs` | `cargo run --release -p se_physics --example physics_demo -- [--scene F] [--shots DOSSIER] [--ticks N]` : temps par tick, empreinte de l'état, captures GPU |
| `assets/scenes/physics_500.sescene` | Scène de démo : `cargo run -p client -- assets/scenes/physics_500.sescene` |
| `assets/test/box_16.png`, `assets/test/circle_32.png` | Sprites blancs (teintés par `Sprite.color`) |

### net (`se_net`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `protocol` | `crates/net/src/protocol.rs` | `PROTOCOL_VERSION`, `NETCODE_PROTOCOL_ID` (fixe), `CHANNEL_RELIABLE`, `CHANNEL_UNRELIABLE`, `INPUT_REDUNDANCY`, `connection_config`, `ClientMessage` (`Hello`), `ServerMessage` (`Welcome`, `Reject`, `Spawn`, `Update`, `Despawn`), `RejectReason` (`message`), `InputFrame`, `Snapshot`, `SnapshotEntity`, `encode_json`, `decode_json` | Messages fiables en JSON, instantanés et entrées en binaire |
| `server` | `crates/net/src/server.rs` | `NetServer` (`bind`, `local_addr`, `receive`, `apply_inputs`, `send`, `drain_events`, `player_count`, `connection_count`, `tick`, `bytes_sent_last_tick`, `shutdown`), `ServerEvent`, `SessionToken` | Serveur autoritaire : handshake, refus de version, jetons, entrées (une par tick), réplication |
| `client` | `crates/net/src/client.rs` | `NetClient` (`connect`, `update`, `state`, `player`, `client_id`, `session_token`, `entities`, `stats`, `rtt`, `display_transform`, `sync_world`, `connect_attempts`, `disconnect`), `ClientOptions`, `ClientState`, `RemoteEntity`, `PredictionStats`, `DEFAULT_INTERPOLATION_DELAY`, `CONNECT_RETRY`, `CONNECT_ATTEMPTS` | Prédiction + réconciliation du joueur local, interpolation des autres, monde miroir |
| `interpolation` | `crates/net/src/interpolation.rs` | `InterpolationBuffer` (`push`, `sample`, `latest_tick`), `ServerClock` (`advance`, `observe`, `now`) | Affichage ≈ 100 ms dans le passé, horloge serveur lissée |
| `movement` | `crates/net/src/movement.rs` | `MoveInput`, `apply_input`, `DEFAULT_PLAYER_SPEED`, `NetId`, `Replicated`, `Player`, `player_color` | Règle de déplacement unique (serveur + prédiction), marqueurs ECS |
| `replication` | `crates/net/src/replication.rs` | `ReplicationRegistry` (`base`, `add`, `names`, `contains`, `serialize`), `TRANSFORM` | Composants répliqués (registre explicite) |
| `config` | `crates/net/src/config.rs` | `ServerConfig` (`from_toml`, `load`), `SERVER_CONFIG_VERSION`, `SERVER_CONFIG_EXTENSION` | Fichier `.seserver` |
| `lag` | `crates/net/src/lag.rs` | `LaggySocket`, `LagSettings` | Latence / gigue / pertes simulées côté client |
| `codec` | `crates/net/src/codec.rs` | `ByteWriter`, `ByteReader` | Binaire petit-boutiste avec erreurs « message tronqué » |
| `error` | `crates/net/src/error.rs` | `NetError` | « impossible d'écouter sur 0.0.0.0:5000 : … ; choisis un autre port (--port)… » |

Test de validation : `crates/net/tests/two_clients.rs` (2 clients, 100 ms de latence dans chaque sens : prédiction immédiate, aucune image figée ni saut, retard visuel ≈ 170 ms, convergence au cm ; refus « Mets à jour via Steam » ; gigue + 5 % de pertes).

### server (binaire `server`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `main` | `crates/server/src/main.rs` | `main()` | `cargo run -p server -- --headless` ; options `--config F.seserver` (défaut `assets/server.seserver`), `--port`, `--bind`, `--scene`, `--tick-rate`, `--ticks`, `--seconds`. Physique installée, entités de la scène marquées `Replicated`, bilan toutes les 10 s |

Données : `assets/server.seserver`, `assets/scenes/net_arena.sescene`, `assets/net/{player,tile,rock}_16.png`.

### editor (binaire)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `main` | `crates/editor/src/main.rs` | `main()` | Affiche nom + version (squelette) |

---

## Outils MCP implémentés

| Outil | Fichier | Phase |
|---|---|---|
| _(aucun pour l'instant)_ | | |

---

## Formats de fichiers implémentés

| Extension | Lecture | Écriture | Fichier |
|---|---|---|---|
| `.sescene` | `se_core::load_scene` | `se_core::save_scene` | `crates/core/src/scene.rs` |
| `.seserver` | `se_net::ServerConfig::load` | (à la main) | `crates/net/src/config.rs` |
