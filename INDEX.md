# INDEX — SimpleEngine

À lire **en premier** à chaque session. Dit où se trouve chaque crate, module et fonction publique.
**À mettre à jour dans le même commit** que tout ajout, renommage ou déplacement.

Dernière mise à jour : phase 68 (dialogues IA maison), après la phase 67, puis les phases 25, 31, 32, 34, 59, 60 et 66

Fichiers racine : `README.md` (présentation), `LICENSE` (GNU GPL v3), `EXCEPTION-JEUX.md` (exception « Jeux libres » : jeux vendables sans redevance, attribution obligatoire), `TRADEMARK.md` (nom et logo réservés au projet officiel ; fichiers du logo dans `assets/branding/`), `CONTRIBUTING.md` (issues, PR, licence des contributions), `CHANGELOG.md` (journal des versions), `SECURITY.md` (signaler une faille), `CODE_OF_CONDUCT.md`. Dépôt : `.github/` (CODEOWNERS, modèles d'issues et de PR, workflows `ci.yml`, `release.yml`, `release-windows.yml`), guide `docs/depot.md`, wiki `docs/wiki/` (publié par `scripts/publish-wiki.ps1`).

---

## Crates

| Crate | Rôle | Phase | Statut |
|---|---|---|---|
| `core` (paquet `se_core`) | Boucle à pas fixe, temps, scènes | 0–2 | Phase 2 faite (moteur, pas fixe, interpolation, `.sescene`, headless) |
| `ecs` (paquet `se_ecs`) | Composants de base, sérialisation | 2, 17 | Phase 2 faite (`Transform`, `Sprite`, `Name`, registre) ; phase 17 : `Transform3d`, `Model3d`, `Camera3d`, `DirectionalLight` |
| `command` (paquet `se_command`) | Commandes, undo/redo, journal | 3 | Phase 3 faite (`Command`, `CommandHistory`, `Journal`, `EntityId`) |
| `render` (paquet `se_render`) | wgpu, sprites, caméra, capture, 3D | 1, 17, 19 | Phase 1 faite (fenêtre, sprites, caméra 2D, filtrage, rendu hors écran) ; phase 17 : `.glb`, caméra perspective, PBR, ombres ; phase 19 : pipeline HDR, post-traitement, préréglages |
| `script` (paquet `se_script`) | Luau, sandbox, hot reload | 4, 58 | Phase 4 faite (`ScriptHost`, composant `Script`, API `entity`/`world`/`log`) ; phase 58 : débogueur, auto-complétion, tests Luau |
| `collab` (paquet `se_collab`) | Édition à plusieurs (humains + IA) | 58 | Phase 58 faite |
| `mcp` (paquet `se_mcp`) | Serveur MCP et outils | 5 | Phase 5 faite (HTTP 127.0.0.1 + stdio, jeton, permissions, 16 outils) ; phase 14 : 7 outils pixel art ; phase 16 : `build_game`, `build_status` |
| `physics` (paquet `se_physics`) | AABB maison + `rapier2d` | 15 | Phase 15 faite (`RigidBody`, `Collider`, `Physics`, déterministe, 500 objets à 20 Hz) |
| `editor` (paquet `editor`, binaire + bibliothèque) | Éditeur egui | 0, 6 | Phase 6 faite (egui_dock, 6 panneaux, Play/Pause/Step/Stop, Paramètres > IA, serveur MCP intégré) |
| `input` (paquet `se_input`) | Système d'actions | 7 | Phase 7 faite (`input.toml`, clavier `winit`, manettes `gilrs`) |
| `audio` (paquet `se_audio`) | kira | 7, 55 | Phase 7 faite (bus musique / effets / UI, moteur muet, réglages TOML) ; phase 55 faite (audio spatial : occlusion, réverbération par pièce, musique dynamique, carte du son) |
| `ui` (paquet `se_ui`) | UI en jeu (taffy) | 7, 56, 64 | Phases 7 et 56 faites (widgets complets, écrans `.seui`, pile d'écrans `UiFlow`, liaisons ECS, thème Forge Doux) ; phase 64 : polices de secours CJK, accessibilité (taille du texte, contraste élevé, sous-titres) |
| `i18n` (paquet `se_i18n`) | Localisation | 7, 64 | Phase 7 faite (clés, JSON par langue, secours, `{arguments}`) ; phase 64 : 10 langues, pluriels, formats, détection système, couverture, textes du moteur intégrés |
| `net` (paquet `se_net`) | Protocole, réplication, prédiction, AOI | 8–9 | Phase 8 faite (renet2, handshake versionné, jetons de session, réplication des composants marqués, prédiction, interpolation, latence simulée) |
| `server` (paquet `server`, binaire) | Serveur headless autoritaire | 8 | Phase 8 faite (`.seserver`, scène répliquée, physique, 20 Hz) |
| `client` (paquet `client`, binaire + bibliothèque) | Runtime du jeu | 2, 8 | Phase 2 : affiche une scène ou tourne en `--headless` ; phase 8 : mode multijoueur `--connect` |
| `persist` (paquet `se_persist`) | PostgreSQL | 10, 29 | Fait : stockage des joueurs, sauvegarde par lots, branché sur le serveur ; phase 29 : objets du monde modifiable (`WorldStore`, table `world_objects`) |
| `building` (paquet `se_building`) | Monde modifiable par les joueurs | 29 | Phase 29 faite (construction sur grille, meubles, creuser, planter, abattre, propriétés / colocataires / clés, persistance, bots bâtisseurs côté serveur) |
| `resources` (paquet `se_resources`) | Ressources façon FiveM, hot reload niveau 1 | 11, 13 | Phase 11 faite (`.seres`, start/stop/restart, paquets client diffusés par `renet2`, console, outils MCP) |
| `assets` (paquet `se_assets`) | Cache, hash, streaming, .sepak | 12 | Phase 12 faite (`.semanifest`, hash SHA-256, serveur HTTP, streaming par zone, purge du cache) ; `.sepak` en phase 16 |
| `pixel` (paquet `se_pixel`) | Pixel art : formats, outils, animation | 14 | Phase 14 faite (`.sesprite`/`.seanim`/`.sepalette`, outils, `SpriteAnimation`, import Aseprite, `PixelEditor`) |
| `platform` (paquet `se_platform`) | Succès, réglages Steam Cloud, overlay ; Steam derrière la feature `steam` | 16 | Phase 16 faite (mode local sans Steam) |
| `chat` (paquet `se_chat`) | Chat : proximité, global, guilde, privé, `/me` `/do`, bulles, filtre, débit, file de traduction IA | 36 | Phase 36 faite |
| `voice` (paquet `se_voice`) | Voix : trames 20 ms IMA ADPCM, routage serveur (proximité, radio, téléphone, canaux), mixage client | 36 | Phase 36 faite |
| `anim` (paquet `se_anim`) | Animation avancée CPU : poses, graphes `.seanimgraph`, blend trees, IK, ragdoll, retargeting, émotes, interactions, motion matching (Allure) | 31, 33 bis, 79 | Phase 31 faite (escalier sans glissement, poignée de main en réseau) ; phase 33 bis faite (ragdoll actif : chute dans l'escalier identique sur 2 clients) ; phase 79 faite (Allure : course, virage, arrêt sans glisser, identiques sur 2 clients) |
| `deploy` (paquet `se_deploy`) | Déploiement en un clic : cibles `.sedeploy`, Docker / SSH+systemd, sauvegardes S3, redémarrages planifiés | 40 | Phase 40 faite |
| `installer` (paquet `installer`, binaire `simpleengine-setup` + bibliothèque) | Installeur SimpleEngine Setup : installation, mises à jour (releases GitHub), réparation, désinstallation, empaquetage | hors roadmap (2026-12-20) | Fait (écrans Braise / Atelier / Hub en rendu logiciel, Windows + Linux) |
| `admin` (paquet `se_admin`) | Administration : rôles, sanctions, historique (rollback), alertes Discord, métriques Prometheus, console web | 39 | Phase 39 faite |
| `build` (paquet `se_build`, + binaire `sebuild`) | `.seproj`, archive `.sepak`, dossier de distribution prêt pour Steam | 16 | Phase 16 faite |
| `debug` (paquet `se_debug`) | Profileur CPU/GPU, Tracy (feature `tracy`), rapports de crash `.secrash`, golden images, régressions de perf `.seperf` | 63 | Phase 63 faite |
| `character` (paquet `se_character`) | Personnages modulaires (sans GPU) : catalogue, `Character` / `.secharacter`, lip sync, réglage `Cloth` | 32 | Phase 32 faite |
| `cloth` (paquet `se_cloth`) | Tissu simulé : énergie + NeDO (poids réels) ou repli classique, CPU (référence) et WGSL | 32 | Phase 32 faite |
| `shard` (paquet `se_shard`) | Sharding : zones sur plusieurs serveurs, transferts invisibles, fantômes, instances | 34 | Phase 34 faite (`.secluster`, hystérésis, fantômes, instances à la demande, 6 outils MCP) |
| `gameplay` (paquet `se_gameplay`) | Gameplay prêt à l'emploi des ressources officielles : transactions atomiques, actions = fonctions Luau = outils MCP | 48–54 | Phases 48-49 faites (inventaire, fabrication, boutiques, échanges, grand livre + audit ; quêtes, dialogues, compétences, métiers) |
| `combat` (paquet `se_combat`) | Combat serveur : compensation de lag, validation des tirs, santé | 35 | Phase 35 faite (`Combat`, `PositionHistory`, `Health`, `Weapon`) |
| `lobby` (paquet `se_lobby`, + binaire `semaster`) | Comptes (Steam, Discord, dev), serveur maître (liste de serveurs), favoris, liste blanche, file d'attente, Steam Datagram Relay | 37 | Phase 37 faite |
| `tilemap` (paquet `se_tilemap`) | Tilemaps carré / iso / hexagonales, auto-tiling, import Tiled `.tmx` | 25 | Phase 25 faite (CPU, sans dépendance graphique) |
| `render2d` (paquet `se_render2d`) | Rendu 2D éclairé : lumières 2D, ombres, normal maps, parallax, météo ; sprites 2.5D | 25 | Phase 25 faite |
| `shader` (paquet `se_shader`) | Shaders de surface WGSL écrits par l'IA : prélude `Surface`, composition dans le PBR, vérification hors GPU (naga) avec ligne/colonne | 23 | Phase 23 |
| `color` (paquet `se_color`) | Filtres de couleur d'accessibilité sans GPU (types, matrices daltonisme), partagés par `se_render` et les réglages de `se_ui` (même sans sa feature `render`) | 64 | Phase 64 |
| `agents` (paquet `se_agents`) | Agents IA spécialisés, branches de scène, sessions rejouables, coût en tokens, mode nuit, passerelle MCP de flotte (OAuth) | 45 | Phase 45 faite |
| `gen` (paquet `se_gen`) | Génération de contenu : texte / image → 3D (retopologie, UV, LOD, squelette), textures, sons, musique, voix, guide de style | 46 | Phase 46 faite |
| `gamegen` (paquet `se_gamegen`) | Un jeu en une conversation : modèles de projets (MMO, survie, RP, life, ferme), niveau, PNJ, quêtes, économie équilibrée, script serveur Luau généré | 47 | Phase 47 faite |
| `terrain` (paquet `se_terrain`) | Terrain : heightmap sculptable, couches peintes, bruit + érosion, recette ou texte → terrain, routes/rivières par splines, grottes, cuisson `.glb` | 26 | Phase 26 faite (`.seterrain`, région 2 km × 2 km créée par l'IA via MCP) |
| `vehicle` (paquet `se_vehicle`) | Véhicules et montures : voiture, moto, bateau, avion, cheval ; physique serveur déterministe + prédiction du conducteur | 30 | Phase 30 faite (`.sevehicle`, 100 véhicules en réseau fluides à 150 ms) |
| `trail` (paquet `se_trail`) | Sillage : enregistrer et rejouer des trajets (véhicules, PNJ, hélicoptères, caméras), relecture déterministe au serveur, mode mixte avec évitement | 85 | Phase 85 faite (`.setrail`, poursuite identique sur deux clients, obstacle évité puis trajet rejoint) |
| `xr` (paquet `se_xr`) | Immersion : réalité virtuelle (poses, rendu stéréo, casque simulé, manettes sur `se_input`, confort, saisie à la main) et joueurs VR en réseau | 84 | Phase 84, partie 1 faite (joueur VR et joueur PC se voient et échangent un objet) ; reste le runtime OpenXR et l'affichage dans un vrai casque |
| `world` (paquet `se_world`) | Streaming de monde (World Partition) : tuiles, chargement asynchrone, intérieurs, instances, plusieurs cartes | 27 | Phase 27 faite (`.seworld`, `WorldStreamer`, traversée de 16 km² validée) |
| `nav` (paquet `se_nav`) | Navigation des PNJ : sol (`Ground`), navmesh auto et dynamique, A* + entonnoir, flow fields, foule à 20 Hz | 28 | Phase 28 faite |
| `brain` (paquet `se_brain`) | **Instinct**, les mini IA locales : cerveaux `.sebrain` (MLP / GRU, poids `f32` ou `i8`), sens, actions, système à 20 Hz, niveau de détail, `brain.decide` en Luau ; dialogues IA maison `talk` (transformeur et tokeniseur écrits de zéro, `.setalk`) | 66-69 | Phases 66-69 faites (1000 PNJ en 1,85 ms par tick ; porteur d'eau 100 % sur 100 cartes jamais vues ; dialogues maison ; mini vies livrées : 200 PNJ en 0,26 ms par tick, jeu buildé à 190 i/s sur 2 cœurs sans GPU) |
| `populate` (paquet `se_populate`) | Remplir le monde : kits modulaires `.sekit` (+ `.glb` générés), végétation (Poisson disk, pinceau), villes procédurales | 28 | Phase 28 faite |
| `proc` (paquet `se_proc`) | **Semis** : génération procédurale par graphes `.seproc` (terrain, forêt, labyrinthe 2D/3D, donjon à clés, grottes, rivières et routes, village, niveaux 2D), déterministe, texte → graphe, aperçu de dessus | 82 | Phase 82 faite (île + forêt + labyrinthe + donjon depuis une phrase, même graine = même monde) |
| `mods` (paquet `se_mods`) | **Greffe** : mods des jeux (`.semod` signé, ordre par dépendances, patchs JSON Merge Patch / JSON Patch, système de fichiers en couches) | 86–90 | Phase 86 faite (voiture ajoutée et texture remplacée sur le jeu compilé, `.sepak` intact, asset fermé refusé) |
| `cine` (paquet `se_cine`) | Cinématiques `.secine`, mode photo, replays `.sereplay`, vidéo AVI MJPEG | 59 | Phase 59 faite (pistes de clés et courbes, caméra de capture, événements, filtres photo, replays par deltas, export vidéo + .mp4 via ffmpeg si présent) |
| `build` (paquet `se_build`, + binaire `sebuild`) | `.seproj`, archive `.sepak`, dossier de distribution prêt pour Steam | 16, 60 | Phase 16 faite ; phase 60 : pipeline d'assets appliqué au build (section `[pipeline]`, archive zstd) |
| `assetpipe` (paquet `se_assetpipe`) | Pipeline d'assets : inutilisés, atlas, KTX2/BC7, imports PSD/FBX/Aseprite | 60 | Phase 60 faite (jeu de démo −90 %) |
| `vcs` (paquet `se_vcs`) | Git intégré (binaire `git` en ligne de commande) | 58 | Phase 58 : statut, diff, historique, commit, branche |
| `store` (paquet `se_store`) | Boutique en jeu : catalogue `.sestore`, achats autoritaires annulables sur le porte-monnaie et l'inventaire du gameplay | 62 | Phase 62 faite (argent réel décrit mais désactivé) |
| `community` (paquet `se_community`) | Actualités et manifeste du launcher, lecture fichier ou URL | 62 | Phase 62 faite |
| `launcher` (binaire `launcher` + bibliothèque) | Launcher : actualités, navigateur de serveurs (serveur maître de la phase 37), version, Jouer (UI `se_ui`) | 62 | Phase 62 faite |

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
| `Cargo.toml` | Workspace (membres, MSRV 1.100, `[workspace.package]`, dépendances partagées, lints communs : `unwrap_used`/`expect_used` interdits, `unsafe_code` interdit) |
| `clippy.toml` | Autorise `unwrap`/`expect` dans les tests |
| `rust-toolchain.toml` | Rust stable + `rustfmt` + `clippy` |
| `scripts/ci.sh` / `scripts/ci.ps1` | CI locale : `fmt --check`, `clippy -D warnings`, `build`, `test` |
| `scripts/perf-check.sh` / `scripts/perf-check.ps1` | Phase 63 : banc `perf_bench` (1000 sprites, release) comparé à `perf/baseline-<os>-<arch>.seperf` (créée au premier lancement, ignorée par git) ; code 1 en cas de régression |
| `scripts/dev-postgres.sh` | PostgreSQL local jetable (`start`/`stop`/`url`) pour `se_persist` et le test de reconnexion |
| `scripts/build-release.ps1` / `.sh` | Build de distribution Windows (cible MSVC, CRT statique) puis `check-dist.ps1` |
| `scripts/check-dist.ps1` | Vérifie les DLL importées par l'exe (aucun CRT dynamique ni Rust) et le lance en headless |
| `.github/workflows/release-windows.yml` | Build de distribution Windows sur GitHub Actions (manuel, tags `v*`, PR touchant build/platform/client) ; artefact `SimpleDemo-windows` |
| `demo.seproj` | Projet de démo (scène 1000 sprites, Steam App 480 = test Valve) |
| `tools/blender/village.py` | Génère la scène de test 3D avec Blender (`blender --background --python …` ou module `bpy`) |
| `tools/blender/personnage.py`, `tools/blender/sol.py` | Phase 18 : personnage rigué (9 os, clips « marche » et « repos ») et sol herbeux de 120 m → `assets/models/personnage.glb`, `sol.glb` |
| `tools/blender/foule.py` | Phase 33 : personnage de foule en 3 niveaux de détail (`personnage_lod0/1/2.glb`, même squelette) et équipements riggés (`chapeau.glb`, `sac.glb`) |
| `tools/blender/personnage.py`, `tools/blender/sol.py` | Phase 18 : personnage rigué et sol herbeux de 120 m → `assets/models/personnage.glb`, `sol.glb`. Phase 31 : 15 os (ajout `avant-bras/main/pied.G/D`, aucun renommé), clips calculés `repos`, `marche` (1,1 m/s), `course` (2,3 m/s), `recul`, `salut`, `poignee_de_main` ; regarde −Z |
| `tools/blender/escalier.py` | Phase 31 : escalier de 8 marches (15 × 30 cm) + palier → `assets/models/escalier.glb` ; `--scene` écrit `assets/scenes/anim31.sescene` (colliders par marche, marcheur avec `FootIk`) |
| `tools/blender/mixamo_to_glb.py` | Phase 31 : FBX Mixamo → `.glb` (module `bpy`, `--clip nom`) ; `--demo` → `assets/models/mixamo_demo.glb` (squelette de test « mixamorig:* », clip `salut_mixamo`) |
| `tools/branding/generer_kit.py`, `icon_glyph.py`, `rendre_png.js`, `icones.py` | Kit logo : dessin vectoriel du monogramme SE, logos texte (police Chakra Petch), bannières, puis rendu PNG (Playwright) et `.ico`/`.icns`/favicon → `assets/branding/` |
| `Dockerfile` / `.dockerignore` / `docker-compose.yml` | Image du serveur (phase 40) : build release du seul `server`, Debian slim, non-root, volume `/data`, `HEALTHCHECK` ; compose serveur + PostgreSQL |
| `scripts/deploy-linux.sh` | Installation Linux + unité systemd (idempotent, `--dry-run`, `--prefix`, `--systemd-dir`) |
| `scripts/install-service.ps1` | Windows : tâche planifiée au démarrage (SYSTEM, relance auto), pare-feu UDP, `-Uninstall`, `-DryRun` |
| `scripts/test-deploy-local.sh` | Validation phase 40 en local (Docker) |
| `docs/deploiement.md` | Guide du déploiement (cibles, mesures, S3, redémarrages planifiés) |
| `docs/administration.md` | Guide de l'administration (admin.toml, rôles, sanctions, rollback, console web, panneau en jeu, Grafana, Discord) |
| `deploy/prometheus.yml`, `deploy/grafana/simpleengine-dashboard.json` | Prometheus + tableau de bord Grafana des métriques du serveur |
| `docs/nedo.md` | Étude NVIDIA NeDO (tissus appris) et plan d'intégration en calcul wgpu |
| `docs/ui-design.md` + `docs/ui/maquettes/` | Design complet de l'UI (thème Forge Doux) : jetons, composants, 14 écrans de jeu, 7 écrans d'éditeur, outils MCP `ui_*` (phases 56-57) ; `docs/ui/moteur/` : captures réelles du moteur |

Convention de nommage : dossier `crates/<nom>`, paquet `se_<nom>` pour les bibliothèques (évite le conflit avec le crate `core` de Rust), nom court pour les binaires (`editor`, `server`, `client`) afin que `cargo run -p editor` fonctionne.

### core (`se_core`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/core/src/lib.rs` | `ENGINE_NAME`, `ENGINE_VERSION`, ré-exports ci-dessous | Identité du moteur |
| `engine` | `crates/core/src/engine.rs` | `PressedKeys` (touches enfoncées, noms en minuscules), `Engine` (`new`, `world`, `registry`, `add_fixed_systems`, `tick`, `run_ticks`, `advance`, `alpha`, `step`, `tick_count`, `load_scene`, `save_scene`), `Tick`, `FixedStep`, `DEFAULT_TICK_RATE` (20 Hz) | Monde ECS + logique à pas fixe, exécutée sur un seul fil (déterministe) |
| `time` | `crates/core/src/time.rs` | `FixedClock` (`from_hz`, `accumulate`, `alpha`, `step`, `DEFAULT_MAX_TICKS_PER_UPDATE`) | Accumulateur de temps ; rattrapage plafonné à 5 ticks par image |
| `interpolation` | `crates/core/src/interpolation.rs` | `PreviousTransform`, `PreviousTransform3d`, `snapshot_previous_transforms`, `interpolated_transform`, `interpolated_transform3d` | `Transform` / `Transform3d` du tick précédent, mélange pour le rendu |
| `animation` | `crates/core/src/animation.rs` | `advance_animators` | Avance le temps des `Animator` à chaque tick (ajouté par défaut dans `Engine::new`) |
| `prefab` | `crates/core/src/prefab.rs` | `PrefabFile` (`from_json`, `to_json`), `PrefabEntity`, `ResolvedEntity`, `Placement` (`from_json`), `load_prefab`, `resolve_prefab`, `resolve_prefab_file`, `place`, `merge_patch`, `PREFAB_VERSION`, `PREFAB_EXTENSION` | Phase 60 : `.seprefab` (JSON versionné) ; prefabs imbriqués (`prefab` + transform local), variantes (`base` + `overrides` par chemin « parent/enfant », fusion JSON), cycles et chemins inconnus signalés avec la liste de l'existant |
| `engine::advance_environment` | `crates/core/src/engine.rs` | `advance_environment` | Phase 22 : avance l'heure et la neige accumulée de l'`Environment` à chaque tick (appelé par `Engine::tick`) |
| `scene` | `crates/core/src/scene.rs` | `SceneFile`, `SceneEntity`, `SceneOrder`, `SCENE_VERSION`, `SCENE_EXTENSION`, `load_scene`, `load_scene_str`, `save_scene`, `scene_to_string`, `world_to_scene`, `scene_entities` | Lecture/écriture `.sescene` (tout ou rien, sortie déterministe) |
| `headless` | `crates/core/src/headless.rs` | `run_headless`, `HeadlessOptions` (`max_ticks`, `fast`), `HeadlessReport` | Boucle sans fenêtre, temps réel ou accélérée |
| `error` | `crates/core/src/error.rs` | `CoreError` | Erreurs lisibles (ex. « scène « x », entité n° 1 (« arbre ») : composant « Sprite » invalide… ») |

### ecs (`se_ecs`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/ecs/src/lib.rs` | ré-export `bevy_ecs`, éléments ci-dessous | Point d'entrée, sans dépendance graphique |
| `components` | `crates/ecs/src/components.rs` | `Transform` (`translation`, `rotation`, `scale`, `IDENTITY`, `from_xy`, `lerp`), `Sprite` (`image`, `size`, `color`, `filter`, `region` [x, y, l, h] = frame de spritesheet, `new`), `SpriteFilter`, `Name` | Composants de base sérialisables |
| `scatter` | `crates/ecs/src/scatter.rs` | `ScatterField` (`model`, `count`, `area`, `seed`, `scale`, `draw_distance`, `cell_size`, `lod1_distance`, `impostor_distance`, `new`, `validate`, `MAX_COUNT`) | Phase 21 : champ d'occurrences massif (forêt d'un million d'arbres en un composant, centré sur le `Transform3d`) |
| `environment` | `crates/ecs/src/environment.rs` | `Environment` (`time_of_day`, `day_length`, `weather`, `wind`, `season`, `snow`, `advance`, `sun_direction`, `sun_height`), `Weather` (`ALL`, `name`, `parse`, `cloud_cover`, `fog_density`, `precipitation`), `Season` (`ALL`, `name`, `parse`, `foliage_tint`, `sun_max_elevation`), `Water`, `WaterKind`, `GrassField` | Phase 22 : environnement d'une scène ou d'un serveur (une entité), surfaces d'eau (océan, lac, rivière), prairies d'herbe dense |
| `material` | `crates/ecs/src/material.rs` | `Material3d` (`shading`, `pattern`, `style`, `outline`, `shader`, `validate`), `Shading`, `Pattern`, `MaterialStyle`, `Decal3d`, `DecalShape`, `ParticleEmitter` (`MAX_PARTICLES`, `validate`), `EmitterShape`, `ParticleBlend`, `RenderStyle`, `Style` (enums : `ALL`, `name`, `parse`) | Phase 23 : matériaux étendus (SSS, tissu, cheveux, verre, unlit, motifs procéduraux, toon, contour, shader WGSL), décalques, émetteurs de particules GPU, style de rendu global (réaliste, toon, PS1, peint) |
| `material_text` | `crates/ecs/src/material_text.rs` | `material_from_text`, `effect_from_text`, `Parsed` (`value`, `recognized`, `ignored`) | Phase 23 : texte libre FR/EN (« métal rouillé », « feu magique bleu ») → `Material3d` / `ParticleEmitter` par mots-clés |
| `store_list_items`, `store_add_item`, `store_purchase` (groupe « boutique »), `post_news` (groupe « communauté ») | `crates/mcp/src/community.rs` | 62 |
| `material` (phase 24) | `crates/ecs/src/material.rs` | `AdvancedRendering` (`upscaler`, `render_scale`, `sharpness`, `target_fps`, `min_scale`, `raytracing`, `validate`), `Upscaler` (off, bilinear, fsr), `RayTracing` (off, shadows), ressources `GpuCapabilities` (`adapter`, `ray_query`, `path_tracing`, `reason`) et `PathTraceRequest` (`samples`, `bounces`) | Phase 24 : réglage de qualité du rendu (agrandissement FSR 1, résolution dynamique, ombres ray tracées) ; capacités GPU posées par la capture |
| `components3d` | `crates/ecs/src/components3d.rs` | `Transform3d` (`translation`, `rotation` en degrés, `scale`, `IDENTITY`, `from_xyz`, `quat`, `matrix`, `forward`, `lerp`), `Model3d` (`model`, `tint`, `new`), `Camera3d` (`fov`, `near`, `far`, `target`), `DirectionalLight` (`direction`, `color`, `intensity`, `ambient`, `shadows`), `Animator` (`clip`, `time`, `speed`, `looping`, `new`) | Composants 3D (phases 17-18), enregistrés dans le registre de base |
| `components2d` | `crates/ecs/src/components2d.rs` | `Lighting2d` (`ambient`, `enabled`, `shadows`), `Light2d` (`kind` point/spot, `color`, `intensity`, `radius`, `height`, `direction`/`angle` en degrés, `shadows`), `Light2dKind`, `Occluder2d` (`size`), `SpriteNormal` (`image`), `ParallaxLayer` (`factor`, `repeat_x`, `repeat_y`), `Weather2d` (`kind` clear/rain/snow/fog, `intensity`, `wind`, `seed`), `Weather2dKind`, `PixelStyle` (`rotsprite`, `palette_swap`, `outline`), `Tilemap` (`shape`, `width`, `height`, `cell_size`, `tileset`, `tile_px`, `columns`, `tiles` (0 = vide, n = tuile n−1, lignes de bas en haut, bits de retournement Tiled), `terrain`, `autotile`, `occludes_light`), `TileShape`, `AutoTileRule`, `TILE_FLIP_H/V/D`, `TILE_ID_MASK`, `Billboard` (`image`, `size`, `mode`, `color`), `BillboardMode` | Phase 25 : composants 2D avancés (tous les champs ont un défaut), enregistrés dans le registre de base |
| `ui_label` | `crates/ecs/src/ui_label.rs` | `UiLabel` (`text`, `position` en px virtuels depuis le haut gauche, `size`, `color` sRGB, `role`, `visible`, `new`) | Phase 43 : texte d'interface (HUD) dans l'ECS, dessiné par le client et la capture, lu par `read_ui` ; registre de base |
| `registry` | `crates/ecs/src/registry.rs` | `ComponentRegistry` (`with_base_components`, `register`, `names`, `contains`, `get`, `serialize_entity`, `insert`, `remove`, `has_any`), `SerializedComponents` | Nom de composant (fichiers, futur MCP) ↔ type Rust |
| `crowd` | `crates/ecs/src/crowd.rs` | `CrowdSettings` (`from_toml`, `to_toml`, `validate`, `FIELDS`), `CROWD_SETTINGS_FILE` (`crowd.toml`), `CROWD_SETTINGS_VERSION`, `CrowdPriority` + `CrowdPriorityLevel` (composant « CrowdPriority » : ami / groupe), `CrowdOutfit` (composant « CrowdOutfit » : pièces `.glb` fusionnées), `CrowdStats` (ressource) | Phase 33 : réglages de foule versionnés, priorité aux amis, équipements, statistiques lues par MCP |
| `error` | `crates/ecs/src/error.rs` | `EcsError` | « composant « Vie » inconnu ; composants enregistrés : Name, Sprite, Transform » |
| `render_settings` | `crates/ecs/src/render_settings.rs` | `RenderSettings` (`quality` + surcharges optionnelles : `render_scale`, `anti_aliasing`, `msaa`, `sharpen`, `tonemap`, `exposure`, `bloom`, `color_grading`, `vignette`, `grain`, `chromatic_aberration`, `depth_of_field`, `motion_blur`, `ssao`, `ssr` ; phase 20 : `shadows`, `contact_shadows`, `gi`, `reflections` ; phase 70 : `lueur` = `LueurOverride`, `LueurModeOption`), `RenderQuality` (`parse`, `NAMES`), `AntiAliasingMode`, `TonemapMode`, `ShadowFilterMode`, `*Override`, ressource `RenderInfo` (`gpu`, `detected_quality`, `effective`, `error`, phase 70 : `lueur` = état JSON de Lueur) | Phase 19 : réglages de rendu de la scène (préréglage + surcharges champ par champ), enregistré dans le registre de base |
| `lights` | `crates/ecs/src/lights.rs` | `PointLight` (`color`, `intensity`, `range`, `shadows`), `ReflectionProbe` | Phase 20 : lumières ponctuelles et sonde de réflexion (position = `Transform3d`), enregistrés dans le registre de base ; l'heure du cycle jour / nuit est celle d'`Environment` (phase 22) |

### command (`se_command`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `command` | `crates/command/src/command.rs` | `Command` (`CreateEntity`, `DeleteEntity`, `SetComponent`, `RemoveComponent`, `WriteFile` (fichier annulable : texte ou base64), `Batch` ; `apply`, `kind`), `CommandOutput` | Modification du monde, JSON `{"type": "set_component", …}` ; `apply` renvoie l'inverse ; tout ou rien |
| `history` | `crates/command/src/history.rs` | `CommandHistory` (`execute`, `undo`, `redo`, `undo_len`, `redo_len`, `next_undo_source`, `clear`, champ `journal` ; phase 58 : `set_record_applied`, `take_applied` = commandes réellement appliquées, IDs résolus, pour la collaboration), `DEFAULT_HISTORY_LIMIT` | Exécution + piles undo/redo (1000 pas) |
| `journal` | `crates/command/src/journal.rs` | `Journal` (`entries`, `since`, `len`), `JournalEntry`, `JournalAction`, `CommandSource` (`Editor`, `Mcp`, `Script`, `Engine`), `DEFAULT_JOURNAL_LIMIT` | Journal IA : source, commande, résultat |
| `id` | `crates/command/src/id.rs` | `EntityId`, `IdAllocator` (phase 58 : `starting_at`, `peek`), `resolve_ids` (dans `command.rs`), `assign_ids`, `entity_by_id`, `id_of`, `existing_ids`, `world_snapshot` | IDs stables (jamais réutilisés, conservés par undo) |
| `anim_api` | `crates/script/src/anim_api.rs` | (interne) `anim.set_param`, `anim.trigger`, `anim.play_emote`, `anim.ragdoll`, `anim.start_interaction`, `anim.push`, `anim.trip`, `anim.ragdoll_state` (phase 33 bis) | Phase 31 : raccourcis Luau vers les composants d'animation (via `Command`) ; test `crates/script/tests/anim_api.rs` |
| `error` | `crates/command/src/error.rs` | `CommandError` | « entité 42 introuvable ; IDs existants : 1, 3 » |

Test de validation : `crates/command/tests/undo_redo.rs` (50 commandes aléatoires puis 50 undo → état identique, puis 50 redo).

### script (`se_script`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `host` | `crates/script/src/host.rs` | `ScriptHost` (`new`, `watch`, `reload`, `check`, `poll_changes`, `run_tick`, `loaded`, `reload_count`, `load_error`, `set_budget`, `set_load_filter`, `load_global`, `unload`, `unload_prefix`, `is_known`, `globals`, `set_tracing`, `tracing`, `traced_lines`, `recent_lines`, champ `logs`), `LoadFilter`, `run_scripts` (système exclusif), `DEFAULT_TICK_BUDGET` | Machine Luau sandboxée, un environnement gelé par script. Par tick : `on_start()` des scripts globaux (re)chargés, `on_tick(dt)` des globaux, puis `on_tick(self, dt)` des entités par ordre d'ID ; phase 44 : trace des lignes exécutées par tick (couverture Luau, activée par `set_tracing`) |
| `flow` | `crates/script/src/flow.rs` | `ScriptFlow` (`from_json`, `to_json`, `validate`, `active_steps`, `successors`), `FlowStep`, `StepKind`, `FlowAuthor`, `auto_flow`, `flow_path_for`, `FLOW_VERSION`, `FLOW_EXTENSION` | Phase 44 : déroulé d'un script en étapes (fichier `<script>.seflow` JSON à côté du `.luau`), écrit par l'IA ou deviné depuis le code ; étapes ↔ plages de lignes pour allumer l'étape en cours |
| `api` | `crates/script/src/api.rs` | (interne) `entity.get/set/remove/create/delete/exists`, `world.query/tick`, `input.key_down(nom)`, `log.info/warn/error` | API exposée ; écritures = `Command::apply` |
| `game` | `crates/script/src/game.rs` | `ScriptActions` (`new`, `record`, `release_all`, `end_tick`, `pressed`, `just_pressed`, `just_released`, `value`, `known`), `ScriptAudio` (`push`, `drain`, `volume`, `pending`), `AudioRequest` (dont `MusicState`, phase 55), `ScriptI18n`, `AUDIO_BUSES`, `MAX_PENDING_AUDIO` | Ressources ECS entre scripts et jeu : fronts gardés jusqu'au tick suivant, file audio jouée par la fenêtre |
| `component` | `crates/script/src/component.rs` | `Script` (`path`), `Data` (objet JSON libre), `register_script_component` | Composants « Script » et « Data » (état de gameplay des scripts, dans l'ECS) |
| `convert` | `crates/script/src/convert.rs` | (interne) `json_to_lua`, `lua_to_json` | JSON des composants ↔ tables Luau |
| `log` | `crates/script/src/log.rs` | `ScriptLogs` (`push`, `push_lua_error`, `entries`, `since`), `ScriptLog`, `LogLevel` | Console : fichier + ligne |
| `watch` | `crates/script/src/watch.rs` | (interne) `ScriptWatcher` | `notify` sur le dossier des scripts |
| `completion` | `crates/script/src/completion.rs` | `complete(source, line, column, composants)`, `Completion`, `CompletionKind`, `API_DOCS` (table unique de l'API : module, nom, signature, doc FR), `GLOBAL_FUNCTIONS`, `KEYWORDS`, `modules`, `declared_names` | Phase 58 : auto-complétion Luau (mots-clés, API, champs après « module. », composants dans `entity.get/set`, locales du fichier) |
| `testing` | `crates/script/src/testing.rs` | `run_tests(root, registre, fichier?, filtre?)`, `TestReport` (`summary`), `TestCase`, `list_test_files`, `TEST_SUFFIX`, `check_source`, `SyntaxError` | Phase 58 : tests Luau `*.test.luau` dans la sandbox, monde neuf par test : `test`, `expect(v).to_be/to_equal/to_be_truthy/to_be_near`, `expect_error`, `use_script("x.luau")` ; vérification de syntaxe sans hôte |
| `debug` | `crates/script/src/debug.rs` | `DebugPause` (fichier, ligne, raison, entité, pile), `StackFrame`, `breakable_lines` ; méthodes `ScriptHost::set_breakpoint` / `clear_breakpoint` / `clear_breakpoints` / `breakpoints` / `paused` / `debug_continue` / `debug_step` / `debug_eval` | Phase 58 : débogueur Luau. Instrumentation du source (`__se_dbg(fichier, ligne)` en début d'instruction, mêmes numéros de ligne), scripts en coroutines en mode débogage ; un arrêt fige le reste de la file d'appels du tick, le serveur continue ; ligne non arrêtable → lignes proches proposées |
| `error` | `crates/script/src/error.rs` | `ScriptError` (dont `Denied` : refusé par le filtre, `Debug`) | Erreurs lisibles |

Test de validation : `crates/script/tests/hot_reload.rs`. Phase 58 : `crates/script/tests/luau_tests.rs` (tests de `examples/pong/assets/scripts/ball.test.luau`, échecs avec ligne). Phase 58 : `crates/script/tests/debugger.rs`, validation serveur `crates/server/tests/debugger.rs`. Démo : `cargo run -p client -- assets/scenes/script_demo.sescene` puis modifier `assets/scripts/orbit.luau`.

### mcp (`se_mcp`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `server` | `crates/mcp/src/server.rs` | `McpServer` (`start_http`, `start_stdio`, `start_http_with_tools`, `start_stdio_with_tools` (outils propres à une application, ex. le serveur de jeu), `addr`, `url`, `stop`, champ `requests`), `client_config_snippet` | `rmcp` + `axum` dans un fil `tokio` ; jeton vérifié avant le protocole ; permissions par outil |
| `dispatch` | `crates/mcp/src/dispatch.rs` | `handle_request`, `ToolContext`, `RunState`, `ScreenshotRequest`, `ScreenshotFn` | Exécution des outils sur le fil du moteur ; modifications via `CommandHistory` (source `Mcp`) |
| `tools` | `crates/mcp/src/tools.rs` | `tool_defs`, `ToolDef` | Nom, description, schéma JSON, permission de chaque outil |
| `bridge` | `crates/mcp/src/bridge.rs` | `McpRequest`, `ToolContent` (`Text`, `Json`, `Png`), `ToolReply` | Messages fil MCP ↔ fil moteur |
| `config` | `crates/mcp/src/config.rs` | `McpConfig` (`load_or_create`, `save`, `with_client`, `client_by_token`), `ClientEntry`, `Permission`, `generate_token`, `DEFAULT_PORT` (7878) | Configuration TOML versionnée |
| `journal` | `crates/mcp/src/journal.rs` | `McpLog`, `McpLogEntry` | Journal IA (client, outil, paramètres, résultat) |
| `game_data` | `crates/mcp/src/game_data.rs` | (interne) `defs`, `call` | Phase 7 : outils des fichiers de jeu (`input.toml`, traductions, sons), confirmation avant écrasement |
| `model_info` | `crates/mcp/src/model_info.rs` | (interne) `def`, `call` | Phase 18 : outil `inspect_model` (bornes, triangles, matériaux, os, animations d'un `.glb`, sans GPU) |
| `pantin` | `crates/mcp/src/pantin.rs` | `TOOLS` ; (interne) `defs`, `call` | Phase 80 : `pantin_create`, `pantin_inspect`, `pantin_set_key`, `pantin_remove_key`, `pantin_set_ik`, `pantin_layer`, `pantin_mirror`, `pantin_pose`, `pantin_retarget`, `pantin_import`, `pantin_from_text`, `pantin_play`, `pantin_to_cine`, `pantin_export` (groupe « animation (Pantin) » ; `WriteFile` / `SetComponent`, annulables) |
| `crowd` | `crates/mcp/src/crowd.rs` | (interne) `defs`, `call`, `TEST_MODEL` | Phase 33 : `crowd_settings_get`, `crowd_settings_set` (`Command::WriteFile` de `crowd.toml`, annulable), `crowd_stats` (ressource `CrowdStats`), `crowd_spawn_test` (lot `CreateEntity` : grille, amis sur la colonne centrale, caméra + sol + soleil si scène vide), `crowd_set_friends` (lot `SetComponent`/`RemoveComponent` de `CrowdPriority`) |

Outils : `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene`, `undo`, `redo`, `run`, `pause`, `step`, `screenshot`, `get_logs`, `write_script`, `reload_script`, `push_assets` (phase 12 : `ToolContext::asset_server`) ; phase 7 : `list_input_actions`, `set_input_action`, `list_translations`, `set_translation`, `check_sound` ; phase 14 (`pixel.rs`) : `sprite_create`, `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_set_timing`, `anim_generate` ; phase 11 : `list_resources`, `create_resource`, `start_resource`, `stop_resource`, `restart_resource` (`ResourceManager` + `ScriptHost` pris dans le monde comme ressources non-Send ; `write_script` accepte un script de ressource arrêtée). Phase 16 : `build_game`, `build_status` (`crates/mcp/src/build.rs`). Phase 18 : `inspect_model`. Phase 33 (`crowd.rs`) : `crowd_settings_get`, `crowd_settings_set`, `crowd_stats`, `crowd_spawn_test`, `crowd_set_friends`.
| `anim` | `crates/mcp/src/anim.rs` | (interne) `anim_tool_defs`, `ToolContext::call_anim` | Phase 31 : `anim_graph_create`, `anim_graph_set` (`Command::WriteFile`), `anim_inspect`, `anim_set_param`, `anim_play_emote`, `anim_ragdoll`, `anim_foot_ik`, `anim_start_interaction`, `anim_retarget` ; phase 33 bis : `ragdoll_push`, `ragdoll_trip`, `ragdoll_settings`, `ragdoll_state` ; phase 79 (Allure) : `allure_move`, `allure_state`, `allure_database` (groupe « animation ») |
| `audio` | `crates/mcp/src/audio.rs` | (interne) `audio_tool_defs`, `ToolContext::call_audio` | Phase 55 : `audio_probe`, `audio_map`, `list_audio_options`, `set_music_state` (`Command::WriteFile`, annulable), `request_music` |
Test phase 31 : `crates/mcp/tests/anim_tools.rs` (l'IA crée/valide un graphe, règle les paramètres, joue une émote, IK, interaction, ragdoll, retargeting, undo ; phase 33 bis : `ai_drives_active_ragdoll_through_mcp`).
Test phase 56 : `crates/mcp/tests/ui_tools.rs` (l'IA écrit un HUD et un menu pause `.seui` via MCP puis les pilote comme une manette : `ui_input`, `ui_click`, `ui_set`, undo ; importe le menu d'options complet avec `ui_import_template`, touches tirées d'`input.toml`, préréglage de qualité).

| `model_info` | `crates/mcp/src/model_info.rs` | (interne) `def`, `call` | Phase 18 : outil `inspect_model` (bornes, triangles, matériaux, os, animations d'un `.glb`, sans GPU) |
| `catalog` | `crates/mcp/src/catalog.rs` | `AppTools` (ressource : outils propres à l'application), `all_tools`, `tool_group`, `Domain`, `DOMAINS`, `domain_coverage` | Phase 42 : groupes d'outils déduits du nom (aucune déclaration à faire pour un nouvel outil), outils `find_tools` et `tool_coverage` |
| `play` | `crates/mcp/src/play.rs` | `MAX_PLAY_TICKS`, `MAX_VIDEO_FRAMES` ; (interne) `defs`, `call_play` | Phase 43 : l'IA voit et joue — `view_from` (vues `top` / `character`, 2D et 3D), `record_video` (GIF + planche PNG), `read_ui` (composants `UiLabel`), `observe` (entités autour, distance, direction), `press_action` (tient des actions d'`input.toml` N ticks), `playtest_report` (rapport Markdown + erreurs relevées automatiquement) |
| `flow_tools` | `crates/mcp/src/flow_tools.rs` | (interne) `defs`, `call_flow` | Phase 44 : `explain_script` (l'IA écrit le déroulé d'un script en français, validé contre le code, lié au journal IA, annulable) et `get_script_flow` (déroulé + étapes en cours pendant le jeu) |
| `editing` | `crates/mcp/src/editing.rs` | (interne) `defs`, `call_editing` | Phase 42 : `new_scene`, `remove_component`, et branchement de `find_tools` / `tool_coverage` |
| `terrain` | `crates/mcp/src/terrain.rs` | `terrain_tool_defs`, `TerrainCache`, (interne) `call_terrain` | Phase 26 : outils `terrain_create` (texte `description` ou `recipe` JSON, `confirm` pour écraser ; renvoie la recette), `terrain_sculpt`, `terrain_paint`, `terrain_add_spline` (route / rivière), `terrain_add_cave`, `terrain_info`, `terrain_height_at`, `terrain_bake` (chunks `.glb` + entités `Model3d` par `Command`) |
| `vehicle` | `crates/mcp/src/vehicle.rs` | (interne) outils `vehicle_*` | Phase 30 : `vehicle_spawn`, `vehicle_set_params`, `vehicle_create_type` (écrit un `.sevehicle`), `vehicle_enter`, `vehicle_exit`, `vehicle_drive` (entrées pendant N ticks), `vehicle_status` ; modifications par `Command` |
| `world` | `crates/mcp/src/world.rs` | `world_tool_defs`, (interne) `call_world` | Phase 27 : outils `world_*` (streamer créé au premier besoin + système `stream_world` au pas fixe ; fichiers via `Command::WriteFile`, sources et instances = entités, donc annulables) |
| `populate` | `crates/mcp/src/populate.rs` | `install_populate` (composants + systèmes de navigation et de peuplement, appelé par l'éditeur et le client), `DEFAULT_KIT_PATH` ; (interne) `defs`, `call_populate` | Phase 28 : `city_generate`, `vegetation_scatter`, `vegetation_brush` (un `Command::Batch` par appel : `.sekit` + `.glb` manquants écrits par `WriteFile`, entités créées/supprimées) |
| `nav` | `crates/mcp/src/nav.rs` | (interne) `defs`, `call_nav` | Phase 28 : `nav_build`, `nav_path`, `nav_add_obstacle`, `crowd_spawn`, `crowd_status` |
| `environment` | `crates/mcp/src/environment.rs` | (interne) `defs`, `call_environment`, `TOOLS` | Phase 22 : `get_environment`, `set_weather`, `set_time_of_day`, `set_season`, `set_wind` (une action chacun, via `Command::SetComponent`, entité créée au besoin) |
| `brain_train` | `crates/mcp/src/brain_train.rs` | (interne) `defs`, `call_brain_train` | Phase 67 : `brain_set_reward` (section `[training]` + récompense Luau vérifiée), `brain_record_demo` (`.sedemo`), `brain_train` (arrière-plan, ressource `BrainTrainer`), `brain_train_status` (courbe), `brain_stop`, `brain_eval` (cartes jamais vues), `brain_compare` (A/B, avant / après), `brain_freeze` (`confirm`, annulable) ; test `crates/mcp/tests/brain_training_tools.rs` |
| `talk` | `crates/mcp/src/talk.rs` | (interne) `defs`, `call_talk`, `TalkTrainer` | Phase 68 : `talk_set_persona` (composant `TalkNpc`), `talk_add_lore` (section `[world]` du `.setalk` + ressource `TalkLore`), `talk_generate_dataset` (JSON, exemples de l'IA en plus), `talk_train` (affinage itératif en arrière-plan), `talk_status` (`stop`), `talk_save` (`confirm`, annulable), `talk_eval`, `talk_test` ; préfixe `talk_` car `dialogue_` est aux dialogues écrits ; test `crates/mcp/tests/talk_tools.rs` |
| `brain_live` | `crates/mcp/src/brain_live.rs` | (interne) `defs`, `call_brain_live` | Phase 69 : `brain_bench` (banc d'essai, niveau de dialogue conseillé), `brain_learning_status`, `brain_learning_set` (apprentissage pendant la partie, borné), `brain_learning_reset` (retour au cerveau gelé) ; boutons « Banc d'essai » et « Revenir au cerveau gelé » du panneau Instinct |
| `brain` | `crates/mcp/src/brain.rs` | (interne) `defs`, `call_brain` | Phase 66 : `brain_create`, `brain_get`, `brain_set_senses`, `brain_set_actions` (`Command::WriteFile`, `confirm` pour écraser), `brain_attach` (`Command::SetComponent`), `brain_run` (décision immédiate, lecture), `brain_status` ; test `crates/mcp/tests/brain_tools.rs` |
| `materials` | `crates/mcp/src/materials.rs` | (interne) `defs`, `call_materials`, `TOOLS` | Phase 23 : `material_from_text`, `effect_from_text`, `check_shader`, `write_shader` (`Command::WriteFile`, confirmation avant écrasement), `set_render_style` |
| `quality` | `crates/mcp/src/quality.rs` | (interne) `defs`, `call_quality`, `TOOLS` | Phase 24 : `get_render_capabilities`, `set_upscaling`, `set_raytracing` (via `Command`, annulables), `screenshot_path_traced` (erreur lisible sans ray tracing matériel) |

Outils : `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene`, `undo`, `redo`, `run`, `pause`, `step`, `screenshot`, `get_logs`, `write_script`, `reload_script`, `push_assets` (phase 12 : `ToolContext::asset_server`) ; phase 7 : `list_input_actions`, `set_input_action`, `list_translations`, `set_translation`, `check_sound` ; phase 14 (`pixel.rs`) : `sprite_create`, `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_set_timing`, `anim_generate` ; phase 11 : `list_resources`, `create_resource`, `start_resource`, `stop_resource`, `restart_resource` (`ResourceManager` + `ScriptHost` pris dans le monde comme ressources non-Send ; `write_script` accepte un script de ressource arrêtée). Phase 16 : `build_game`, `build_status` (`crates/mcp/src/build.rs`). Phase 18 : `inspect_model`. Phase 19 (`render.rs`) : `get_render_settings`, `set_render_quality`, `set_render_effect` (composant `RenderSettings`, via `Command` ; phase 20 : effets `shadows`, `contact_shadows`, `gi`, `reflections` ; phase 70 : effet `lueur` et `get_lueur`, test `crates/client/tests/lueur_mcp.rs`). Phase 55 : `audio_probe`, `audio_map`, `list_audio_options`, `set_music_state`, `request_music` (`crates/mcp/src/audio.rs`, test `crates/mcp/tests/audio_tools.rs`). Phase 59 (`crates/mcp/src/cine.rs`) : `cine_create`, `cine_add_key`, `cine_list`, `cine_preview`, `cine_export_video`, `photo_capture`, `photo_save`, `replay_record`, `replay_stop`, `replay_play` ; délai moteur étendu à 900 s pour `cine_export_video` et `replay_record` (`server.rs`, `engine_timeout`). Phase 58 (`crates/mcp/src/code.rs`, test `crates/mcp/tests/code_tools.rs`) : `check_script`, `complete_script`, `run_script_tests`, `git_status`, `git_diff`, `git_log`, `git_commit` (groupes « scripts » et « versions (git) » du catalogue). Phase 58 (`crates/mcp/src/debugger.rs`, test `crates/server/tests/debugger.rs`) : `debug_lines`, `debug_set_breakpoint`, `debug_clear_breakpoint`, `debug_state`, `debug_continue`, `debug_step`, `debug_eval` (groupe « débogueur »). Phase 64 (`locale.rs`) : `translation_coverage`, `list_missing_translations`, `set_translations`, `set_language`, `get_accessibility`, `set_accessibility` ; `screenshot` accepte `color_vision`.
Phase 63 (`debug.rs`) : `profile_start`, `profile_stop`, `get_profile`, `export_profile`, `gpu_timings`, `list_crashes`, `read_crash`, `golden_capture`, `golden_check`, `perf_baseline`, `perf_check` ; `dispatch::screenshot_request` (paramètres de capture partagés). Test : `crates/mcp/tests/debug_tools.rs`.
Phase 17 : `screenshot` accepte `eye` / `look_at` (point de vue 3D libre) ; `ScreenshotRequest` a les champs `eye`, `look_at`.
Test phase 11 : `crates/mcp/tests/resource_tools.rs` (l'IA crée, écrit, redémarre et arrête une ressource uniquement par MCP).
Test : `crates/mcp/tests/http_tools.rs` (vrai serveur HTTP, 3 entités, capture, permissions, undo moteur).
Validation phase 43 : `crates/mcp/tests/ai_quest.rs` — un agent qui n'utilise que les outils MCP lit l'objectif (`read_ui`), s'oriente (`observe`), joue (`press_action`), termine la quête de `examples/quete`, filme la fin (`record_video`), trouve le bug volontaire (clé ramassée de trop loin) et écrit `reports/playtest.md`. Démo réelle : `cargo run -p client -- examples/quete/assets/scenes/quete.sescene --mcp --paused`, puis jouer par MCP.
Phase 42 : `crates/mcp/tests/catalog.rs` — chaque outil déclaré est réellement exécuté (jamais « outil inconnu »), a un groupe, une description et un schéma ; `find_tools`, `tool_coverage`, `new_scene`, `remove_component`, `sprite_add_layer`, `sprite_set_layer`, `sprite_remove_layer`, `anim_remove_frame`. **Ajouter un outil** : sa `ToolDef` dans un `defs()` étendu par `tool_defs()` + son bras dans `call` ; ce test vérifie le reste. Les applications (éditeur, serveur) déposent leurs outils propres dans la ressource `AppTools`.

### input (`se_input`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/input/src/lib.rs` | ré-exports, `gilrs` | Le jeu lit des actions, jamais des touches |
| `map` | `crates/input/src/map.rs` | `InputMap` (`new`, `with`, `load`, `from_toml_str`, `to_toml_string`, `bindings`, `actions`, `contains`), `INPUT_MAP_VERSION` | Lecture/écriture `input.toml` (`[actions] nom = ["Key:KeyW", "Pad:South", "PadAxis:LeftStickY+"]`) |
| `binding` | `crates/input/src/binding.rs` | `Binding` (`Key`, `PadButton`, `PadAxis` ; `FromStr`/`Display`), `PhysicalInput`, `key_names`, `pad_button_names`, `pad_axis_names` | Liaisons texte ; touches physiques (`KeyW` = Z en AZERTY) |
| `state` | `crates/input/src/state.rs` | `InputState` (`press`, `release`, `set_axis`, `release_all`, `handle_key_event`, `handle_pad_button`, `update`, `pressed`, `just_pressed`, `just_released`, `value`, `axis`, `last_device`, `set_map`, `set_deadzone`), `InputDevice`, `DEFAULT_DEADZONE` | Actions recalculées une fois par image, zone morte des sticks |
| `gamepad` | `crates/input/src/gamepad.rs` | `Gamepads` (`new`, `available`, `connected`, `poll`) | Manettes `gilrs` ; inactif sans erreur bloquante si pas de pilote |
| `error` | `crates/input/src/error.rs` | `InputError` | « action « jump » : liaison « Key:Espace » invalide : touche inconnue ; exemples : … » |

### audio (`se_audio`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `info` | `crates/audio/src/info.rs` | `SoundInfo`, `sound_info` | Durée, crête, niveau moyen d'un son (outil MCP `check_sound`) |
| `engine` | `crates/audio/src/engine.rs` | `AudioEngine` (`new`, `new_silent`, `new_or_silent`, `output`, `set_volume`, `volume`, `set_master_volume`, `master_volume`, `preload`, `play`, `play_pcm` (phase 36 : bloc PCM mono, voix), `play_music`, `stop_music`, `current_music`, `played_count`, `crossfade_music`, `set_ambience`, `ambience`, `play_spatial`, `update_voice`, `stop_voice`, `voice_finished`, `voice_hearing`, `voice_count`), `VoiceId`, `Bus` (`Music`, `Effects`, `Ui`, `ALL`, `name`, `FromStr`), `AudioOutput`, `volume_to_decibels` | kira : un sous-bus par catégorie, cache des sons, musique en boucle ; moteur muet (backend factice) pour serveur et tests |
| `acoustics` | `crates/audio/src/acoustics.rs` | `Acoustics` (`zone_at`, `ambience`, `hear`), `Hearing`, `Ambience`, `Listener`, `Source`, `Zone`, `Obstacle`, `Aabb`, `ReverbParams`, `REVERB_PRESETS`, `reverb_preset`, `reverb_preset_names`, `distance_attenuation`, `OPEN_CUTOFF_HZ`, `MIN_CUTOFF_HZ` | Phase 55 : calcul déterministe sans carte son — distance, occlusion (segment × boîtes, passe-bas), réverbération selon la pièce |
| `components` | `crates/audio/src/components.rs` | `AudioListener`, `AudioEmitter`, `ReverbZone`, `AudioOccluder` (`effective_absorption`), `MusicTrigger`, `OCCLUDER_MATERIALS`, `register_audio_components`, `entity_pose`, `find_listener`, `collect_acoustics` | Composants ECS de l'audio spatial (placés par `Transform3d` ou `Transform`) |
| `music` | `crates/audio/src/music.rs` | `MusicConfig` (`load`, `save`, `validate`, `state`, `names`, `upsert`), `MusicState`, `MusicDirector` (ressource : `new`, `request`, `trigger`, `release`, `activate`, `is_active`, `desired`, `current`, `update`, `set_config`), `MusicChange`, `MUSIC_CONFIG_FILE`, `MUSIC_CONFIG_VERSION` | Musique dynamique : états à priorité + maintien (`hold_secs`) + fondu ; `assets/audio/music.toml` |
| `spatial` | `crates/audio/src/spatial.rs` | `SpatialAudio` (`new`, `sync`, `voice_of`, `stop_all`), `SpatialReport`, `drive_music`, `hear_all`, `emitter_source`, `load_music_director` | Applique le monde ECS au moteur : une voix kira par source (passe-bas + envoi réverb), réverb de la pièce de l'auditeur, musique |
| `map` | `crates/audio/src/map.rs` | `render_audio_map`, `AudioMap`, `AudioMapOptions`, `MapPlane` | Carte PNG vue de dessus de la propagation du son (outil MCP `audio_map`) |
| `settings` | `crates/audio/src/settings.rs` | `AudioSettings` (`volume`, `set_volume`, `apply`, `load`, `load_or_default`, `save`), `AUDIO_SETTINGS_VERSION` | Volumes du joueur en TOML |
| `error` | `crates/audio/src/error.rs` | `AudioError` | « son « x.ogg » illisible : … (formats acceptés : .ogg, .wav) » |

Fonctionnalité `device` (cpal, carte son) : activée par le client, pas par le serveur ni `se_mcp`. Test : `crates/audio/tests/buses.rs`. Sons de démo (générés) : `assets/audio/*.ogg`.
Phase 55 — validation : `crates/audio/tests/house.rs` (scène `assets/scenes/maison_audio.sescene` : occlusion, réverbération par pièce, musique de combat ; `SE_AUDIO_MAP_OUT=<dossier>` écrit la carte du son). Musiques de démo `music_exploration.ogg`, `music_combat.ogg`, son `radio.ogg` (générés avec ffmpeg). Luau : `audio.music_state(nom, durée?)`, `audio.release_music_state(nom)`.

### terrain (`se_terrain`)

Pur CPU. Repère : x = est, z = sud (nord = −z), y = haut, 1 u = 1 m.

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `terrain` | `crates/terrain/src/terrain.rs` | `Terrain` (`height_at`, `normal_at`, `is_cave`, `ground_below`, `sample`, `apply_dig`, `chunk_grid`, `chunk_rect`, `chunk_at`), `ChunkCoord`, `SurfaceSample` | Terrain complet ; API pour streaming, navigation, construction |
| `heightmap` | `crates/terrain/src/heightmap.rs` | `Heightmap` | Grille de hauteurs, échantillonnage bilinéaire, normales |
| `brush` | `crates/terrain/src/brush.rs` | `Brush`, `BrushKind` (relever, abaisser, lisser, aplatir, bruit), `Falloff` | Sculpture |
| `layers` | `crates/terrain/src/layers.rs` | `Layers`, `LayerDef`, `PaintRules`, `default_layers` | Couches peintes (herbe, roche, sable, terre, neige, route), règles pente/altitude |
| `noise`, `erosion` | `crates/terrain/src/noise.rs`, `erosion.rs` | `ErosionSettings` | Bruit maison déterministe (fbm, ridged, domain warp), érosion |
| `recipe` | `crates/terrain/src/recipe.rs` | `TerrainRecipe`, `Feature`, `Side`, `RECIPE_VERSION` | Recette JSON écrite par l'IA (reliefs positionnés) |
| `describe` | `crates/terrain/src/describe.rs` | `recipe_from_text`, `Interpretation` | Texte libre FR/EN → recette (déterministe) |
| `spline` | `crates/terrain/src/spline.rs` | `TerrainSpline`, `SplineKind` | Routes (aplanit + peint) et rivières (creuse), Catmull-Rom |
| `cave` | `crates/terrain/src/cave.rs` | `Cave` | Tunnels spline + rayon, maillage tube, trou dans le terrain |
| `file` | `crates/terrain/src/file.rs` | `TerrainFile`, `TERRAIN_VERSION`, `TERRAIN_EXTENSION`, `stem_of` | `.seterrain` (JSON) + PNG 16 bits (hauteurs) + PNG (poids) |
| `mesh`, `bake`, `glb` | `crates/terrain/src/mesh.rs`, `bake.rs`, `glb.rs` | `TerrainMesh`, `chunk_mesh`, `chunk_mesh_skirted`, `water_mesh`, `bake`, `bake_color`, `BakeOptions`, `BakeOutput`, `BakedChunk` | Chunks `.glb` (écrivain maison, texture cuite, LOD), plan d'eau, lus par `se_render::ModelData` |
| `component` | `crates/terrain/src/component.rs` | `TerrainComponent`, `TERRAIN_COMPONENT`, `register_terrain_components` | Composant « Terrain » (enregistré dans l'éditeur et le client) |
| `stream` | `crates/terrain/src/stream.rs` | `TerrainTileLoader` (`new`, `chunks_in`) | Branche les chunks cuits dans le streaming `se_world` (`WorldStreamer::add_loader`) : entités régénérables `Name` + `Transform3d` + `Model3d` par tuile |
| `error` | `crates/terrain/src/error.rs` | `TerrainError` | Erreurs lisibles |

Validation : `crates/mcp/tests/terrain_tools.rs` (l'IA crée par MCP une région 2 km × 2 km depuis un texte, cuit, capture aérienne, vérifie reliefs, lac, route plate, grotte).
### trail (`se_trail`) — Sillage, phase 85

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `file` | `crates/trail/src/file.rs` | `TrailFile` (`new`, `validate`, `from_json`, `load`, `to_json`, `duration`, `length`, `cumulative_lengths`, `sample_at`, `at_distance`, `from_waypoints`), `TrailSample`, `TrailInputs`, `TrailKind` (`vehicle`, `npc`, `helicopter`, `camera`, `other`), `TRAIL_VERSION`, `TRAIL_EXTENSION`, `wrap_angle`, `lerp_degrees` | Format `.setrail` (JSON versionné, un échantillon par tick : position, rotation, vitesse, entrées ; `start_state` du véhicule) ; trajets générés par points de passage (Catmull-Rom, vitesse par point, hélicoptère incliné dans les virages) |
| `components` | `crates/trail/src/components.rs` | `TrailPlayback` (`trail`, `mode`, `loop`, `tick`, `distance`, `lateral`, `clearance`, `status`, `avoided`, `message`), `TrailMode` (`exact`, `inputs`, `mixed`), `TrailStatus`, `TrailRecorder`, `TrailObstacle`, `register_trail_components` | Composants « TrailPlayback », « TrailRecorder », « TrailObstacle » |
| `systems` | `crates/trail/src/systems.rs` | `install` (avec les véhicules, avant leur pas fixe), `trail_system`, `record_system`, `playback_system`, `finish_recording`, `LOOKAHEAD_SECONDS`, `LOOKAHEAD_MIN`, `AVOID_MARGIN` | Pas fixe déterministe (ordre des `EntityId`) : `exact` = pose de chaque tick ; `inputs` = état de départ + entrées dans la physique ; `mixed` = suit le trajet, s'écarte de l'obstacle devant (côté opposé) puis rejoint. Un véhicule piloté porte `se_vehicle::ScriptedMotion` |
| `library` | `crates/trail/src/library.rs` | `TrailLibrary` (ressource : `new`, `get`, `insert`, `invalidate`, `loaded`, `root`), `LoadedTrail` | Trajets lus une fois depuis les assets |
| `error` | `crates/trail/src/error.rs` | `TrailError` | Erreurs lisibles |

Outils MCP (`crates/mcp/src/trail.rs`, groupe « véhicules ») : `trail_create`, `trail_record_start`, `trail_record_stop`, `trail_play`, `trail_stop`, `trail_info` ; test `crates/mcp/tests/trail_tools.rs`. Validation : `crates/trail/tests/chase_two_clients.rs` (voiture enregistrée 12 s, fuyard `exact` + poursuivant `mixed` au serveur, 2 clients UDP à 60 ms, écart entre clients 0 mm, avec le serveur ≈ 5 mm, obstacle contourné puis trajet rejoint).

### xr (`se_xr`) — Immersion, phase 84

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `pose` | `crates/xr/src/pose.rs` | `XrPose` (`at`, `forward`, `right`, `yaw`, `in_space`, `matrix`, `is_valid`), `EyeFov` (`symmetric`, `typical`, `projection`), `Eye`, `EyeView` (`view_projection`), `eye_views`, `DEFAULT_IPD`, `Viewport`, `side_by_side` | Rendu stéréo : vue et projection asymétrique par œil (profondeur 0..1), miroir côte à côte |
| `device` | `crates/xr/src/device.rs` | trait `XrDevice` (`name`, `poll`, `haptic`), `SimulatedHeadset` (`standing`, `hand_mut`), `XrFrame`, `ControllerState`, `Hand`, `BUTTON_PRIMARY` / `SECONDARY` / `STICK` / `MENU`, `PRESS_THRESHOLD`, `apply_to_input` | Casque et manettes ; les manettes VR se présentent comme une manette classique : les actions d'`input.toml` marchent sans changement |
| `comfort` | `crates/xr/src/comfort.rs` | `XrSettings` (`xr.toml` : `from_toml`, `to_toml`, `validate`), `XR_SETTINGS_FILE`, `XR_SETTINGS_VERSION`, `Locomotion` (`smooth`, `teleport`), `SnapTurn`, `vignette_amount`, `teleport_target` (arc parabolique), `smooth_move` | Confort : téléportation, rotation par crans, vignette, mode assis, IPD, main dominante |
| `rig` | `crates/xr/src/rig.rs` | `XrRig` (composant répliqué : tête, mains, poignées), `RigMessage`, `UseMessage`, `RIG_MESSAGE_KIND` (`xr_rig`), `USE_MESSAGE_KIND` (`xr_use`), `MAX_RIG_DISTANCE`, `XR_REPLICATED`, `register_xr_components` | Corps VR et messages client → serveur (`ClientMessage::Extension`) |
| `grab` | `crates/xr/src/grab.rs` | `Grabbable` (`reach`), `Held` (`holder`, `slot`), `HoldSlot` (`Hand`, `Carry`), `USE_REACH`, `GIVE_REACH`, `CARRY_OFFSET`, `carry_position`, `nearest_within` | Saisie à la main, port devant soi (PC) |
| `server` | `crates/xr/src/server.rs` | `XrServer` (`tick`, `drain_events`, `teleport_range`), `XrEvent` (`Grabbed`, `Released`, `Teleported`, `Rejected`) | Autorité : poses validées (distance, nombres finis), saisie sur front de poignée, « use » PC (prendre / donner à une main VR serrée), téléportation bornée, objets tenus qui suivent ; branché dans `server::GameServer::tick_simulate` (champ `xr`) |
| `client` | `crates/xr/src/client.rs` | `XrClient` (`new`, `update`, `send`, `send_use`), `XrUpdate` (`movement`, `rig`, `eyes`, `vignette`, `teleport_aim`), `send_use`, `XR_NEAR`, `XR_FAR` | Une image du casque → vues stéréo, entrée de déplacement, message de pose |

Validation : `crates/xr/tests/vr_and_pc_exchange.rs` (vrai serveur 3D, 2 clients UDP à 60 ms : Vera en casque simulé et Paul au clavier se voient — Paul voit la tête et les mains de Vera —, la caisse passe de la main de Vera à Paul puis revient, tout décidé par le serveur).

### vehicle (`se_vehicle`)
| `params` | `crates/vehicle/src/params.rs` | `VehicleKind`, `VehicleParams`, `CarParams`, `MotoParams`, `BoatParams`, `PlaneParams`, `HorseParams` | Réglages par type (allures, endurance et saut du cheval) |
| `physics` | `crates/vehicle/src/physics.rs` | `step`, `initial_state`, `resting_height`, `GRAVITY` | Modèles à pas fixe déterministes, partagés serveur / prédiction |
| `state` | `crates/vehicle/src/state.rs` | `VehicleState`, `STATE_BYTES`, `FLAG_GROUNDED`, `FLAG_IN_WATER`, `FLAG_CRASHED`, `FLAG_EXHAUSTED` | État compact répliqué |
| `components` | `crates/vehicle/src/components.rs` | `Vehicle`, `VehicleControls`, `VehicleAi`, `Seats`, `Seated`, `InputEdge`, `ScriptedMotion` (phase 85 : pas de physique tant qu'un trajet pilote le véhicule), `register_vehicle_components`, `seat_offset` | Composants ECS |
| `seats` | `crates/vehicle/src/seats.rs` | `enter_vehicle`, `exit_vehicle`, `plan_enter`, `plan_exit`, `nearest_free_vehicle`, `seat_transform`, `vehicle_of`, `ENTER_REACH`, `MAX_EXIT_SPEED` | Monter / descendre (conducteur + passagers) |
| `ground` | `crates/vehicle/src/ground.rs` | trait `Ground`, `GroundResource`, `SimpleGround`, `Lake`, `water_depth` | Sol et eau ; `se_terrain::Terrain` l'implémente (hauteur, normale, eau) |
| `file` | `crates/vehicle/src/file.rs` | `VehicleType`, `VEHICLE_TYPE_VERSION`, `VEHICLE_TYPE_EXTENSION`, `default_model_path` | Fichier `.sevehicle` (JSON versionné) |
| `systems` | `crates/vehicle/src/systems.rs` | `install`, `install_server`, `add_replication`, `vehicle_step_system`, `apply_step`, `place_passengers`, `replicate_vehicles`, `REPLICATED_COMPONENTS` | Pas fixe serveur, réplication |
| `net` | `crates/vehicle/src/net.rs` | `VehicleClient` (prédiction + réconciliation lissée, interpolation des autres), `VehicleControlHook`, `install_net_server`, `set_local_controls`, `world_ground`, `VehiclePredictionStats` | Réseau : le joueur conduit son véhicule, crochet `se_net::ControlHook` |
| `bots` | `crates/vehicle/src/bots.rs` | `ai_input`, `bot_start` | Conducteurs simulés |
| `error` | `crates/vehicle/src/error.rs` | `VehicleError` | Erreurs lisibles |
Réseau : `PROTOCOL_VERSION` = 9 (boutons dans les entrées, état de l'entité pilotée dans l'instantané). Validation : `crates/server/tests/vehicles.rs` (`cargo test --release -p server --test vehicles -- --nocapture` : 100 véhicules, 2 clients UDP à 75 ms par sens soit RTT ≈ 150 ms, voiture et cheval). Capture par MCP : `crates/client/tests/vehicles_capture.rs`.

### world (`se_world`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `format` | `crates/world/src/format.rs` | `WorldFile` (`from_json`, `load`, `to_json`, `tile`, `interior`, `size_m`), `TileCoord` (`containing`, `bounds`, `center`, `distance_to`, `file_name`), `TileExtent`, `TileEntry`, `InteriorDef`, `InstanceTemplate`, `parse_tile_scene`, `tile_scene_text`, `WORLD_EXTENSION`, `WORLD_VERSION` | Format `.seworld` (JSON versionné : grille, plage de `WorldId`, intérieurs, modèles d'instance) + un `.sescene` par tuile (`tiles/x_z.sescene`) |
| `partition` | `crates/world/src/partition.rs` | `partition_scene`, `PartitionOptions`, `Partition` (`write`, `world_file_name`), `GLOBAL_SCENE_FILE` | Découpe une grande scène en tuiles ; `WorldId` stables attribués ; entités sans position → `global.sescene` |
| `streamer` | `crates/world/src/streamer.rs` | `WorldStreamer` (ressource : `new`, `open_map`, `update`, `flush`, `set_source`, `remove_source`, `enter_interior`, `exit_interior`, `create_instance`, `destroy_instance`, `enter_instance`, `exit_instance`, `sync_instances`, `status`, `cell_state`, `write_back`, `add_loader`, `map_id`, `map_file`, `map_path`, `reload_map_file`, `instances`, `holes`…), `StreamingConfig`, `CellState`, `Source`, `FrameStats`, `WorldStatus`, `MapSummary`, `SpaceSummary`, `stream_world` (système du pas fixe) | Lecture en fils d'arrière-plan (sondage, jamais réveillés par le fil moteur), application avec budget de temps par image, priorité distance + sens du déplacement, hystérésis charger/décharger, sources multiples (`StreamingSource` ou par nom), plafond d'entités, état modifié gardé au déchargement |
| `loader` | `crates/world/src/loader.rs` | `TileContentLoader` (trait), `TileLoadRequest`, `TilePiece`, `CustomPiece`, `CellKey` | Point d'extension : contenu supplémentaire d'une tuile généré en arrière-plan (chunks de terrain phase 26, végétation…) |
| `components` | `crates/world/src/components.rs` | `MapId`, `InstanceId`, `InteriorId`, `WorldId`, `StreamingSource`, `WorldInstance`, `Dormant`, `TileMember`, `Space` (`of`, `sees`), `entities_in_space`, `ground_position`, `register_world_components` | Espace d'une entité (carte + instance + intérieur) ; `Space::sees` = filtre à brancher dans l'AOI réseau et le rendu ; `WorldInstance` = poignée d'instance pilotée par `Command` |
| `preview` | `crates/world/src/preview.rs` | `render_preview`, `state_color` | Vue de dessus PNG : tuiles chargées / en lecture / en création / en déchargement / déchargées, sources, trajectoire |
| `error` | `crates/world/src/error.rs` | `WorldError` | Erreurs qui disent ce qui manque et ce qui existe (cartes, intérieurs, modèles, instances, sources) |

Tests : `crates/world/tests/traverse.rs` (validation : 4 km × 4 km, 307 200 entités, source à 30 m/s à 60 i/s, temps réel ×4 ; `cargo test --release -p se_world --test traverse -- --nocapture`), `interior_instance.rs`, `state.rs`. Pilotage IA : `crates/mcp/tests/world_tools.rs`.

### ui (`se_ui`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `tree` | `crates/ui/src/tree.rs` | `Ui` (`new`, `clear`, `root`, `panel`, `text`, `image`, `button`, `set_text`, `text_of`, `layout`, `rect`, `focusables`, `focus`, `set_focus`, `navigate`, `hit`, `screen_to_ui`, `handle_input`, `draw_list`, `size`, `font`, `set_text_scale`, `text_scale`, `set_high_contrast`, `high_contrast`), `WidgetId`, `TextStyle`, `ButtonStyle` (thème Forge), `PanelStyle` (`column`, `row`, `with_background`), `UiInput`, `UiResponse` (`activated`, `focus_changed`, `back`, `adjust`), `Nav`, `DEFAULT_VIRTUAL_HEIGHT` (720), `TEXT_SCALE_RANGE` | Widgets + mise en page `taffy` en résolution virtuelle ; navigation spatiale clavier/manette avec retour au bout ; souris |
| `font` | `crates/ui/src/font.rs` | `Font` (`from_file`, `from_bytes`, `default_with_fallbacks`, `with_fallback`, `font_count`, `has_glyph`, `missing_glyphs`, `measure`, `line_height`, `rasterize`), `DEFAULT_FONT`, `CJK_FALLBACK_FONT` | `ab_glyph` ; police variable réglée en graisse 600 ; chaque caractère pris dans la première police qui l'a (Manrope puis Noto Sans CJK) |
| `accessibility` | `crates/ui/src/accessibility.rs` | `AccessibilitySettings` (`validate`, `from_toml`, `to_toml`, `load_or_default`, `save`, `color_matrix`, `apply_to_ui`, `step_text_scale`), `Subtitles` (`say`, `caption`, `update`, `visible`, `clear`, `build`), `SubtitleLine`, `SubtitleKind`, `ACCESSIBILITY_FILE`, `ACCESSIBILITY_VERSION`, `SUBTITLE_SCALE_RANGE`, `MAX_SUBTITLE_LINES` | Phase 64 : réglages d'accessibilité versionnés (TOML) et sous-titres / légendes des sons |
| `render` | `crates/ui/src/render.rs` | `UiRenderer` (`new`, `sprites`, `cached_texts`), `TextureLoader` (fenêtre et hors écran) | Liste de dessin → sprites `se_render` par-dessus la scène, texte net à la taille réelle, cache |
| `draw` | `crates/ui/src/draw.rs` | `DrawCmd` (`Rect`, `Text`, `Image`), `Rect`, `Color`, `srgb`, `hex` | Primitives ; couleurs données en sRGB |
| `error` | `crates/ui/src/error.rs` | `UiError` (`UnknownKey`, `BadValue`, `Screen`, `UnknownScreen`…) | Erreurs lisibles |
| `theme` | `crates/ui/src/theme.rs` | `Theme` (`forge_doux`, `token`, `TOKENS`), module `forge` (couleurs) | Jetons de couleur du thème Forge Doux, utilisables par nom dans les `.seui` |
| `seui` | `crates/ui/src/seui.rs` | `ScreenDoc`, `Node`, `NodeType` (`panel`, `text`, `button`, `toggle`, `slider`, `choice`, `bar`, `slot`, `slots`, `image`, `setting`, `hints`, `radial`), `Bindings`, `build_screen`, `parse_color`, `SEUI_EXTENSION`, `SEUI_VERSION` | Phase 56 : écran d'UI décrit en JSON (`.seui`) → `Ui` |
| `templates` | `crates/ui/src/templates.rs` | `TEMPLATES`, `Template`, `template`, `instantiate`, `ControlRow`, `MAX_CONTROL_ROWS` | Modèles d'écrans livrés avec le moteur (`crates/ui/templates/*.seui` : menu d'options complet, graphismes avec préréglages de qualité, audio, contrôles générés depuis les actions, accessibilité) |
| `flow` | `crates/ui/src/flow.rs` | `UiFlow` (`new`, `scan` (rechargement à chaud), `apply_preset` (préréglages `presets` d'un `.seui`), `open`, `replace`, `reset`, `back`, `stack`, `visible`, `value`, `set_value`, `click`, `frame`, `apply_bindings`, `snapshot`, `slot_activate`, `take_events`, `push_events`…), `Layer`, `FlowEvent`, `FlowSnapshot` | Pile d'écrans (menus, sous-menus, superpositions), valeurs persistantes, actions `open:`/`replace:`/`reset:`/`back`, liaisons `Entité.Composant.champ`, inventaire « prendre / poser » ; ressource ECS non-`Send` |

Test : `crates/ui/tests/focus.rs`. Polices : `assets/fonts/Manrope.ttf` (licence OFL, `assets/fonts/OFL.txt`) ; `assets/fonts/NotoSansCJK-subset.ttf` (Noto Sans SC, graisse 600, sous-ensemble GB2312 + JIS X 0208 + kana, 3,4 Mo, licence OFL, `assets/fonts/OFL-NotoSansCJK.txt`).
Widgets ajoutés dans `tree` (phase 56) : `toggle`, `slider`, `choice`, `bar`, `slot`, `UiValue`, `WidgetInfo`, `set_value`, `set_layout`, `layout_of`, `set_bar_max`, `PanelStyle::with_fill`, `DrawCmd::RoundRect`, `UiRenderer::sprites_layers`. Fonctionnalité `render` (défaut du crate ; le serveur et `se_mcp` s'en passent, le client l'active).

Écrans : `assets/ui/*.seui` (17 : `main`, `servers`, `loading`, `pause`, `options.graphics`, `options.audio`, `options.controls`, `options.accessibility`, `hud`, `inventory`, `chat`, `radial`, `map`, `phone`, `dialogue`, `shop`, `death`).

Tests : `crates/ui/tests/focus.rs`, `crates/ui/tests/screens.rs` (17 écrans chargés, navigation manette, curseurs, superpositions, liaisons ECS, inventaire à la manette). Police : `assets/fonts/Manrope.ttf` (licence OFL, `assets/fonts/OFL.txt`).

### i18n (`se_i18n`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `translator` | `crates/i18n/src/translator.rs` | `Translator` (`new`, `load_dir`, `read_file`, `set_language`, `cycle_language`, `cycle_language_by`, `languages_in_menu_order`, `language`, `language_name`, `languages`, `get`, `t`, `t_args`, `t_count`, `number`, `percent`, `fallback`, `locale`, `insert_locale`, `set_string`, `coverage`, `missing_keys`), `LocaleFile` (`new`, `from_json`, `to_json`, champ `context`), `LOCALE_VERSION`, `LOCALE_EXTENSION` | Un `<langue>.json` par langue (`version`, `language`, `name`, `strings`, `context` facultatif) ; clé absente → langue de secours puis la clé elle-même ; pluriel `clé.one/.few/.many/.other` |
| `plural` | `crates/i18n/src/plural.rs` | `PluralCategory` (`suffix`), `plural_category`, `plural_categories` | Règles CLDR simplifiées (fr/pt : 0-1 singulier ; ru/pl : one/few/many ; ja/zh : une forme) |
| `format` | `crates/i18n/src/format.rs` | `format_number`, `format_integer`, `format_percent`, `format_date` | Séparateurs et dates selon la langue |
| `languages` | `crates/i18n/src/languages.rs` | `SUPPORTED_LANGUAGES`, `LanguageInfo`, `language_info`, `match_language`, `system_language_tags`, `detect_language`, `detect_from_tags` | 10 langues livrées ; langue du système (variables `LANG`… puis `sys-locale`) |
| `coverage` | `crates/i18n/src/coverage.rs` | `language_coverage`, `LanguageCoverage` (`is_complete`), `required_keys`, `RequiredKey`, `placeholders` | Couverture : clés manquantes / en trop, arguments `{…}`, formes de pluriel par langue |
| `engine` | `crates/i18n/src/engine.rs` | `engine_translator`, `engine_locales`, `ENGINE_LOCALES`, `Translator::merge_missing` | Textes du moteur intégrés au binaire (`crates/i18n/locales/*.json`, 10 langues) : mise à jour, réseau, menus communs, accessibilité |
| `error` | `crates/i18n/src/error.rs` | `I18nError` | « langue « de » introuvable ; langues chargées : en, fr » |

### assets (`se_assets`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/assets/src/lib.rs` | ré-exports ci-dessous | Streaming d'assets (niveau 2) |
| `hash` | `crates/assets/src/hash.rs` | `hash_bytes`, `hash_file` | SHA-256 hexadécimal, lecture par blocs |
| `manifest` | `crates/assets/src/manifest.rs` | `AssetManifest` (`scan`, `load`, `from_json`, `to_json`, `save`, `zones`, `changes_to`), `AssetEntry`, `ManifestChanges`, `zone_of`, `MANIFEST_VERSION`, `MANIFEST_EXTENSION`, `COMMON_ZONE` | Format `.semanifest` (JSON : `version`, `revision`, chemin → hash + taille + zone). Zone = `zones/<nom>/…`, sinon `common` |
| `diff` | `crates/assets/src/diff.rs` | `diff`, `AssetDiff`, `ZoneSet` (`All`, `Only`, `only`, `contains`, `check`, `filter`) | Diff client/serveur : à télécharger / à retirer, selon les zones demandées |
| `cache` | `crates/assets/src/cache.rs` | `AssetCache` (`open`, `root`, `index`, `resolve`, `store`, `commit`, `purge`, `object_files`), `resolve_in`, `CACHE_INDEX_FILE` | Cache client : objets `objects/<hash>.<ext>` vérifiés + `index.semanifest` ; purge des objets non référencés |
| `server` | `crates/assets/src/server.rs` | `AssetServer` (`start`, `addr`, `url`, `root`, `manifest`, `republish`, `stop`), `PushReport` | HTTP `axum` dans un fil : `GET /manifest`, `GET /revision?after=N&wait_ms=M` (attente longue = notification), `GET /files/<hash>` |
| `streamer` | `crates/assets/src/streamer.rs` | `AssetStreamer` (`start`, `try_next`, `next_timeout`, `sync_now`, `set_zones`, `stop`), `StreamerConfig`, `AssetEvent` (`Synced`, `Error`), `SyncReport` | Fil d'arrière-plan (`ureq`) : synchronise, attend les nouvelles révisions, réessaie après erreur |
| `error` | `crates/assets/src/error.rs` | `AssetError` | « zone « desert » inconnue ; zones du manifeste : common, foret » |

Tests : unitaires dans chaque module (serveur + streaming réels sur `127.0.0.1`).

### resources (`se_resources`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `manifest` | `crates/resources/src/manifest.rs` | `ResourceManifest` (`new`, `from_toml`, `load`, `to_toml`), `RESOURCE_MANIFEST_VERSION`, `RESOURCE_EXTENSION`, `is_valid_resource_name` | Manifeste `.seres` (TOML) : scripts globaux `server_scripts` / `client_scripts` / `shared_scripts`, `dependencies` |
| `manager` | `crates/resources/src/manager.rs` | `ResourceManager` (`scan`, `refresh`, `install_filter`, `list`, `state`, `start`, `stop`, `restart`, `start_all`, `create`, `client_bundle`, `drain_outbox`, `started`, `root`, `side`), `Side` (`Server`, `Client`, `Local`), `ResourceState`, `ResourceInfo`, `RestartReport` (`summary`) | Découverte, ordre des dépendances (cycles détectés), redémarrage à chaud sans toucher l'ECS ; filtre de l'hôte (pas de `server/` côté client, ressource arrêtée refusée) ; côté serveur, paquets à diffuser |
| `bundle` | `crates/resources/src/bundle.rs` | `ResourceBundle` (`stopped`, `byte_len`), `BundleFile`, `ClientResources` (`new`, `apply`, `install_filter`, `manager`, `applied`) | Scripts `client/` + `shared/` envoyés aux clients (JSON) et appliqués dans leur cache sans déconnexion |
| `console` | `crates/resources/src/console.rs` | `ConsoleCommand` (`parse`, `execute`), `CONSOLE_HELP` | `list`, `start`, `stop`, `restart`, `ensure`, `refresh`, `help` |
| `error` | `crates/resources/src/error.rs` | `ResourceError` | « ressource « x » introuvable ; ressources existantes : a, b » |

Tests : `crates/resources/tests/hot_restart.rs` — 1 serveur + 10 clients (transport en mémoire qui sérialise les paquets en JSON). Validation sur le vrai réseau : `crates/client/tests/net_resources.rs` ; script serveur et script client modifiés, `restart demo` → nouvelle logique des deux côtés, mêmes entités, positions conservées, aucune reconnexion, code serveur jamais envoyé aux clients.

### client (binaire `client`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `main` | `crates/client/src/main.rs` | `main()` | Physique installée après les scripts. `cargo run -p client [-- scène.sescene]` ; options `--headless`, `--ticks N`, `--fast`, `--tick-rate HZ`, `--save F`, `--demo-spin`, `--seconds N`, `--filter`, `--no-vsync`, `--assets D`, `--scripts D` (défaut `<assets>/scripts`), `--mcp`, `--mcp-config F`, `--mcp-port N`, `--mcp-stdio CLIENT`, `--paused`, `--serve-assets ADRESSE:PORT`, `--asset-server URL`, `--asset-cache D`, `--zones Z1,Z2\|all`, `--resources D` (ressources démarrées, console sur l'entrée standard) , `--pak F`, `--project F.seproj`, `--achievement ID`, `--mods D` (phase 86 : dossier des mods, défaut `mods/` à côté de l'exe), `--no-mods` ; sans argument, lance `data.sepak` placé à côté de l'exe ; features `mcp` (défaut ; sans elle `--mcp` est refusé) et `steam` ; erreurs écrites dans `<données joueur>/last_error.txt` ; touches `Ctrl+Z`/`Ctrl+Y`, `Espace` |
| `view` | `crates/client/src/view.rs` | `SceneTextures` (`new`, `get_or_load` → (id, taille), `reload_changed` (rechargement à chaud par date de fichier), `len`, `path_of`, `apply_sync` : textures rechargées en place après un streaming), `collect_sprites`, `find_asset_root`, `sprite_bounds`, `load_image`, `BUILTIN_WHITE` (`"@white"`, carré blanc intégré) | Monde ECS → sprites du rendu (interpolés), cache des textures par chemin |
| `capture` | `crates/client/src/capture.rs` | `Capturer` (`new`, `capture`, `apply_sync`, `gpu_frame_ms` (phase 63)) | Capture PNG hors écran (outil `screenshot`), 2D ou 3D |
| `view3d` | `crates/client/src/view3d.rs` | `SceneModels` (`new`, `get_or_load`, `len`, champ `crowd`), `Scene3d` (`camera_or_framing`, `apply_animations`, `bounds`, champs `palette`, `entities`, `crowd_bounds`, `all_instances`, `settings`), `BillboardItem`, `FieldHost`, `sync_fields` (phase 21 : `ScatterField` → champs massifs), `load_model_data` (`.png` = sprite 2.5D, sinon `.glb`), `has_3d` (dont `Billboard`), `collect_3d`, `render_window` (prend `dt` ; le temps de la scène anime particules et grain), `render_offscreen`, `draw_offscreen` (sans relecture, bancs d'essai), `resolve_post` | Monde ECS → image 3D (caméra de la scène ou cadrage auto, soleil, modèles interpolés; phase 31 : entités à animation avancée → palette d'os CPU à l'instant affiché (`se_anim::entity_palette`)) ; phase 25 : sprites 2.5D tournés vers la caméra ; phase 19 : `RenderSettings` → `PostSettings` (préréglage, `auto` = GPU détecté, puis surcharges), LUT chargée depuis les assets, publie `RenderInfo` ; phase 20 : `PointLight` / `ReflectionProbe` → `Scene3d::point_lights` / `reflection_probe` ; phase 70 : état de Lueur publié dans `RenderInfo::lueur` après chaque image |
| `crowd_view` | `crates/client/src/crowd_view.rs` | `CrowdView` (`new`, `settings`, `settings_error`, `poll_settings`, `set_settings`, `extract`, `stats`, `classic_reasons`), `to_config`, `lod_paths` | Phase 33 : les `Model3d` riggés avec `Animator` (sans `ModelInstance::joints`) passent au chemin foule ; `x_lod0.glb` → `x_lod1/2.glb` ; `crowd.toml` relu à chaud (1 s) ; statistiques rangées dans `CrowdStats` |
| `effects3d` | `crates/client/src/effects3d.rs` | `material_override`, `particle_system`, `decal_instance`, `style_settings`, `ShaderHost`, `ShaderCache` (`resolve`) | Phase 23 : composants ECS → rendu ; shaders `.wgsl` relus à chaud (le dernier shader valide reste en cas d'erreur) |
| `view3d` / `capture` / `effects3d` (phase 24) | `crates/client/src/view3d.rs`, `capture.rs`, `effects3d.rs` | `SceneModels::upscaling_for`, `render_offscreen_path_traced`, `capture::gpu_capabilities`, `effects3d::upscaling` | Phase 24 : `AdvancedRendering` → `Frame3d::upscaling` (résolution dynamique en fenêtre) et ombres RT ; la capture pose `GpuCapabilities` et consomme `PathTraceRequest` |
| `view2d` | `crates/client/src/view2d.rs` | `has_advanced_2d`, `Scene2d` (`new`, `collect`, `reload_changed`), `World2d` (`sprites`, `frame`, `bounds`, champs `lights`, `occluders`, `lighting`, `weather`, `time`), `fit_camera`, `render_offscreen`, `scene_time` | Phase 25 : monde ECS → `se_render2d` (tilemaps, lumières, occulteurs, normal maps, parallax, météo, `PixelStyle` mis en cache par angle) ; utilisé par la fenêtre et `screenshot` dès qu'un composant 2D avancé existe |
| `mcp_runtime` | `crates/client/src/mcp_runtime.rs` | `McpRuntime` (`pump`, champs `server`, `history`, `run`, `log`, `capturer`, `asset_server`) | Branche le serveur MCP sur la boucle du client |
| `keys` | `crates/client/src/keys.rs` | `key_name`, `apply_key`, `release_all` | Clavier winit → ressource `PressedKeys` (noms : `w`, `space`, `arrowup`…) |
| `net_game` | `crates/client/src/net_game.rs` | `run`, `NetOptions` (`parse`, option `--resource-cache D`), `NetScripts` (champs `resources`, `host` : scripts client reçus, exécutés à 20 Hz sur le monde miroir), `NetSession` (champ `scripts`, `new`, `frame`, `status`, `screenshot`, `player_position`, `finished`), `BotPattern` | Mode multijoueur : `client --connect IP:PORT [--name, --latency-ms, --jitter-ms, --loss, --interp-ms, --bot carre, --protocol-version, --token, --seconds, --headless, --screenshot]` ; ZQSD/flèches — phase 18 : rendu 3D si le monde est en 3D, caméra locale qui suit le joueur (`FOLLOW_OFFSET`), `NetSession::player_position_3d` |
| `chat_overlay` | `crates/client/src/chat_overlay.rs` | `ChatOverlay` (`new`, `receive`, `push_message`, `log`, `received`, `bubbles`, `heard`, `voice_samples`, `typing`, `start_typing`, `cancel_typing`, `type_text`, `backspace`, `submit`, `sprites`), `CHAT_LOG_LINES`, `BUBBLE_MAX_CHARS` | Phase 36 : journal du chat + bulles au-dessus des entités (`se_ui`), saisie (`Entrée` / `Échap`), voix mixée jouée sur le bus effets (`se_audio::AudioEngine::play_pcm`) ; champ `chat` de `NetSession` |
| `game_ui` | `crates/client/src/game_ui.rs` | `GameUi` (`load`, `is_open`, `handle_key_event`, `release_all`, `frame`, `sprites`), `resolve_path`, `ui_size`, `UI_DIR`, `UI_FONT` | Phase 56 : écrans `.seui` dans le client (`--ui <écran>`), clavier + manette + souris, liaisons ECS, rechargement à chaud. Démo : `cargo run -p client --example ui_showcase [-- --screen hud \| --screenshots DOSSIER]` |
| `hud` | `crates/client/src/hud.rs` | `Hud` (`new`, `sprites`), `visible_labels` | Phase 43 : composants `UiLabel` dessinés par-dessus la scène (fenêtre et `Capturer`), police du projet ou celle du moteur |
| `admin_panel` | `crates/client/src/admin_panel.rs` | `AdminPanel` (`new`, `is_admin`, `key`, `sprites`, champ `open`), `NOTICE_DURATION` | Phase 39 : bandeau des messages du serveur (8 s) et panneau d'admin F10 (`--admin-token` / `SE_ADMIN_TOKEN`) : ↑↓, K kick, B ban 1 h, M mute 10 min, R rollback 1 min, U lever le mute |
| `update_screen` | `crates/client/src/update_screen.rs` | `UpdateScreen` (`new`, `set_language`, `sprites`) | Phase 13 : bandeau de compte à rebours puis écran plein « Mise à jour en cours » (`se_ui`), dessinés par-dessus la scène en mode multijoueur ; phase 64 : textes du moteur traduits (langue du système) |
| `console` | `crates/client/src/console.rs` | `Console` (`spawn`, `pump`), `execute_line` | Console texte (`restart <ressource>`, `list`…) lue sur stdin, exécutée sur le fil du moteur |
| `demo` | `crates/client/src/demo.rs` | `spin_scene`, `SPIN_SPEED` | Système de démo qui fait tourner la scène (montre l'interpolation) |
| `game` | `crates/client/src/game.rs` | `GameSource` (`from_pak`, `from_project`, `pak_next_to_exe`, `platform_config`), `PlayerSettings`, `SETTINGS_FILE` | Jeu lancé (archive ou projet) et réglages du joueur |
| `game_io` | `crates/client/src/game_io.rs` | `GameIo` (`load`, `reload`, `reload_if_changed`, `handle_key_event`, `release_all`, `before_ticks`, `after_ticks`, `stop`, `has_actions`), `INPUT_FILE`, `I18N_DIR`, champ `accessibility` | `assets/input.toml` + manettes → `ScriptActions` ; `ScriptAudio` → `se_audio` (carte son ouverte au 1er son) ; audio spatial + musique dynamique (`SpatialAudio`, `assets/audio/music.toml`) ; `assets/i18n/` → `ScriptI18n` ; `assets/accessibility.toml` → filtre de couleur de la fenêtre (phase 64) ; relecture auto des fichiers modifiés. Utilisé par le client et l'éditeur |
| `pong` | `crates/client/src/pong.rs` | `Pong` (`new`, `frame`, `sprites`, `set_language`, `set_accessibility`, `color_matrix`, `show`, `screen`, `button_labels`, `focused_label`, `wants_quit`, `camera`, `ui_size`, champ `subtitles`), `Screen` (dont `Accessibility`), `Game`, `PongSettings` (champ `accessibility`, langue du système au 1er lancement), `CLEAR_COLOR` | Démo phase 7 : menu traduit, manette, bus audio, UI en jeu (sans fenêtre, pilotable par les tests) ; phase 64 : 10 langues, écran Accessibilité, légendes des sons, éclair coupé en mouvement réduit |

Tests, outils et données :

| Fichier | Rôle |
|---|---|
| `crates/client/tests/headless.rs` | Validation : `--headless` 600 ticks puis arrêt propre ; resauvegarde identique octet pour octet ; cadence temps réel ; erreur lisible |
| `crates/client/tests/asset_streaming.rs` | Validation phase 12 : texture remplacée côté serveur + `push_assets` → téléchargée en arrière-plan, affichée sans redémarrer (GPU), ancienne purgée du cache. `SE_SHOT_DIR=d` écrit la capture avant/après |
| `crates/client/tests/dist.rs` | Validation phase 16 : le dossier produit par `se_build::build` se lance seul (autre dossier, profil utilisateur vide), extrait `data.sepak` puis réutilise le cache |
| `crates/client/tests/accessibility.rs` | Validation phase 64 : glyphes de tous les textes des 10 langues, menus japonais / chinois / russe, écran Accessibilité au clavier et à la manette, légendes des sons en jeu, réglages enregistrés |
| `crates/client/tests/update_screen.rs` | Phase 13 : rendu GPU du bandeau et de l'écran de redémarrage ; `SE_SHOT_DIR=d` écrit `phase13_ecran_mise_a_jour.png` |
| `crates/client/tests/net_resources.rs` | **Validation phase 11** : 10 clients UDP réels ; script serveur + script client modifiés, `restart demo` → nouvelle logique des deux côtés, PNJ et compteur local conservés, mêmes connexions, aucune déconnexion |
| `crates/client/tests/resources_demo.rs` | Phase 11 : `restart demo` dans la console après modification de la ressource → nouvelle couleur et nouveau rayon, angle conservé (GPU). `SE_SHOT_DIR=d` écrit `phase11_avant_apres.png` |
| `crates/client/examples/capture.rs` | `cargo run -p client --example capture -- scène.sescene sortie.png [L H] [ticks]` : capture hors écran, même rendu que `screenshot` |
| `assets/scenes/donjon_2d.sescene`, `exterieur_2d.sescene`, `tuiles_iso_hex.sescene`, `village_25d.sescene` | Démos phase 25 (lumières + ombres + normal maps + auto-tiling ; parallax + pluie + options pixel art ; iso + hex ; 2.5D). Régénérées par `python3 tools/assets2d/gen.py` (assets `assets/2d/`) |
| `crates/client/tests/render_scene.rs` | Validation : la scène de 1000 sprites se charge et s'affiche (GPU réel) ; interpolation entre deux ticks |
| `crates/client/tests/golden_render.rs` | Validation phase 63 : deux rendus GPU identiques sont conformes, une entité déplacée est détectée avec l'image de diff ; `SE_GOLDEN_OUT=d` écrit référence, rendu et diff |
| `crates/client/examples/perf_bench.rs` | Phase 63 : `cargo run --release -p client --example perf_bench -- [--scene S] [--ticks N] [--out R.seperf] [--check R.seperf] [--threshold P]` (métriques `tick`, `rendu`, `gpu`) |
| `crates/client/tests/script_game_io.rs` | Luau : actions clavier/manette, sons, traductions, erreurs lisibles |
| `crates/client/tests/pong_menu.rs` | Validation phase 7 : menu FR/EN, clavier, manette, volumes séparés, souris |
| `crates/client/examples/pong_menu.rs` | `cargo run -p client --example pong_menu [-- --lang en]` ; `--screenshot f.png --screen main\|options\|game\|pause` (rendu hors écran) |
| `assets/pong/input.toml`, `assets/pong/i18n/*.json` | Actions et textes du Pong (10 langues depuis la phase 64) |
| `crates/client/examples/generate_scene.rs` | `cargo run -p client --example generate_scene -- sortie.sescene [N]` : grille de N sprites |
| `assets/scenes/sprites_1000.sescene` | Scène de validation (1000 sprites) |
| `assets/scenes/demo.sescene` | Petite scène (12 sprites) |
| `assets/scenes/empty.sescene` | Scène vide (point de départ pour l'IA) |
| `assets/scenes/script_demo.sescene` + `assets/scripts/orbit.luau` | Démo phase 4 : sprite piloté par un script rechargé à chaud |
| `assets/scenes/village3d.sescene` | Démo phase 17 : `cargo run -p client -- assets/scenes/village3d.sescene` (caméra, soleil, village Blender) |
| `assets/branding/` | Kit logo officiel (SVG, PNG, `windows/simpleengine.ico`, `macos/simpleengine.icns`, favicon, bannières réseaux et Steam). Guide d'usage : `assets/branding/README.md` |
| `assets/models/village.glb`, `assets/models/tonneau.glb` | Modèles exportés de Blender par `tools/blender/village.py` |
| `crates/client/tests/massive.rs` | Validation phase 21 : l'IA plante un million d'arbres par MCP (`create_entity` + `ScatterField`), capture, change la graine, supprime, annule ; erreur lisible |
| `crates/client/tests/cine_video.rs` | **Validation phase 59** : une IA, uniquement par MCP sur un vrai serveur HTTP, charge le village 3D, crée une cinématique de 30 s (survol de la caméra, soleil, fov, 3 événements), vérifie un aperçu puis l'exporte : AVI MJPEG de 360 images 320×180 à 12 i/s (+ .mp4 si ffmpeg) ; monde restauré. `SE_SHOT_DIR=d` copie vidéo, aperçu, photo et images |
| `crates/client/tests/weather.rs` | Phase 22 (GPU réel) : l'IA construit un paysage par MCP (forêt, lac, rivière, prairie) et capture chaque météo, la nuit et l'automne ; vérifie brouillard, neige, nuit |
| `crates/client/tests/materials.rs` | Phase 23 (GPU réel) : l'IA crée « métal rouillé » et « feu magique bleu » par MCP, écrit un shader de lave, essaie les 4 styles ; captures vérifiées (rouille orangée, feu bleu, lave chaude) |
| `crates/client/tests/quality.rs` | Phase 24 (GPU réel) : l'IA lit les capacités GPU, règle FSR 1 à 50 % et la résolution dynamique, active les ombres RT et capture en path tracing par MCP ; avec `SE_RAYTRACING=off` le RT se coupe proprement (erreur lisible) |
| `crates/client/tests/scene3d.rs` | Validation phase 17 : modèles Blender lus ; l'IA charge la scène, ajoute/déplace un tonneau, change de vue, capture et annule via les outils MCP (GPU réel) |
| `assets/scenes/bots3d.sescene` + `assets/scripts/bot_marche.luau` | Phase 18 : 200 personnages animés qui marchent en cercle (script Luau, corps cinématiques rapier3d), village et sol |
| `crates/client/examples/generate_bots3d.rs` | `cargo run -p client --example generate_bots3d -- [sortie] [N]` : régénère la scène des bots 3D |
| `crates/client/tests/anim31_stairs.rs` | **Validation phase 31 (1/2)** : personnage qui monte l'escalier de `anim31.sescene` (graphe + `FootIk`, sol `ground_height_3d`) ; chaque appui : glissement < 2 cm, cheville à < 2 cm de sa marche, bassin abaissé ; `SE_SHOT_DIR` → `escalier_60.png`, `escalier_75.png` |
| `assets/scenes/anim31.sescene`, `assets/anim/locomotion.seanimgraph` | Phase 31 : scène escalier + marcheur + deux personnages ; graphe repos/marche/course/recul + salut |
| `crates/client/tests/bots3d.rs` | Phase 18 : 200 bots 3D, 600 ticks, budget par tick (200 ms debug / 50 ms release), tous bougent, animations avancées, physique sans avertissement ; `SE_SHOT_DIR` pour une capture |
| `crates/client/tests/crowd.rs` | Phase 33 : l'IA crée 1000 personnages par `crowd_spawn_test`, capture (GPU réel), `crowd_stats` (0 pose CPU, ≤ 7 appels de dessin, 3 amis), `crowd_set_friends`, `crowd_settings_set` (budget, couleurs de débogage) puis undo. `SE_SHOT_DIR` : `mcp_foule.png`, `mcp_foule_lod.png` |
| `crates/client/examples/crowd.rs` | Phase 33 : `cargo run -p client --release --example crowd -- --count 1000` (FPS et répartition LOD dans le titre) ; `--bench N` (écrit `crowd_bench.json` : temps moyen CPU et CPU+GPU), `--offscreen`, `--size LxH`, `--debug`, `--friends N`, `--vsync`, `--png f.png`, `--out f.json` |
| `crates/client/examples/ragdoll_demo.rs` | Phase 33 bis : `cargo run -p client --release --example ragdoll_demo -- dossier` écrit les images d'une démo du ragdoll actif (poussées légère/moyenne/forte, costaud, croc-en-jambe, escalier) ; montage avec `ffmpeg -framerate 20 -i dossier/f%04d.png démo.mp4` |
| `assets/crowd.toml` | Réglages de foule par défaut (version 1) |
| `assets/models/personnage_lod{0,1,2}.glb`, `chapeau.glb`, `sac.glb` | Personnage de foule (3 niveaux, même squelette) et équipements, générés par `tools/blender/foule.py` |
| `assets/scenes/resources_demo.sescene` + `assets/resources/demo/` | Démo phase 11 : `cargo run -p client -- assets/scenes/resources_demo.sescene --resources assets/resources`, modifier `server/couleurs.luau` puis taper `restart demo` |

### render (`se_render`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/render/src/lib.rs` | ré-exports ci-dessous | Point d'entrée du crate |
| `window` | `crates/render/src/window.rs` | `WindowRenderer` (`new`, `resize`, `render`, `render_3d`, `renderer_3d`, `gpu_and_renderer_3d`, `load_model`, `add_field`, `massive_visible_counts`, `set_vsync`, `load_png_file`, `load_texture`, `replace_texture`, `replace_png_file`, `sprites_mut`, phase 25 : `render_custom`, `format`), `FrameStatus`, `CustomDraw` (dessin fourni par un autre crate) | Surface wgpu d'une fenêtre `winit` ; minimisation (taille 0) et surface perdue gérées |
| `offscreen` | `crates/render/src/offscreen.rs` | `OffscreenRenderer` (`new`, `load_texture`, `replace_texture`, `render` → `ImageData`, `render_3d`, `draw_3d` (sans relecture), `render_3d_wait`, `renderer_3d`, `gpu_and_renderer_3d`, `gpu_and_3d`, `load_model`, `add_field`, `massive_visible_counts`, phase 25 : `render_custom`, `format`, `size`) | Rendu sans fenêtre + relecture des pixels (tests, futur `screenshot`) |
| `sprite` | `crates/render/src/sprite.rs`, `sprite.wgsl` | `Sprite` (`texture`, `position`, `size`, `rotation`, `color`, `filter`, `uv`, `FULL_UV`, `uv_from_pixels`), `SpriteRenderer` (`load_texture`, `replace_texture`, `load_png_file`, `draw`, `set_default_filter`, `clear_color`) | Pipeline instancié, un appel de dessin par suite de sprites de même texture + filtrage |
| `color_filter` | `crates/color/src/lib.rs` (réexporté par `se_render`) + `crates/render/src/color_filter.rs` | `ColorFilter` (`ALL`, `name`, `from_name`, `next`, `simulation`, `correction`, `matrix`), `ColorFilterMode`, `ColorMatrix`, `IDENTITY_COLOR_MATRIX`, `apply_color_matrix` (dans `se_color`), `filter_image` (dans `se_render`) | Phase 64 : filtres daltonisme (Machado 2009, correction par daltonisation), appliqués par `SpriteRenderer::color_matrix` (champ public) à toute l'image 2D, ou à une capture PNG |
| `camera` | `crates/render/src/camera.rs` | `Camera2d` (`position`, `view_height`, `view_projection`, `visible_size`, `screen_to_world`) | Caméra orthographique, Y vers le haut, 1 unité = 1 m, hauteur visible fixe |
| `filter` | `crates/render/src/filter.rs` | `TextureFilter` (`Nearest`, `Linear`, `toggled`, `FromStr` « nearest »/« linear ») | Filtrage par défaut du projet, surchargeable par sprite |
| `texture` | `crates/render/src/texture.rs` | `ImageData` (dont `to_png`) (`from_png_file`, `from_png_bytes`, `from_rgba`, `pixel`), `TextureId` | Décodage PNG (crate `image`) et envoi au GPU (sRGB) |
| `gpu` | `crates/render/src/gpu.rs` | `GpuContext` (`create_instance`, `default_backends`, `new_headless`, `from_instance`, `adapter_summary`, `wait_idle`) | Instance, adaptateur, périphérique, file wgpu |
| `gpu` (phase 24) | `crates/render/src/gpu.rs` | `GpuContext::ray_tracing` → `RayTracingSupport` (`ray_query`, `vertex_return`, `reason`) | Demande les fonctions ray tracing si le GPU les a (repli sans RT si le pilote refuse) ; seul bloc `unsafe` du moteur (fonctions expérimentales wgpu, validé par le mainteneur) |
| `gpu_timer` | `crates/render/src/gpu_timer.rs` | `GpuTimer` (`supported`, `new`, `begin`, `end`, `after_submit`, `poll`, `last_ms`) | Phase 63 : temps GPU d'une image par horodatages (deux passes de calcul vides), relecture asynchrone ; `None` sans `TIMESTAMP_QUERY`. Utilisé par `WindowRenderer`/`OffscreenRenderer` (`gpu_frame_ms`, `gpu_timing_supported`) et le viewport de l'éditeur |
| `three::model` | `crates/render/src/three/model.rs` | `ModelData` (`from_glb_file`, `from_glb_bytes`, `cube`, `plane`, `bounds`, `triangle_count`, `is_skinned`, `skeleton`), `SkinVertex`, `MeshData` (`transform`, `compute_flat_normals`), `MaterialData`, `Vertex3d` | Lecture `.glb` (crate `gltf`) : maillages à plat dans le repère du modèle, matériaux PBR, textures PNG |
| `three::camera` | `crates/render/src/three/camera.rs` | `Camera3d` (`look_at`, `view`, `projection`, `view_projection`, `framing`) | Caméra perspective, profondeur 0..1 |
| `three::light` | `crates/render/src/three/light.rs` | `DirectionalLight` (`shadow_view_projection`) | Soleil + ambiante, volume de la carte d'ombre |
| `three::renderer` | `crates/render/src/three/renderer.rs`, `pbr.wgsl`, `shadow.wgsl` | `Renderer3d` (`new`, `load_model`, `draw`, `scene_bounds`, `model_bounds`, `model_count`), `ModelId`, `ModelInstance`, `Frame3d`, `SHADOW_MAP_SIZE` | Passe d'ombre + passe PBR, instances regroupées par modèle |
| `three::animation` | `crates/render/src/three/animation.rs` | `Skeleton` (`joint_count`, `clip_index`, `clip_names`, `sample_pose`), `AnimationClip`, `AnimChannel`, `AnimProperty`, `Interpolation`, `NodeData`, `SkinData` | Squelettes et animations glTF, échantillonnage des poses (skinning GPU, `AnimationPose` dans `ModelInstance`, `Renderer3d::clip_index`) |
| `three::crowd` | `crates/render/src/three/crowd.rs` | `CrowdAgent` (`new`), `CrowdModelId`, `CrowdConfig`, `CrowdFrameStats`, `BakedAnimation` (`bake`, `frame_rows`, `impostor_row`, `bone`), `BakedClip`, `CrowdPlanner` (`plan`, `previous_level`), `PlannedInstance`, `CrowdShape`, `select_level` (hystérésis), `impostor_fade`, `quantize_time`, `joint_names`, `ModelData::merge_parts` (pièces riggées sur le même squelette → un maillage), `ModelData::simplified`, `CROWD_LEVELS`, `BAKE_FPS`, `IMPOSTOR_ANGLES`, `IMPOSTOR_FRAMES`, `DEBUG_LEVEL_COLORS`, `DEBUG_FRIEND_COLOR` | Phase 33 : partie CPU du chemin foule (sans GPU, testable) : poses pré-calculées, LOD 3 niveaux + imposteur, budget, amis, fréquence d'animation par niveau |
| `three::crowd_gpu` | `crates/render/src/three/crowd_gpu.rs`, `crowd.wgsl`, `crowd_common.wgsl`, `crowd_shadow.wgsl` | `CrowdRenderer` (`config`, `set_config`, `stats`, `model_count`, `model_name`, `lod_triangles`, `clip_index`), `IMPOSTOR_TILE` ; `Renderer3d::load_crowd_model`, `crowd`, `crowd_mut`, `Frame3d::crowd` ; `Skeleton::cpu_pose_samples` (compteur de poses CPU) | Phase 33 : texture d'os pré-calculée lue par le shader, un appel de dessin instancié par niveau (+ ombres), atlas d'imposteurs angles × images rendu par le moteur au chargement |
| `three::builtin` | `crates/render/src/three/builtin.rs` | `ModelData::builtin`, `pine_tree`, `broadleaf_tree`, `BUILTIN_MODELS` | Modèles intégrés `@sapin`, `@arbre`, `@cube`, `@plan` (sans fichier) |
| `three::massive` | `crates/render/src/three/massive/` (`mod.rs`, `lod.rs`, `gpu.rs`, `massive.wgsl`, `impostor_bake.wgsl`) | `MassiveRenderer` (`add_field`, `remove_field`, `field_ids`, `stats`, `prepare`, `draw`, `visible_counts`), `FieldId`, `FieldSettings`, `MassiveStats`, `ScatterInstance`, `ScatterSettings` (`generate`), `LodChain`, `LodMesh` (`from_model`, `simplified`), `LodVertex`, `PAGE_SIZE` | Phase 21 : occurrences en pages GPU, culling compute + dessin indirect, LOD 1 auto (regroupement de sommets), imposteurs 8 angles (couleur + normales), streaming par cellules ; branché dans `Renderer3d::draw` |
| `three::nature` | `crates/render/src/three/nature/` (`mod.rs`, `atmosphere.rs`, `common.wgsl`, `sky.wgsl`, `post.wgsl`, `water.wgsl`, `grass.wgsl`) | `Sky` (`light`, `fog_color`, `night`), `WaterSurface`, `GrassPatch` (`grid`), `FoliageParams`, `NatureRenderer` (`ensure_samples`, `prepare`, `draw_sky`, `draw_surfaces`, `draw_post`), `sky_radiance_cpu`, `sun_transmittance` | Phase 22 : atmosphère physique (Rayleigh + Mie), nuages volumétriques, brouillard de hauteur + pluie/neige (passe post lisant la profondeur), eau à vagues de Gerstner, herbe procédurale, vent, teinte de saison, neige accumulée ; dessinés dans la passe HDR (phase 19) ; `Frame3d::sky` / `water` / `grass` |
| `three::material` | `crates/render/src/three/material.rs` | `MaterialOverride`, `ShadingModel`, `SurfacePattern`, `ShaderId` | Phase 23 : matériau par instance (tampon de stockage, `ModelInstance::material`) |
| `three::effects` | `crates/render/src/three/effects/` (`mod.rs`, `particles_*.wgsl`, `decal.wgsl`, `style.wgsl`) | `EffectsRenderer`, `ParticleSystem`, `ParticleParams`, `EmitterKind`, `DecalInstance`, `DecalKind`, `StyleSettings`, `StyleMode` | Phase 23 : particules simulées en compute, décalques projetés (passe tardive lisant la profondeur), styles post (toon, PS1, peint, contour) ; `Frame3d::particles` / `decals` / `style` / `time` ; `Renderer3d::set_material_shader`, `check_shaders` |
| `three::upscale` | `crates/render/src/three/upscale/` (`mod.rs`, `fsr1.wgsl` = portage WGSL d'AMD FSR 1 EASU + RCAS, `LICENSE-FSR1.txt` MIT) | `Upscaling` (`fsr`, `is_active`, `render_size`), `UpscaleMode` (Off, Bilinear, Fsr1), `DynamicResolution` (`for_fps`, `update`), `Upscaler` | Phase 24 : rendu à résolution réduite puis agrandissement FSR 1 (EASU + netteté RCAS) ou bilinéaire ; résolution dynamique visant un temps d'image ; `Frame3d::upscaling` |
| `three::raytrace` | `crates/render/src/three/raytrace/` (`mod.rs`, `path.rs`, `shadow_rt.wgsl`, `path_trace.wgsl`, `blit.wgsl`) | `RayTracer` (BLAS par maillage statique, TLAS par image), `TraceInstance`, `PathTracer`, `PathTraceSettings` (`samples`, `bounces`), `TraceView` | Phase 24 : ray tracing matériel (wgpu `EXPERIMENTAL_RAY_QUERY`) : ombres RT dans le shader PBR (`Frame3d::ray_traced_shadows`, repli carte d'ombre), path tracing en compute pour les captures ; `Renderer3d::ray_traced_last_frame`, `path_trace` ; `OffscreenRenderer::render_3d_path_traced` ; `SE_RAYTRACING=off` coupe tout |
| `three::lueur` | `crates/render/src/three/lueur/` (`mod.rs`, `field.rs`, `common.wgsl`, `lueur.wgsl`, `trace_sdf.wgsl`, `trace_rt.wgsl`) | `LueurRenderer` (interne), `LueurStats` (`to_json`), `LueurLayout` (`around`), `LueurCascade`, `MeshField` (`from_model`, `distance`), constantes `LUEUR_FIELD_DIMS`, `LUEUR_PROBE_DIMS`, `LUEUR_PROBE_STEP`, `LUEUR_MAX_CASCADES`, `LUEUR_MAX_RAYS`, `LUEUR_CAPTURE_ITERATIONS` ; réglages `PostSettings::lueur` (`Lueur`, `LueurMode` auto / software / hardware) | Phase 70 : éclairage global dynamique sans précalcul. Champ de distance par modèle (CPU), assemblé chaque fois que la scène change en 1 à 3 cascades autour de la caméra (GPU) ; cache monde (6 faces par voxel : soleil, lampes, rebond précédent) ; cache de radiance (sondes 16×8×16 par cascade, irradiance + moments de visibilité en octaèdres, test de segment contre les fuites) ; rayons dans le champ (logiciel) ou dans la TLAS (RT matériel, phase 24) ; reflets brillants par rayon (haut, ultra). Remplace les sondes de la phase 20 quand il est actif ; préréglage bas = repli sur ces sondes. `Renderer3d::lueur_stats`, `lueur_field`, `lueur_hardware_available` ; diagnostic `SE_LUEUR_DEBUG=1` (irradiance) / `2` (cache monde) ; exemple `--example lueur` (mesure FPS, `--png`) ; tests `crates/render/tests/lueur.rs` |
| `three::renderer` | `crates/render/src/three/renderer.rs`, `pbr.wgsl`, `shadow.wgsl` | `Renderer3d` (`new`, `load_model`, `draw`, `scene_bounds`, `model_bounds`, `model_count`, `massive`, `massive_mut`, `add_field`), `ModelId`, `ModelInstance`, `Frame3d`, `SHADOW_MAP_SIZE` | Passe d'ombre + passe PBR, instances regroupées par modèle |
| `three::effects` | `crates/render/src/three/effects/` (`mod.rs`, `particles_*.wgsl`, `decal.wgsl`, `style.wgsl`) | `EffectsRenderer` (`ensure_samples`, `prepare`, `draw_decals`, `draw_particles`, `apply_style`), `ParticleSystem`, `ParticleParams`, `EmitterKind`, `DecalInstance`, `DecalKind`, `StyleSettings`, `StyleMode` | Phase 23 : particules simulées en compute, décalques projetés (passe tardive lisant la profondeur), styles post (toon, PS1, peint, contour) ; `Frame3d::particles` / `decals` / `style` / `time` ; `Renderer3d::set_material_shader`, `check_shaders` |
| `three::renderer` | `crates/render/src/three/renderer.rs`, `pbr.wgsl`, `shadow.wgsl` | `Renderer3d` (`new`, `load_model`, `draw`, `scene_bounds`, `model_bounds`, `model_count`, `massive`, `massive_mut`, `add_field`, `detected_quality`, `last_post_settings`, `set_lut`, `lut_key`, `morph_names`, `set_material_shader`, `material_shader`, `particle_emitter_count`), `ModelId`, `ModelInstance`, `Frame3d` (`sky`, `water`, `grass`, `post`, `dt`, `time`, `continuous`, `joint_palette`, `morph_weights`, `particles`, `decals`, `style`, `point_lights`, `reflection_probe`), `MAX_MORPH_TARGETS`, `SHADOW_MAP_SIZE` | Phase 20 : cascades du soleil + faces des lumières ponctuelles (une passe d'ombre par emplacement à décalage dynamique), captures des sondes de GI et de réflexion, puis passe PBR en HDR (`Rgba16Float` + normales/rugosité, MSAA, gigue TAA ; pipelines statique, squelette, blend shapes), puis passe tardive (décals, verre, particules), brouillard, post-traitement, style de l'image (phase 23) sur l'image finale ; instances regroupées par modèle |
| `three::animation` | `crates/render/src/three/animation.rs` | ré-exports de `se_anim::skeleton` : `Skeleton` (`joint_count`, `clip_index`, `clip_names`, `node_index`, `node_names`, `sample_pose`), `AnimationClip`, `AnimChannel`, `AnimProperty`, `Interpolation`, `NodeData`, `SkinData`, `read_skeleton` | Phase 31 : code déplacé dans `se_anim` (CPU, serveur) ; skinning GPU (`AnimationPose`) ou palette CPU (`ModelInstance::joints` + `Frame3d::joint_palette`) |
| `three::lighting` | `crates/render/src/three/lighting.rs` | `PointLight`, `ReflectionProbe`, `Cascade`, `cascades`, `cube_faces`, `point_faces`, `CUBE_FACES`, `ProbeGrid` (`fit`, `len`, `position`), `MAX_POINT_LIGHTS`, `MAX_SHADOWED_POINT_LIGHTS`, `MAX_CASCADES`, `MAX_GI_PROBES` | Phase 20 (CPU, testable) : découpage des cascades (texels stabilisés), faces des cubemaps, grille de sondes ajustée à la scène |
| `three::lights_gpu` | `crates/render/src/three/lights_gpu.rs`, `gi.wgsl`, `env_mip.wgsl` | `LightsUniform`, `DepthArray`, `EnvCube`, `GiCapture`, emplacements (`gi_view_slot`, `point_shadow_slot`, `VIEW_SLOTS`, `SHADOW_SLOTS`), `write_slots`, `fullscreen_pipeline` (crate) | Phase 20 : ressources GPU de l'éclairage ; projection des captures 16×16 en harmoniques sphériques L1 avec hystérésis, mips de la sonde de réflexion |
| `three::post` | `crates/render/src/three/post/mod.rs`, `settings.rs`, `*.wgsl` | `PostSettings` (`preset`, `off`, `sanitized`), `Quality` (`ALL`, `name`, `parse`, `detect`), `AntiAliasing`, `Tonemap`, `Exposure`, `Bloom`, `ColorGrading`, `Vignette`, `SimpleEffect`, `DepthOfField`, `MotionBlur`, `Ssao`, `Ssr`, `Shadows`, `ShadowFilter`, `ContactShadows`, `Gi`, `Reflections`, `EFFECT_NAMES` | Phase 19 : chaîne SSAO → éclairage écran (AO, SSR) → TAA → profondeur de champ → flou de mouvement → exposition auto → bloom → composition (tone mapping ACES/AgX/Reinhard, étalonnage, LUT, vignette, grain, aberration) → FXAA / SMAA simplifié → mise à l'échelle + netteté. Une disposition de groupe commune (`common.wgsl`) |
| `error` | `crates/render/src/error.rs` | `RenderError` | Erreurs lisibles (ex. « texture 5 introuvable ; textures chargées : 0, 1 », « modèle 3D 4 introuvable ; modèles chargés : 0, 1 », LUT aux mauvaises dimensions) |

Tests et démo :

| Fichier | Rôle |
|---|---|
| `crates/render/tests/offscreen.rs` | Rendu GPU réel hors écran : nearest ≠ linear, Y vers le haut, rotation anti-horaire, 1000 sprites, texture inconnue. Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1` |
| `crates/render/tests/upscaling.rs` | Phase 24 (GPU réel) : scène limitée par les pixels en 1080p, FSR 1 à 50 % ≥ +40 % d'images/s ; ray tracing actif si le GPU le permet, sinon path tracing refusé proprement et rendu classique intact. Banc : `cargo run --release -p se_render --example forest -- --fsr 0.5 --nature` (`--bilinear S`, `--dynamic FPS`, `--size LxH`) |
| `crates/render/examples/post3d.rs` | Phase 19 : `-- shots [dossier]` captures avant/après de chaque effet et préréglage ; `-- bench [l h images]` temps d'image par préréglage (`OffscreenRenderer::render_3d_wait`) |
| `crates/client/tests/post_process.rs` | Validation phase 19 : chaque effet réglé par MCP change la capture, `undo` restaure, erreurs lisibles. `SE_SHOT_DIR` enregistre les captures |
| `assets/luts/` | LUT d'exemple 256×16 : `neutre.png`, `chaud.png`, `sepia.png` |
| `crates/render/tests/crowd.rs` | Phase 33 : 1000 personnages animés (chapeau + sac fusionnés) rendus sur GPU réel : 0 pose CPU, ≤ 7 appels de dessin, tous les niveaux présents, 3 amis, temps CPU mesuré. `SE_SHOT_DIR` : `foule.png`, `foule_lod.png` |
| `crates/render/tests/massive.rs` | Phase 21 (GPU réel) : les 3 niveaux servent, culling derrière la caméra, imposteur ≈ maillage, streaming par cellules |
| `crates/render/examples/forest.rs` | Démo/mesure phase 21 : `cargo run --release -p se_render --example forest -- [--count N] [--seconds S] [--png F] [--no-impostors] [--no-vsync]` (vol au-dessus d'un million d'arbres, FPS moyen et pire image) |
| `crates/render/examples/model3d.rs` | Démo phase 17 : `cargo run -p se_render --example model3d -- assets/models/village.glb sortie.png` (rendu hors écran d'un `.glb`) |
| `crates/render/examples/sprite.rs` | Démo phase 1 : `cargo run -p se_render --example sprite`. `F`/`Espace` = nearest↔linear, flèches/ZQSD = caméra, molette = zoom, `V` = vsync, FPS dans le titre. Options `--filter`, `--no-vsync`, `--seconds N`, `--stress-resize` |
| `assets/test/smiley_16.png` | Sprite pixel art 16×16 de test |

### persist (`se_persist`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/persist/src/lib.rs` | ré-exports ci-dessous, `DATABASE_URL_ENV` (`SE_DATABASE_URL`) | Point d'entrée |
| `record` | `crates/persist/src/record.rs` | `PlayerRecord` (`token`, `name`, `position`, `data`, `updated_at` ; `new`, `validate`), `now_millis` | Ce qui survit à une déconnexion ou un redémarrage |
| `store` | `crates/persist/src/store.rs` | trait `PlayerStore` (`load`, `save_batch`, `save_now`, `count`) | Stockage synchrone (bloquant) |
| `memory` | `crates/persist/src/memory.rs` | `MemoryStore` (`new`, `snapshot`, `batches_written`) | Tests, serveur sans base ; clones partagés |
| `postgres` | `crates/persist/src/postgres.rs` | `PostgresStore` (`connect`, `url`, `delete`), `SCHEMA_VERSION`, `redact_url` | `sqlx` + runtime `tokio` mono-fil privé ; schéma créé au démarrage ; upsert par lot (`UNNEST`) |
| `saver` | `crates/persist/src/saver.rs` | `BatchSaver` (`new`, `connect_postgres`, `spawn_with`, `queue`, `save_now`, `load`, `flush`, `shutdown`, `stats`), `SaverStats`, `DEFAULT_BATCH_INTERVAL` (5 s) | Fil dédié : regroupe par jeton, écrit par lots, retente en cas d'échec |
| `error` | `crates/persist/src/error.rs` | `PersistError` | « connexion PostgreSQL impossible à postgres://se:***@… ; vérifie que le service tourne… » |

| `world` | `crates/persist/src/world.rs` | `WorldObjectRecord` (`uid`, `kind`, `version`, `data`, `updated_at` ; `new`, `validate`), trait `WorldStore` (`load_all`, `apply_batch`, `count`), `MemoryWorldStore` (`new`, `snapshot`, `batches_written`), `WORLD_RECORD_VERSION` | Phase 29 : objets du monde modifiable, un enregistrement JSON par `uid` |
| `world_postgres` | `crates/persist/src/world_postgres.rs` | `PostgresWorldStore` (`connect(url, monde)`, `world`, `url`, `clear`), `WORLD_TABLE_VERSION` | Table `world_objects` (clé `(world, uid)`), upsert + suppressions par lot dans une transaction |
| `world_saver` | `crates/persist/src/world_saver.rs` | `WorldSaver` (`new`, `connect_postgres`, `spawn_with`, `queue_upsert`, `queue_delete`, `load_all`, `flush`, `shutdown`, `stats`) | Fil dédié : regroupe par `uid` (la dernière écriture gagne), écrit par lots, retente |

Tests : `crates/persist/tests/postgres.rs` (PostgreSQL réel, 1000 joueurs par lot puis relecture après reconnexion) ; ignoré sans `SE_TEST_DATABASE_URL`, obligatoire avec `SE_REQUIRE_DB=1`. Base locale : `scripts/dev-postgres.sh` (port 5433, `postgres://se:se@127.0.0.1:5433/se`).

### physics (`se_physics`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/physics/src/lib.rs` | ré-exports ci-dessous, `rapier2d` | Point d'entrée, sans GPU |
| `aabb` | `crates/physics/src/aabb.rs` | `Aabb` (`new`, `from_center`, `center`, `half_extents`, `translated`, `intersects`, `contains_point`, `penetration`, `move_and_slide`), `AabbHits`, `SlideResult` | Collisions AABB maison (déplacement qui glisse, sans traverser) |
| `components` | `crates/physics/src/components.rs` | `RigidBody` (`new`, `dynamic`, `fixed`, `kinematic` ; champs `kind`, `velocity`, `angular_velocity`, `gravity_scale`, `linear_damping`, `angular_damping`, `lock_rotation`, `ccd`), `BodyKind`, `Collider` (`cuboid`, `circle`, `validate` ; `shape`, `friction`, `restitution`, `density`, `sensor`), `ColliderShape` (`Box`, `Circle`) | Composants « RigidBody » et « Collider » (JSON) |
| `world` | `crates/physics/src/world.rs` | `Physics` (`step`, `body_count`, `collider_count`, `warnings`, `entities_at_point`, `rapier`), `PhysicsConfig` (`gravity`), `DEFAULT_GRAVITY`, `physics_step` (système exclusif), `register_physics_components`, `add_physics_systems`, `install_physics` | Monde `rapier2d` synchronisé avec l'ECS à chaque tick, ordre stable par `EntityId` |
| `physics3d` | `crates/physics/src/physics3d.rs` | `RigidBody3d`, `Collider3d`, `ColliderShape3d` (`Box`, `Sphere`, `Capsule`), `Physics3d` (`body_count`, `warnings`, `rapier`), `Physics3dConfig`, `physics3d_step`, `register_physics3d_components`, `add_physics3d_systems`, `install_physics3d`, `DEFAULT_GRAVITY_3D` | Phase 18 : monde `rapier3d` déterministe synchronisé avec `Transform3d` (cinématiques et fixes non réécrits) |
| `ground3d` | `crates/physics/src/ground3d.rs` | `ground_height_3d` | Phase 31 : hauteur du sol sous un point (rayon vers le bas contre les `Collider3d` boîtes orientées / sphères ; capsules et capteurs ignorés), sans `rapier3d` ; branché comme `se_anim::GroundProvider` |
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
| `protocol` | `crates/net/src/protocol.rs` | `PROTOCOL_VERSION` (13 : phase 84 `ClientMessage::Extension` + `MAX_EXTENSION_BYTES` ; 11 : phase 22 `Environment` ; 2 : phase 11, 3 : phase 13, 4 : phase 9, 5 : phase 39, 6 : phase 37, 7 : phase 41 `chat`/`report` ; 6 : phase 37 — `hello.account`/`hello.password`, message `Queued` en fin d'enum, refus `ServerFull`/`NotWhitelisted`/`AuthFailed`/`WrongPassword`, 8 : phase 35 — instantanés compacts type 4, lots fiables zstd, `Fire` / `Combat`, 9 : phase 30 — véhicules : boutons dans les entrées, état de l'entité pilotée, 10 : phase 34 `Transfer`, 12 : phase 36 — `ChatMessage` + trames de voix), `KIND_VOICE_UP` / `KIND_VOICE_DOWN` (phase 36 : 1er octet d'une trame de voix sur le canal non fiable, 6 / 7), `NETCODE_PROTOCOL_ID` (fixe), `CHANNEL_RELIABLE`, `CHANNEL_UNRELIABLE`, `INPUT_REDUNDANCY`, `connection_config`, `ClientMessage` (`Hello`, `Admin` phase 39, `Fire` phase 35), `ServerMessage` (`Welcome`, `Reject`, `Spawn`, `Update`, `Despawn`, `Resource` (phase 11 : paquet de ressource en JSON opaque), `UpdateAnnounce`, `Restarting` (phase 13), `Notice` (phase 39), `Queued` (phase 37), `Combat` (phase 35), `Transfer { addr, session_token }` (phase 34 : changer de shard), `ChatMessage` (phase 36 : `se_chat::ChatMessage` en JSON opaque)), `CombatEvent` (phase 35), `NoticeKind`, `RejectReason` (`message` ; phase 39 : `Banned`), `InputFrame`, `Snapshot` (`origin`, `own`, `entities`), `SnapshotEntity`, `QuantizedState`, `quantize_coord`/`dequantize_coord`, `quantize_angle`/`dequantize_angle`, `POSITION_STEP`, `SNAPSHOT_HEADER_BYTES`, `SNAPSHOT_DIMENSION_2D`, `encode_json`, `decode_json` | Messages fiables en JSON, instantanés et entrées en binaire. Phase 9 : positions i16 (pas 1/128 m) autour de l'origine de la cellule du joueur, angle sur u8, id en varint, joueur local en f32, champ `dimension` (2 ; 3 réservé à la 3D) — phase 18 : `Snapshot::dimension` (`SNAPSHOT_DIMENSION_2D` / `SNAPSHOT_DIMENSION_3D`), `SnapshotEntity::height` / `flags` (`FLAG_AVATAR`, `FLAG_MOVING`), `entry_size_for`, `SNAPSHOT_HEADER_BYTES_3D`, `Welcome::walk_clip` / `idle_clip` |
| `server` | `crates/net/src/server.rs` | `NetServer` (`set_control_hook` (phase 30), `bind`, `local_addr`, `receive`, `apply_inputs`, `send`, `drain_events`, `player_count`, `connection_count`, `tick`, `bytes_sent_last_tick`, `send_resource`, `broadcast_resource`, `announce_update`, `announce_restart`, `shutdown`, `set_session_loader`, `connected_sessions`, `drain_departed` (phase 10), `config`, `spawn_bots`, `kick_bots`, `bot_count`, `entity_count`, `assign_net_ids`, `viewer_stats`, `bandwidth_per_viewer` ; phase 34 : `set_net_id_base`, `owned_viewers`, `arrival_count`, `spawn_bot_with`, `export_viewer`, `import_bot`, `expect_player` ; phase 36 : `drain_chat`, `queue_chat` (phase 36 : ligne modérée confiée à `se_chat`), `drain_voice`, `send_chat`, `send_voice` ; phase 39 : `set_join_filter`, `viewers_info`, `viewer_info`, `notify`, `announce`, `remove_viewer` ; phase 35 : `drain_fire_requests`, `drain_extensions` / `drain_extensions_of` (phase 84 : messages de module `ExtensionMessage`), `send_combat_event`, `set_client_budget`, `set_legacy_replication`, `legacy_replication`, `set_snapshot_compression`), `FireRequest` (phase 35), `ServerEvent` (phase 39 : `AdminCommand`), `SessionToken`, `PlayerSession`, `SessionLoader`, `JoinFilter`, `ViewerInfo`, `Bot`, `ViewerStats` | Serveur autoritaire : handshake, refus de version, jetons, entrées (une par tick). Phase 9 : réplication par observateur (joueurs et bots) avec AOI incrémentale, delta (2 envois redondants, rafraîchissement tous les 40 ticks), priorité par distance sous budget de 700 o, entités lointaines à 10 Hz, composants comparés un tick sur 4. Phase 35 : instantanés compacts sous le budget de chaque client (seau à jetons), entités choisies par priorité accumulée (importance × proximité × erreur), apparitions étalées (les plus proches d'abord), messages fiables d'un tick regroupés en un lot zstd ; `ViewerStats` gagne `budget_bytes_per_sec`, `pending_spawns`, `bandwidth` ; l'ancien mode reste disponible (`set_legacy_replication`) pour comparer — phase 18 : entités `Transform3d` vues dans le plan au sol (AOI, delta), avatars 3D si `player_model` |
| `server::handoff` | `crates/net/src/server/handoff.rs` | `ExportedViewer`, `ExportedKind` (`Bot { brain }`, `Player { session_token, color_index, last_input, inputs }`), `OwnedViewer`, `Arrival`, `NET_ID_STRIDE` (2^20 : plage de `NetId` par shard), `ARRIVAL_TIMEOUT` (15 s) | Phase 34 : retirer un joueur / bot d'un serveur avec tout son état (entrées non appliquées comprises) et l'accueillir ailleurs avec le même `NetId` ; un joueur attendu reprend son avatar en présentant son jeton |
| `layer` | `crates/net/src/layer.rs` | `Layer` (composant), `DEFAULT_LAYER` (0) | Phase 34 : couches ; l'AOI ne montre à un spectateur que les entités de sa couche (changement de couche = disparition / apparition, sans déconnexion) |
| `server` (phase 41) | `crates/net/src/server.rs` | `NetServer::bind_with_key`, `is_secure`, `issue_connect_token`, `broadcast_chat`, `take_input_counts`, `forget_session` ; `ServerEvent::Chat` / `Report` / `Suspicious` ; `NET_KEY_ENV`, `NET_KEY_BYTES`, `CONNECT_TOKEN_SECONDS`, `parse_net_key`, `new_net_key` ; `.seserver` `secure = true` | Mode sécurisé netcode (paquets chiffrés, jetons signés), chat modéré par le serveur, signalements, paquets suspects |
| `server::lobby` | `crates/net/src/server/lobby.rs` | méthodes de `NetServer` : `set_accounts`, `account_providers`, `max_slots`, `occupied_slots`, `set_max_slots`, `queue_capacity`, `queue_len`, `queue_rows`, `admissions`, `drain_lobby_events`, `whitelist`, `whitelist_add`, `whitelist_remove`, `set_whitelist_enabled`, `join_bots`, `bind_with_sockets` (sockets SDR) ; types `QueueRow`, `Admission`, `JoinReport`, `QueueMember`, `LobbyEvent` | Phase 37 : `hello` → mot de passe → preuve de compte vérifiée hors du fil (`Authenticator`) → liste blanche → compte déjà connecté refusé → place libre ou file d'attente (`Queued` renvoyé à chaque changement de position) → entrée dans l'ordre (prioritaires d'abord) ; un compte vérifié a la clé de session `account:<fournisseur:id>`. Places `netcode` = `slots + queue_size` |
| `client` (phase 41) | `crates/net/src/client.rs` | `NetClient::send_chat`, `send_report`, `chat`, `send_raw` (tests) ; `ClientOptions::connect_token` | Chat, signalements, connexion sécurisée |
| `client` | `crates/net/src/client.rs` | `NetClient` (`display_tick` (phase 31 : horloge commune des animations synchronisées), `connect`, `update`, `state`, `player`, `client_id`, `session_token`, `entities`, `stats`, `rtt`, `display_transform`, `sync_world`, `connect_attempts`, `drain_resources`, `update_notice`, `reconnects`, `disconnect` ; phase 36 : `send_chat`, `send_voice`, `drain_chat`, `drain_voice`, `queue_status` (phase 37) ; phase 34 : `transfers`, `is_transferring`, `server_addr` ; phase 39 : `notices`, `send_admin` ; phase 35 : `fire`, `fire_at_tick`, `send_extension` (phase 84), `drain_combat_events`, `render_tick` ; phase 79 : `predicted_tick`), `ServerNotice`, `UpdateNotice` (`seconds_left`, `text`), `ClientOptions` (phase 10 : `reconnect_for` ; phase 37 : `account`, `password`), `QueueStatus` (phase 37), `ClientState` (phase 10 : `Reconnecting`), `RemoteEntity`, `PredictionStats`, `DEFAULT_INTERPOLATION_DELAY`, `CONNECT_RETRY`, `CONNECT_ATTEMPTS`, `RECONNECT_WINDOW` (120 s), `RECONNECT_DELAY` (1 s), `SERVER_SILENCE` (3 s), `TRANSFER_STALE_AFTER` (1 s, phase 34) | Prédiction + réconciliation du joueur local, interpolation des autres, monde miroir. Phase 10 : reconnexion automatique avec le jeton (coupure, serveur muet 3 s, message `restarting`), monde miroir vidé à la nouvelle session. Phase 34 : message `Transfer` → connexion au nouveau shard avec le jeton en restant `Connected` ; monde miroir, prédiction et entrées en attente gardés, ticks du nouveau serveur recalés (`tick_offset`), entrées non confirmées renvoyées 3 ticks — phase 18 : `display_pose`, miroir en `Transform3d`, `Animator` des avatars choisi d'après `FLAG_MOVING` (temps local) |
| `server` (phase 22) | `crates/net/src/server.rs` | `NetServer::sync_environment`, `send_environment` ; `NetClient::environment` | Environnement du serveur (heure, météo, saison) envoyé à chaque changement, toutes les 100 ticks et à l'arrivée d'un joueur |
| `snapshot` | `crates/net/src/snapshot.rs` | `save_world_snapshot`, `load_world_snapshot`, `WORLD_SAVE_FILE` | Phase 13 : instantané du monde (sans les joueurs) en `.sescene` à l'arrêt planifié, relu au redémarrage (entités remarquées `Replicated`) ; écriture atomique |
| `interpolation` | `crates/net/src/interpolation.rs` | `InterpolationBuffer` (`push`, `push_after`, `sample`, `latest_tick`), `ServerClock` (`advance`, `observe`, `now`) | Affichage ≈ 100 ms dans le passé, horloge serveur lissée ; avec le delta, une entité qui repart après un arrêt repart de la position affichée (pas de saut) — phase 18 : `NetPose` (plan + hauteur), `push_pose`, `push_pose_after`, `sample_pose` |
| `movement` | `crates/net/src/movement.rs` | `MoveInput`, `apply_input`, `DEFAULT_PLAYER_SPEED`, `NetId`, `Replicated`, `Player`, `player_color` | Règle de déplacement unique (serveur + prédiction), marqueurs ECS — phase 18 : `apply_input_facing`, `yaw_towards`, `plane_of`, `from_plane` (plan au sol X / −Z ↔ `Transform3d`) |
| `replication` | `crates/net/src/replication.rs` | `ReplicationRegistry` (`base`, `add`, `names`, `contains`, `serialize`), `TRANSFORM` | Composants répliqués (registre explicite) — phase 18 : base + `Transform3d`, `Model3d`, `Animator`, `DirectionalLight` ; `TRANSFORM3D`, `LOCAL_FIELDS` (`Animator.time` jamais envoyé ; phase 31 : temps/phase des graphes, émotes, interactions, points du ragdoll ; phase 79 : champs locaux d'`Allure` ; composant retiré envoyé `null` dans `Update`), `strip_local`, `is_snapshot_component` |
| `config` | `crates/net/src/config.rs` | `ServerConfig` (`from_toml`, `load` ; phase 9 : `aoi_cell_size` = 50, `bot_area` ; phase 10 : `respawn_mode` ; phase 37 : section `[lobby]` = `se_lobby::LobbyConfig` ; phase 35 : `client_budget_bytes_per_sec`, 2000 à 1 000 000, défaut 8000), `RespawnMode` (`LastPosition`, `Spawn`), `SERVER_CONFIG_VERSION`, `SERVER_CONFIG_EXTENSION` | Fichier `.seserver` — phase 18 : `player_model`, `walk_clip`, `idle_clip`, `is_3d` |
| `aoi` | `crates/net/src/aoi.rs` | `AoiGrid` (`new`, `cell_size`, `clear`, `cell_of`, `cell_center`, `insert`, `around`, `cell_distance`), `Cell`, `DEFAULT_CELL_SIZE`, `ENTER_RADIUS`, `LEAVE_RADIUS` | Phase 9 : grille AOI ; on entre dans la vue à 3×3 cellules, on en sort au-delà de 5×5 (hystérésis) |
| `bots` | `crates/net/src/bots.rs` | `BotBrain` (`new`, `traveler` (phase 34), `next_u32`, `random_position`, `next_input`, `set_goal`, `goal`), `GOAL_REACHED` | Phase 9 : marche aléatoire déterministe des bots de charge ; phase 43 : but donné par une IA (`NetServer::set_bot_goal`, `bot_goal`) |
| `lag` | `crates/net/src/lag.rs` | `LaggySocket`, `LagSettings` | Latence / gigue / pertes simulées côté client |
| `bitpack` | `crates/net/src/bitpack.rs` | `BitWriter`, `BitReader`, `zigzag`, `unzigzag`, `bits_needed`, `gamma_len`, `write_quat`, `read_quat`, `QUAT_COMPONENT_BITS` | Phase 35 : écriture bit à bit, codes gamma d'Elias, quaternions « smallest three » (2 + 3 × 10 bits, erreur < 0,1°) |
| `packed` | `crates/net/src/packed.rs` | `KIND_SNAPSHOT_PACKED` (4), `PACKED_HEADER_BYTES`, `encode_packed`, `decode_packed`, `entities_bits`, `coord_width` | Phase 35 : instantané bit à bit (écarts d'id en gamma, coordonnées sur la largeur minimale, rotation nulle = 1 bit) ; `Snapshot::decode` lit les deux formats |
| `compress` | `crates/net/src/compress.rs` | `PacketCodec` (`new`, `compress`, `decompress`, `pack_reliable`, `unpack_reliable`, `pack_unreliable`, `unpack_unreliable`), `is_zstd_frame`, `DICTIONARY`, `ZSTD_MAGIC`, `KIND_COMPRESSED` (5), `COMPRESS_THRESHOLD`, `MIN_GAIN_PERCENT`, `LEVEL`, `MAX_DECOMPRESSED` | Phase 35 : zstd niveau 1 avec dictionnaire intégré ; instantanés compressés seulement si le gain ≥ 5 % (sinon le serveur réessaie 20 ticks plus tard) |
| `priority` | `crates/net/src/priority.rs` | `NetImportance` (composant), `default_importance`, `priority_gain`, `keep_most_important`, `IMPORTANCE_PLAYER`/`NPC`/`DECOR`, `NEAR_DISTANCE`, `DECOR_AFTER_TICKS` | Phase 35 : priorité par importance (joueurs > PNJ > décor immobile), réglable par l'IA via `set_component NetImportance` |
| `bandwidth` | `crates/net/src/bandwidth.rs` | `BandwidthBudget` (`new`, `refill`, `available`, `spend`), `BandwidthStats` (`new`, `record`, `summary`), `BandwidthSummary`, `DEFAULT_CLIENT_BUDGET` (8000 o/s), `MIN_CLIENT_BUDGET`, `MAX_CLIENT_BUDGET`, `BURST_TICKS` | Phase 35 : budget par client (`client_budget_bytes_per_sec` du `.seserver`) et mesures de la dernière seconde |
| `codec` | `crates/net/src/codec.rs` | `ByteWriter`, `ByteReader` | Binaire petit-boutiste avec erreurs « message tronqué » |
| `error` | `crates/net/src/error.rs` | `NetError` | « impossible d'écouter sur 0.0.0.0:5000 : … ; choisis un autre port (--port)… » |

Test phase 13 : `crates/net/tests/update_announce.rs` (compte à rebours puis message de redémarrage reçus par 3 vrais clients UDP).
Test de validation phase 8 : `crates/net/tests/two_clients.rs` (2 clients, 100 ms de latence dans chaque sens : prédiction immédiate, aucune image figée ni saut, retard visuel ≈ 170 ms, convergence au cm ; refus « Mets à jour via Steam » ; gigue + 5 % de pertes).

### shard (`se_shard`, phase 34)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `map` | `crates/shard/src/map.rs` | `ClusterMap` (`new`, `strips`, `from_toml`, `load`, `to_toml`, `validate`, `zone_names`, `zone_index`, `zone_at`, `next_owner`, `ghost_targets`, `bounds`, `zone_net_id_base`, `instance_net_id_base` ; champs `version`, `handoff_margin`, `ghost_margin`, `zones`, `instances`), `ZoneDef` (`name`, `min`, `max`, `addr`, `spawn`, `scene`), `InstanceSettings` (`max`, `idle_close_secs`, `bind`), `Rect`, `CLUSTER_MAP_VERSION`, `CLUSTER_EXTENSION`, `is_valid_shard_name` | Carte `.secluster` (TOML versionné) : zones sans chevauchement, propriété unique d'une position, hystérésis des transferts, marge des fantômes |
| `message` | `crates/shard/src/message.rs` | `ShardMessage` (`Handoff`, `Ghosts`, `Status`, `Close`), `GhostState`, `ShardStatus`, `ShardKind` | Messages entre shards (JSON) |
| `link` | `crates/shard/src/link.rs` | `ShardLink` (trait), `MemoryHub` (`join`, `members`, `bytes`), `MemoryLink` | Lien entre shards d'un processus, ordre d'envoi garanti |
| `node` | `crates/shard/src/node.rs` | `ShardNode` (`zone`, `instance`, `attach`, `outgoing`, `incoming`, `transfer`, `create_instance`, `close_instance`, `should_close`, `status`, `cluster_status`, `stats`, `ghost_count`, `link_bytes`, `set_spawner`, `record_tick`…), `Ghost` (composant), `ShardStats`, `TransferReport`, `InstanceRequest`, `InstanceInfo`, `InstanceSpawner`, `spawn_travelers` | Sharding d'un serveur : transferts aux frontières (hystérésis), fantômes près des frontières (même `NetId` partout), instances créées / fermées à la demande |
| `error` | `crates/shard/src/error.rs` | `ShardError` | « shard « nord » inconnu ; shards connus : … » |
### combat (`se_combat`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `combat` | `crates/combat/src/combat.rs` | `Combat` (`new`, `history`, `stats`, `recent_shots`, `equip_players`, `record`, `resolve`), `CombatConfig` (`new` : plafond de rembobinage 300 ms, 1 s d'historique, boîte 0,9 m, arme et santé par défaut), `CombatStats`, `ShotRecord`, `ShotVerdict`, `CombatEventView` | Validation serveur d'un `FireRequest` : tireur vivant et armé, cadence, munitions, tick vu (ni futur ni au-delà du plafond), portée, puis rayon contre les cibles **rembobinées** au tick vu, ligne de vue contre les `Collider` immobiles, cible vivante, dégâts dans `Health` |
| `history` | `crates/combat/src/history.rs` | `PositionHistory` (`new`, `record`, `range`, `len`, `is_empty`, `ids_near`, `sample`) | Positions par tick (≈ 1 s), interpolées comme chez le client |
| `components` | `crates/combat/src/components.rs` | `Health` (`full`, `alive`), `Weapon` (`damage`, `range`, `cooldown_ticks`, `ammo`, `last_fire_tick`), `register_components` | État du combat dans l'ECS ; `Health` est répliqué par le serveur |
| `ray` | `crates/combat/src/ray.rs` | `ray_aabb` | Rayon (segment) contre AABB |

### server (binaire `server` + bibliothèque)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `lib` | `crates/server/src/lib.rs` | `GameServer` (`new`, `with_setup`, `tick`, `tick_simulate` / `tick_replicate` (phase 34), `poll`, `until_next_tick`, `metrics`, `save_players`, `shutdown_for_update` (phase 13), `console_line`, `resolve_fire` (phase 35) ; champs `engine`, `net`, `ticks`, `mcp`, `resources`, `restored`, `persistence`, `combat` (phase 35), `shard` (phase 34)), `ServerSetup` (`resources`, `restore`, `persistence`), `UpdateShutdown`, `load_replicated_scene`, `equip_3d_avatars` | Moteur + réseau + mesures + MCP + ressources, partagé par le binaire et les tests. Le `ResourceManager` vit dans le monde, donc les outils MCP `list_resources` / `restart_resource` marchent aussi sur le serveur — phase 18 : physique 3D installée, `equip_3d_avatars` (capsule `rapier3d` cinématique) |
| `mcp` | `crates/server/src/mcp.rs` | `ServerMcp` (`pump`), `call`, `server_tool_defs`, `MAX_BOTS_PER_CALL` | Phase 9 : outils MCP `list_players` (phase 31 : `entity_id` stable de chaque avatar), `server_metrics` (lecture), `spawn_bots`, `kick_bots` (run) ; phase 43 : `bot_goto` (bots pilotés par une IA, test `crates/server/tests/llm_bots.rs`) ; phase 35 : `bandwidth_report`, `combat_stats` (lecture), `set_bandwidth_budget`, `combat_fire` (run) ; les autres outils sont délégués à `se_mcp` |
| `cluster` | `crates/server/src/cluster.rs` | `ClusterHost` (`new`, `zone`, `spawner`, `launch_with`, `shutdown`, `join`, champs `hub`, `map`), `LockstepCluster` (`new`, `spawn_travelers`, `step`, `owned`), `zone_config`, `instance_config`, `zone_server`, `instance_server`, `run_shard`, `run_cluster` | Phase 34 : toutes les zones d'un `.secluster` dans un processus, un fil par shard (un `GameServer` est construit sur son fil) ; instances lancées à la demande ; `LockstepCluster` = zones en pas synchronisés sur un fil (tests, captures, simulations) |
| `shard_tools` | `crates/server/src/shard_tools.rs` | `defs`, `handles`, `call` | Phase 34 : outils MCP `list_shards`, `shard_metrics` (read), `create_instance`, `close_instance`, `transfer_player`, `set_layer` (run) |
| `lobby` | `crates/server/src/lobby.rs` | `tool_defs`, `is_tool`, `call`, `server_info`, `start_registration`, `refresh_registration`, `filter_from_args`, `MAX_QUEUE_ROWS`, `LIST_TIMEOUT` ; champ `GameServer::registrar` | Phase 37 : outils MCP du lobby et battements de cœur vers le serveur maître (`--master URL`, `--public-address ip:port`, `--slots N`) |
| `admin` | `crates/server/src/admin.rs` | `ServerAdmin` (`start`, `join_filter` ; champs `config`, `sanctions`, `history`, `alerts`, `web`, `commands`, `counters`), `AdminSetup` (`config`, `data_dir`, `web_port`, `no_web`), `AdminCounters`, `call`, `in_game_command`, `on_events`, `maintain`, `pump_web`, `prometheus`, `lock`, `default_data_dir` | Phase 39 : outils `admin_*` (MCP, console web, panneau en jeu, console `/ban …`) ; bans refusés au handshake ; historique des joueurs ; alertes ; champ `GameServer::admin`, `ServerSetup::admin` |
| `metrics` | `crates/server/src/metrics.rs` | `TickMetrics`, `ServerMetrics` (`collect`, champ `within_targets`) | Tick moyen / max, fréquence mesurée, Ko/s par client (moyenne / max) |
| `building` | `crates/server/src/building.rs` | `BuildingState` (`start`, `spawn_builders`, `builders_done`, `act`, `queue_due`, `queue`, `save_now`, `metrics` ; champs `persistence`, `builders`, `period`, `loaded`), `BuilderBot` (`done`, `plan_len`), `WorldPersistence` (`new`, `with_interval`, `stats`, `backend`), `BuildingMetrics`, `mark_replicated`, `WORLD_QUEUE_INTERVAL` (1 s) | Phase 29 : `se_building` installé dans le serveur, rechargé depuis la base (qui fait foi sur un instantané `--restore`), objets modifiés confiés chaque seconde au `WorldSaver`, écriture à l'arrêt (`GameServer::save_world`, aussi avant une mise à jour) ; objets affichables marqués `Replicated` ; bots bâtisseurs (parcelle + maison de 2 × 2 cases sur 2 niveaux, meubles, semis, trou, arbre abattu, colocataire, porte verrouillée + clé) ; état dans `server_metrics.building` |
| `persistence` | `crates/server/src/persistence.rs` | `Persistence` (`new`, `loader`, `queue_due`, `queue`, `save_now`, `flush`, `metrics`), `PersistMetrics`, `record_of`, `session_of`, `QUEUE_INTERVAL` (1 s) | Phase 10 : positions confiées chaque seconde au `BatchSaver` (lot toutes les 5 s), écriture immédiate au départ d'un joueur, relecture par jeton à la reconnexion ; état dans `server_metrics.persistence` |
| `social` | `crates/server/src/social.rs` | `Social` (`new`, `load_files`, `tick`, `set_bots_talking` ; champs `chat`, `voice`, `bots`, `filter_file`, `last_us`, `max_us`), `BotVoices`, `social_tool_defs`, `call`, `CHAT_CONFIG_FILE`, `VOICE_CONFIG_FILE`, `CHAT_FILTER_FILE` | Phase 36 : à chaque tick, participants (joueurs + bots) relus, chat routé (`se_chat::ChatHub`), commandes `/radio` `/call` `/hangup` `/vc` appliquées, voix routée (`se_voice::VoiceRouter`) puis envoyée aux clients ; voix synthétique des bots ; 9 outils MCP |
| `resources` | `crates/server/src/resources.rs` | `start_resources`, `console_line`, `broadcast_bundles`, `send_all_bundles` | Ressources de la phase 11 côté serveur |
| `main` | `crates/server/src/main.rs` | `main()` | `cargo run -p server -- --headless` ; options `--config F.seserver` (défaut `assets/server.seserver`), `--port`, `--bind`, `--scene`, `--tick-rate`, `--bots N`, `--mcp`, `--mcp-config F`, `--mcp-port N` (défaut : port de la config MCP + 1), `--mcp-stdio NOM` (phase 9), `--ticks`, `--seconds`, `--resources D` (phase 11 : scripts `server/`+`shared/` ici, paquets `client/`+`shared/` envoyés à chaque joueur à son arrivée et diffusés après `restart`), `--save-dir D`, `--restore`, `--update-exit` (phase 13), `--database URL` / `SE_DATABASE_URL`, `--no-database` (phase 10 ; joueurs sauvegardés à l'arrêt et avant une mise à jour ; phase 29 : monde modifiable dans la même base, monde nommé d'après le `name` du `.seserver`), `--builders N` (phase 29 : bots bâtisseurs). Console stdin : commandes de ressources et `update <secondes> [message]` (compte à rebours annoncé chaque seconde, puis `Restarting`, instantané du monde, arrêt et relance du binaire avec `--restore`, ou code 75 avec `--update-exit`). Physique installée, entités de la scène marquées `Replicated`, bilan toutes les 10 s ; phase 34 : `--cluster F.secluster` |
Phase 31 : `GameServer` installe `se_anim` (autorité : interactions), réplique `AnimGraph`, `Emote`, `Interaction`, `Ragdoll`, `ActiveRagdoll` (phase 33 bis) ; sol réel `GroundProvider(ground_height_3d)` (phase 33 bis) ; `asset_root_of(config)`. Phase 79 : `Allure` répliqué (têtes de lecture et pieds épinglés ; champs locaux dans `LOCAL_FIELDS`). Test phase 79 : `crates/server/tests/allure_net.rs` (scène `assets/scenes/allure79.sescene`, l'IA fait courir, tourner puis arrêter le PNJ par `allure_move` ; pieds posés immobiles, os intacts, mêmes états et même pose au même tick chez 2 clients ; `SE_SHOT_DIR` → `allure_course.png`, `allure_virage.png`, `allure_arret.png`). Test phase 33 bis : `crates/server/tests/ragdoll_net.rs` (scène `assets/scenes/ragdoll33bis.sescene`, l'IA pousse le PNJ dans l'escalier par `ragdoll_push`, mêmes états et même point de relevé chez 2 clients ; `SE_SHOT_DIR` → `ragdoll_chute.png`, `ragdoll_au_sol.png`, `ragdoll_releve.png`). Test de validation : `crates/server/tests/handshake.rs` (vrai serveur + 2 clients UDP, l'IA appelle `list_players` puis `anim_start_interaction` en HTTP ; mains < 10 cm sur chaque écran, même instant chez les deux clients ; `SE_SHOT_DIR` → `poignee_de_main_reseau.png`).

Test de validation phase 29 : `crates/server/tests/building_restart.rs` (200 bots bâtisseurs construisent en même temps : 8000 actions validées, sauvegarde par lots, arrêt, nouveau serveur, photographie du monde identique ; variante mémoire toujours exécutée + 3 captures MCP `screenshot` dans `SE_CAPTURE_DIR` ; variante PostgreSQL ignorée sans `SE_TEST_DATABASE_URL`, obligatoire avec `SE_REQUIRE_DB=1`). `SE_TEST_DATABASE_URL=$(./scripts/dev-postgres.sh url) cargo test --release -p server --test building_restart -- --nocapture`.

Test de validation phase 34 : `crates/server/tests/shard.rs` (`bots_cross_three_shards` : 3 shards × 1000 bots voyageurs, 1200 ticks en pas synchronisés : chaque bot dans exactement un shard à chaque tick, aucun saut > vitesse × dt, ~1700 transferts, tick < 50 ms ; `real_client_crosses_border` : vrai client UDP qui traverse 2 frontières sans quitter `Connected`, sans saut ni reconnexion ; `mcp_tools_drive_cluster` : outils MCP dont instance créée puis fermée). `cargo test --release -p server --test shard -- --nocapture`. Capture : `cargo run --release -p server --example shard_map` → `shard_map.png` (dossier courant par défaut).

Test de validation phase 37 : `crates/server/tests/queue.rs` (`cargo test --release -p server --test queue -- --nocapture`) : 1200 arrivées pour 1000 places par les outils MCP (`set_max_slots`, `join_bots`, `list_queue`, `kick_bots`) → 200 en file (positions 1..200) qui entrent strictement dans l'ordre, graphique `target/phase37/queue.png` ; 15 vrais clients UDP pour 5 places (messages `queued` 10→1, entrée dans l'ordre) ; mot de passe, liste blanche, compte en double, prioritaire, clé de session par compte.
| `ops` | `crates/server/src/main.rs` (module privé `ops.rs`) | `check_health`, `HealthFile`, `restart_tracker`, `Backups` | Phase 40 : options `--health-file F`, `--check-health F` (HEALTHCHECK), `--backup-every MIN` ; console `backup` ; `restart_schedule` du `.seserver` déclenche le compte à rebours de `update` |
Test de validation phase 39 : `crates/server/tests/admin.rs` (l'IA retrouve par MCP HTTP le bot dont l'or est passé à 999 999, lit son historique, rollback → inventaire restauré, ban ; ban d'un vrai joueur UDP + reconnexion refusée ; console web : 401/403/200, `/metrics` ; panneau en jeu : `/announce`, faux jeton, rôle insuffisant ; `sanctions.json`).

Test de validation phase 22 : `crates/server/tests/environment.rs` (100 vrais clients UDP ; l'IA change heure, météo, saison et vent par MCP en HTTP ; les 100 clients reçoivent le même environnement que le serveur). Côté serveur : `GameServer` envoie `ServerMessage::Environment` à chaque changement, toutes les 100 ticks et à l'arrivée d'un joueur (`NetServer::sync_environment`, `send_environment`) ; côté client : `NetClient::environment`.

Test de validation phase 13 : `crates/server/tests/core_update.rs` (10 clients UDP : annonce → `shutdown_for_update` → nouveau serveur avec `restore` → tous reconnectés par jeton et repositionnés en ~1,3 s, critère < 30 s).

Test de validation phase 10 : `crates/server/tests/reconnect.rs` (vrai processus `server` + PostgreSQL tué par SIGKILL puis relancé : 3 clients UDP revenus seuls en ~4 s à leur position ; `respawn_mode` `last_position` / `spawn` avec `MemoryStore`). `SE_TEST_DATABASE_URL=$(./scripts/dev-postgres.sh url) cargo test -p server --test reconnect -- --nocapture`.

Test de validation phase 36 : `crates/server/tests/voice_chat.rs` (vrai réseau UDP : 100 bots parlent via `voice_bots_talk`, 2 clients reçoivent un gain qui baisse avec la distance et rien au-delà du rayon ; chat proximité, `/me`, `/g`, filtre, traduction livrée par l'IA ; `assets/chat.toml` et `assets/voice.toml` relus). `cargo test --release -p server --test voice_chat -- --nocapture`.
Tests de validation phase 35 (`SE_PHASE35_OUT=dossier` écrit les mesures en JSON) :
- `crates/server/tests/bandwidth.rs` : foule de 1000 bots serrés (70 m × 70 m) + 4 vrais clients UDP, mesures par `bandwidth_report` ; phase 9 ≈ 16 Ko/s → phase 35 ≈ 8 Ko/s par joueur (< 10), un retardataire connaît toute la foule en ≈ 8 s. `cargo test --release -p server --test bandwidth -- --nocapture` (300 bots en débogage).
- `crates/server/tests/combat.rs` : tireur à 150 ms de RTT (`LagSettings`) sur une cible qui court : 100 % de touches valides (critère ≥ 95 %), rembobinage ≈ 220 ms, 0 touche sans compensation, tirs à côté refusés, triche de cadence / portée / rembobinage refusée (aussi via `combat_fire`).
- Capture : `cargo run -p server --example phase35_chart -- <dossier> phase35.png` (bande passante avant / après + tirs rembobinés).

Test de validation phase 9 : `crates/server/tests/load.rs` (outils MCP appelés en HTTP : 200 puis 1000 bots + 2 vrais clients UDP ; `cargo test --release -p server --test load -- --nocapture` ; seuil de 25 ms vérifié en release seulement).

Données : `assets/net/monde.secluster` (phase 34 : 3 zones), `assets/server.seserver`, `assets/scenes/net_arena.sescene`, `assets/net/{player,tile,rock}_16.png`.

Phase 18 : `assets/server3d.seserver` + `assets/scenes/monde3d.sescene` (village 3D, avatars `personnage.glb`) ; `cargo run --release -p server -- --config assets/server3d.seserver --bots 200` puis `cargo run -p client -- --connect 127.0.0.1:5000`. Test de validation : `crates/server/tests/load3d.rs` (200 bots 3D, `server_metrics` en HTTP : 20 Hz et < 20 Ko/s exigés en release ; corps rapier3d, miroirs clients en 3D animés). `crates/server/tests/common/mod.rs` : client MCP HTTP partagé par les tests.

### pixel (`se_pixel`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/pixel/src/lib.rs` | ré-exports ci-dessous | Sans dépendance graphique (serveur, tests, MCP) |
| `color` | `crates/pixel/src/color.rs` | `Rgba` (`parse` « #rrggbb[aa] »/« transparent », `to_hex`, `over`, `TRANSPARENT`) | Couleur écrite en hexadécimal dans les fichiers |
| `canvas` | `crates/pixel/src/canvas.rs` | `Canvas` (`get`, `set`, `fill`, `blend_from`, `copy_from`, `scaled`, `to_png`, `from_png`), `check_size`, `MAX_SIZE` (1024) | Image RGBA d'une cel |
| `draw` | `crates/pixel/src/draw.rs` | `Brush` (`plot`, `line`, `rect`, `ellipse`, `fill`), `Symmetry`, `pick`, `DrawOp` (`pixels`, `line`, `rect`, `circle`, `ellipse`, `fill`, `clear`, `rows`) | Outils de dessin ; `DrawOp` = JSON de `sprite_draw` |
| `sprite` | `crates/pixel/src/sprite.rs` | `SpriteDoc` (`new`, `cel`, `cel_mut`, `add_layer`, `remove_layer`, `add_frame`, `remove_frame`, `flatten`, `recolor`, `set_clip`, `used_colors`, `to_json`, `from_json`), `Layer`, `Frame`, `Clip`, `SPRITE_VERSION` | `.sesprite` : calques, frames, durées, clips |
| `palette` | `crates/pixel/src/palette.rs` | `Palette` (`simple16`, `from_json`, `to_json`) | `.sepalette` |
| `anim` | `crates/pixel/src/anim.rs` | `AnimSheet` (`clip`, `frame_at`), `AnimFrame`, `export_sheet`, `Export`, `preview`, `onion_skin` | `.seanim`, spritesheet horizontale, aperçu sur damier, pelure d'oignon |
| `component` | `crates/pixel/src/component.rs` | `SpriteAnimation` (`anim`, `clip`, `speed`, `time`), `AnimLibrary` (ressource, `.seanim` relus à chaud), `animate_sprites` (système à pas fixe), `register_pixel_components` | Animation en jeu : écrit `Sprite::image` et `Sprite::region` |
| `aseprite` | `crates/pixel/src/aseprite.rs` | `import_aseprite` | Import `.ase`/`.aseprite` (calques, durées, tags → clips) via `asefile` |
| `editor` | `crates/pixel/src/editor.rs` | `PixelEditor` (`open`, `new_sprite`, `pointer_down/move/up`, `commit`, `reload_if_changed`, `display`, `add_layer`, `add_frame`, `remove_frame`), `Tool`, `save_command`, `derived_paths` | État du panneau sans UI ; enregistrement = `Command::Batch` de `WriteFile` (`.sesprite` + `.png` + `.seanim`) |

Phase 25 (`crates/pixel/src/effects.rs`) : `rotsprite` (Scale2x ×3 puis rotation au plus proche), `scale2x`, `palette_swap`, `outline`, `normal_map` (relief tiré de la luminosité), `parse_hex_color`, `apply_pixel_style` (palette → RotSprite → contour, pour le composant `PixelStyle`).

Tests : `crates/pixel/tests/aseprite.rs` (fichier Aseprite écrit octet par octet). Validation : `crates/mcp/tests/pixel_tools.rs` (l'IA crée un objet 32×32 de 4 frames par MCP, il s'anime en jeu sans redémarrage, retouche dans le panneau relue à chaud, undo).

### tilemap (`se_tilemap`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `geometry` | `crates/tilemap/src/geometry.rs` | `cell_center`, `world_to_cell` (exact pour les 4 formes), `map_bounds`, `neighbors`, `neighbors_in_map` | Repère : coin bas gauche, Y vers le haut, ligne 0 en bas |
| `quads` | `crates/tilemap/src/quads.rs` | `TileQuad` (`center`, `size`, `uv`, `rotation`, `flip_h/v/d`, `tile`, `cell`), `tile_quads` (ordre arrière → avant), `occluder_rects` (tuiles carrées fusionnées par ligne) | Tuiles à dessiner, retournements Tiled appliqués |
| `autotile` | `crates/tilemap/src/autotile.rs` | `AutoTileLayout` (`Simple16`, `Blob47` ; hexagones : 6 bits), `BLOB47_MASKS`, `blob_reduce`, `blob47_index`, `autotile_variant`, `apply_autotile`, `PaintValue` (`Tile`, `Terrain`, `Erase`), `paint`, `new_map`, `validate`, `validate_tileset` | Auto-tiling (valeur = `first_tile + variante + 1`) |
| `tmx` | `crates/tilemap/src/tmx.rs`, `xml.rs` | `import_tmx`, `import_tmx_str`, `TmxOptions` (`pixels_per_meter`), `TmxImport` (`layers`, `warnings`), `DEFAULT_PIXELS_PER_METER` | Import Tiled : orthogonal, iso, hexagonal (stagger odd), CSV / base64 non compressé / XML, tileset intégré ou `.tsx` ; petit parseur XML maison |
| `error` | `crates/tilemap/src/error.rs` | `TilemapError` | Erreurs lisibles |

Tests : unitaires + `crates/tilemap/tests/data/village.tmx` / `.tsx`.

### render2d (`se_render2d`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `renderer` | `crates/render2d/src/renderer.rs`, `lit.wgsl`, `occluder.wgsl` | `Renderer2d` (`new`, `load_texture`, `load_normal_map`, `replace_texture`, `texture_size`, `set_default_filter`, `draw`, `stats`, `WHITE`, `FLAT_NORMAL`), `Sprite2d` (dont `normal`, `lit`), `Light2d` (`point`, `cone`), `Occluder`, `Frame2d` (`unlit`), `DrawStats`, `MAX_LIGHTS` (128) | Sprites instanciés éclairés : normal maps tournées avec le sprite, lumières point/spot, ombres par marche de rayon dans un masque d'occulteurs ; 1 appel de dessin par suite (texture, normal map, filtrage) |
| `effects` | `crates/render2d/src/effects.rs` | `parallax_sprites`, `weather_sprites` (déterministe : temps + graine), `Weather`, `WeatherKind`, `MAX_WEATHER_PARTICLES` | Parallax répété, pluie / neige / brouillard |

### anim (`se_anim`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/anim/src/lib.rs` | ré-exports ci-dessous | Animation avancée CPU (client, serveur, éditeur, MCP) |
| `skeleton` | `crates/anim/src/skeleton.rs` | `Skeleton` (`joint_count`, `clip_index`, `clip_names`, `node_index`, `node_names`, `sample_pose`), `AnimationClip`, `AnimChannel`, `AnimProperty`, `Interpolation`, `NodeData`, `SkinData`, `clip_time`, `load_skeleton_glb`, `skeleton_from_glb_bytes`, `read_skeleton` | Squelettes et clips glTF (déplacés de `se_render`, ré-exportés là-bas) |
| `pose` | `crates/anim/src/pose.rs` | `Trs`, `LocalPose` (`rest`, `sample`, `apply_clip`, `blend`, `blend_masked`, `globals`), `BoneMask` (`all`, `from_roots`), `palette` | Poses locales, mélanges, couches masquées, palette d'os |
| `blend_tree` | `crates/anim/src/blend_tree.rs` | `weights_1d`, `weights_2d` | Poids 1D (seuils) et 2D (« gradient band »), somme = 1 |
| `graph` | `crates/anim/src/graph.rs` | `AnimGraphAsset` (`from_json`, `to_json`, `validate`, `clips`, `locomotion_template`), `AnimGraph` (composant : `new`, `param`, `advance`, `pose`), `ParamDef`, `ParamKind`, `StateDef`, `Motion`, `Transition`, `Condition`, `CondOp`, `Blending`, `GRAPH_VERSION`, `GRAPH_EXTENSION` | Machine à états `.seanimgraph`, erreurs qui listent états et paramètres |
| `ik` | `crates/anim/src/ik.rs` | `two_bone_ik` | IK analytique deux os (pôle, poids), extrémité qui garde sa rotation |
| `foot_ik` | `crates/anim/src/foot_ik.rs` | `FootIk` (composant), `FootState`, `LegChain`, `GroundQuery` (trait), `FlatGround`, `GroundProvider` (ressource), `WorldGround`, `update`, `apply` | Pieds sur le sol réel, verrouillés pendant l'appui, bassin abaissé |
| `ragdoll` | `crates/anim/src/ragdoll.rs` | `Ragdoll` (composant, `with_impulse`), `start`, `step`, `globals` | Verlet déterministe sur les os ; `globals_from_points` (phase 33 bis) |
| `active_ragdoll` | `crates/anim/src/active_ragdoll.rs` | `ActiveRagdoll` (composant, `drives_pose`), `RagdollState` (`name`), `RagdollSims` (ressource, autorité), `RagdollSim`, `StepOutcome`, `step` (serveur), `globals` | Phase 33 bis : ragdoll actif façon GTA 4 — un corps rigide `rapier3d` par os, articulations anatomiques (genoux/coudes en charnière, hanches/épaules/colonne/cou limités), muscles = moteurs d'articulation qui suivent l'animation, équilibre assisté et pas pendant la titubation, chute au-delà de 1,1 m/s × tonus, bras tendus vers le sol, au sol, relevé mélangé vers l'animation ; croc-en-jambe ; décidé au serveur, os répliqués (position + rotation) |
| `pantin` | `crates/anim/src/pantin.rs` | `AuthoredClip` (`new`, `from_json`, `to_json`, `validate_bones`, `layer_mut`, `layer_names`, `set_key`, `set_ik_key`, `remove_key`, `key_count`, `key_times`, `pose_at`, `joint_positions`, `mirrored`, `save_pose`, `apply_pose`, `from_clip`, `retargeted`), `Layer`, `LayerMode`, `BoneTrack`, `BoneKey`, `IkTrack`, `IkKey`, `Curve`, `SavedPose`, `bake`, `export_glb`, `from_text`, `TEXT_GESTURES`, `ik_chain`, `model_to_local`, `mirror_name`, `CLIP_VERSION`, `CLIP_EXTENSION`, `PANTIN_FPS`, `MAX_DURATION` | Phase 80 : clips `.seclip` créés dans l'éditeur (clés, courbes, couches, IK/FK, miroir, poses, retarget, export `.glb`, création depuis un texte) ; `AnimAssets::clip("anim/x.seclip")` les pré-calcule pour l'entité (reciblés si besoin, relus à chaud) ; `is_authored_clip` (`eval`) les fait passer par le CPU |
| `allure` | `crates/anim/src/allure.rs` | `Allure` (composant : `pose`, `pose_at`, `blend_weight`, `current_clip`), `AllureTrack`, `Playhead` (`time_at`), `MotionDatabase` (`build`, `clip_index`, `frame_at`, `query`, `search`, `cost`), `DbClip`, `DbFrame`, `MotionDbCache` (ressource : `get`), `AllureRoots` / `RootState` (autorité), `SearchInput`, `search_step`, `step`, `StepContext`, `StepOutcome`, `apply_feet`, `predict_allure`, `yaw_of`, `DEFAULT_CLIPS`, `SAMPLE_RATE`, `TRAJECTORY_TIMES`, `FEATURES`, `ALLURE_LOCAL_FIELDS` | Phase 79 : motion matching. Base de mouvements (30 poses/s, 21 caractéristiques : trajectoire 0,2/0,4/0,6 s, pieds, vitesses), recherche tous les 2 ticks, fondus sans pied qui glisse (transition refusée si un pied posé devrait bouger), déplacement par le pied d'appui (PNJ) ou externe avec vitesse de lecture ajustée (joueurs), pieds épinglés par IK pendant les fondus, têtes de lecture ancrées sur des ticks (même pose sur tous les clients), prédiction du joueur local |
| `retarget` | `crates/anim/src/retarget.rs` | `MIXAMO_BONES`, `normalize_bone_name`, `standard_name`, `BoneMap` (`auto`, `root_pair`), `retarget_clip`, `node_position` | Mixamo → moteur : noms, demi-tour, côtés, directions d'os, proportions |
| `emote` | `crates/anim/src/emote.rs` | `Emote` (composant : `new`, `weight_at`) | Couche ponctuelle avec fondus, masque d'os |
| `interaction` | `crates/anim/src/interaction.rs` | `Interaction` (composant : `handshake`, `started`, `time_at`, `hand_weight`), `HANDSHAKE`, `GRIP_GAP`, `yaw_facing`, `step_interactions` (serveur), `sync_interaction_clock` (client), `apply_hand_ik` | Interactions à deux décidées par le serveur, temps synchronisé par le tick |
| `assets` | `crates/anim/src/assets.rs` | `AnimAssets` (ressource : `new`, `root`, `skeleton`, `clip` (dont `autre.glb#clip` reciblé), `graph`, `refresh`, `insert_skeleton`, `insert_graph`, `clear`) | Cache paresseux, graphes relus à chaud |
| `eval` | `crates/anim/src/eval.rs` | `evaluate_entity`, `entity_palette`, `entity_joint_positions`, `has_advanced_anim`, `PoseResult` (`palette`, `position`) | Pose finale : base (interaction / Allure / graphe / `Animator`) → émote → IK mains → pieds d'Allure (`apply_feet`) → IK pieds → ragdoll |
| `system` | `crates/anim/src/system.rs` | `install_anim`, `register_anim_components` (dont `Allure`), `anim_step` (système exclusif ; autorité : pas d'Allure), `advance_local` (client réseau), `sync_allure_clock` (client), `predict_local` (client : Allure du joueur local), `AnimSettings` (`authority`) | Installation et pas fixe |
| `error` | `crates/anim/src/error.rs` | `AnimError` | « clip « x » introuvable dans « m.glb » ; clips existants : … » |

Validation phase 80 : `crates/mcp/tests/pantin_tools.rs` (clip de 10 s créé par les outils du panneau Pantin, exporté en `.glb`, joué en jeu à l'identique de l'aperçu ; animation depuis un texte ; timeline cinématique ; undo). Tests : unitaires dans chaque module ; `crates/anim/tests/personnage.rs` (os, clips, cheville d'appui à 1,1 m/s) ; `crates/anim/tests/mixamo.rs` (clip Mixamo rejoué sur `personnage.glb`). Validation : `crates/client/tests/anim31_stairs.rs` et `crates/server/tests/handshake.rs` ; phase 33 bis : `crates/anim/tests/active_ragdoll.rs` (poussée légère, forte, escalier, déterminisme) et `crates/server/tests/ragdoll_net.rs` ; phase 79 : `crates/anim/tests/allure.rs` (base, course/virage/arrêt sous 16 découpages : glissement, os, jambes, saut de pose ; prédiction du joueur = serveur) et `crates/server/tests/allure_net.rs` (validation réseau). Captures : `SE_SHOT_DIR=dossier`.
| `billboard` | `crates/render2d/src/billboard.rs` | `billboard_model` (silhouette exacte des pixels opaques → ombre découpée sans test alpha), `billboard_matrix`, `Facing`, `ALPHA_CUTOFF` | Mode 2.5D : sprite dans le monde 3D éclairé par le soleil |

Se branche via `WindowRenderer::render_custom` / `OffscreenRenderer::render_custom` (+ `format`, `size`) et le type `se_render::CustomDraw`. Tests : `crates/render2d/tests/lit.rs` (GPU : atténuation, ombre derrière un mur, normal map, cône du spot). Banc d'essai : `cargo run -p se_render2d --release --example bench2d -- --seconds 20 [--sprites N --lights N --no-lighting]`. Validation MCP : `crates/mcp/tests/twod_tools.rs`.

### editor (binaire)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `main` | `crates/editor/src/main.rs` | `main()` | `cargo run -p editor [-- --project D] [--modkit KIT] [--scene F] [--seconds N]` (phase 86 : `--modkit` ouvre un jeu compilé à travers son kit de mod) ; config MCP dans `<projet>/.simpleengine/mcp.toml` ; clavier → jeu pendant la lecture quand la souris est sur le viewport |
| `state` | `crates/editor/src/state.rs` | `EditorState` (champ `profiler` et `export_profile` (phase 63) ; `new`, `mode`, `execute`, `undo`, `redo`, `create_entity`, `delete_selected`, `open_scene`, `save_scene`, `play`, `pause`, `step`, `stop`, `update`, `start_mcp`, `stop_mcp`, `save_mcp_config`, `mcp_url`, `run_tool` / `run_tool_quiet` : un panneau appelle un outil MCP comme l'IA, client « editeur »), `PlayMode` | État de l'éditeur sans UI : moteur, historique, MCP, console ; Stop restaure la scène (IDs compris) |
| `panels` | `crates/editor/src/panels.rs` | `EditorUi`, `Tab`, `default_layout` | Barre de menus, barre d'outils, panneaux `egui_dock` (Viewport, Pixel art, Hiérarchie, Inspecteur, Console, Journal IA, Assets), fenêtre Paramètres > IA |
| `palette` | `crates/editor/src/palette.rs` | `CommandPalette`, `PaletteAction`, `PaletteEntry`, `GizmoTool`, `SHORTCUTS`, `TABS`, `EXTRA_TABS`, `fuzzy_score`, `base_entries` | Phase 57 : palette de commandes (Ctrl+K / Ctrl+P), recherche floue sans accents, outils Q/W/E/R (AZERTY A/Z/E/R), raccourcis Ctrl+1…8, F1 |
| `panels::ui_editor` | `crates/editor/src/panels/ui_editor.rs` | `UiEditorPanel` | Phase 57 : onglet « Éditeur d'UI » (aperçu vivant d'un `.seui`, sélection d'un widget, propriétés, JSON, enregistrement annulable) |
| `panels::profiler` | `crates/editor/src/panels/profiler.rs` | (interne) `Viewer::profiler_ui` | Phase 63 : « Démarrer la mesure » / « Arrêter la mesure », graphe empilé par image (logique, rendu, interface, mcp) + courbe GPU, info-bulle par image, tableau moyenne/95 %/max, « Exporter la trace » (`EditorState::export_profile` → `profiles/editeur.json`, annulable) |
| `panels::pixel` | `crates/editor/src/panels/pixel.rs` | `PixelPanel` | Panneau Pixel art : outils (raccourcis B E L R C G I), symétrie, pelure d'oignon, palette, calques, frames, durées, aperçu animé ; double-clic sur un `.sesprite` dans Assets ; chaque trait = commande annulable ; suit les modifications de l'IA |
| `panels::pantin` | `crates/editor/src/panels/pantin.rs` | `PantinPanel` | Phase 80 : onglet « Pantin » — timeline du `.seclip` (un losange par clé, tête de lecture), aperçu fil de fer face / profil, clé de l'os choisi (rotation, translation, courbe), IK/FK, couches, miroir, poses, retarget, depuis un texte, import, jouer sur l'entité sélectionnée, placer dans une cinématique, export `.glb` ; passe par les outils MCP `pantin_*` |
| `panels::cine` | `crates/editor/src/panels/cine.rs` | `CinePanel` | Panneau Cinématique (phase 59) : choix du `.secine`, timeline (pistes, clés, événements, tête de lecture cliquable), lecture, aperçu rendu à l'instant courant, export vidéo, photo, enregistrement et saut dans un replay ; passe par les outils MCP (`run_tool`) ; suit les modifications de l'IA |
| `panels::reflection` | `crates/editor/src/panels/reflection.rs` | `ReflectionPanel`, `load_flow` | Phase 44 : onglet « Réflexion IA » — déroulé d'un script en cartes sur un rail numéroté (pastille Début / Choix / Action / Fin, lignes du script, branches écrites en clair), résumé et liens vers le journal IA ; « Suivre l'exécution » marque « EN COURS » les étapes qui tournent (estompées sur 1,5 s) |
| `panels::brain` | `crates/editor/src/panels/brain.rs` | `BrainPanel` | Phase 67 : onglet « Instinct » — cerveaux du projet, sens et actions, Entraîner / Arrêter l'entraînement / Geler, courbe (réussite, récompense), Comparer avant / après, « Voir un essai » (vue fantôme d'un épisode sur une carte jamais vue) ; passe par les outils MCP `brain_*` |
| `panels::talk` | `crates/editor/src/panels/talk.rs` | `TalkPanel` | Phase 68 : onglet « Dialogue » du panneau Mini IA — modèles `.setalk`, Affiner (3 itérations) / Arrêter / Enregistrer la meilleure version / Évaluer, courbe de perte et note de chaque version, conversation de test avec un PNJ ; passe par les outils MCP `talk_*` |
| `panels::particles` | `crates/editor/src/panels/particles.rs` | `ParticlesPanel` | Phase 23 : onglet « Particules » — préréglages, description libre (`effect_from_text`), curseurs de l'émetteur sélectionné ; via `Command::SetComponent` (validé au relâchement) |
| `panels::code` | `crates/editor/src/panels/code.rs` | `CodePanel` (`open`, `buffer`, `marked_lines`), `GitPanel`, `highlight` | Phase 58 : onglet « Code » (scripts .luau, coloration Luau Forge Doux, gouttière + numéros de ligne, clic dans la gouttière = point d'arrêt (`ScriptHost::set_breakpoint`), barre du débogueur : ligne arrêtée ▶, Continuer, Pas à pas, pile, auto-complétion Ctrl+Espace / « . », syntaxe vérifiée en direct, Ctrl+S = `Command::WriteFile`, tests Luau) et onglet « Git » (statut, diff, commit, historique) |
| `panels::collab` | `crates/editor/src/panels/collab.rs` | `CollabWindow` | Phase 58 : fenêtre Fichier > Collaboration… (héberger, rejoindre avec jeton, présents humain / IA, sélection, nombre de modifications) ; la hiérarchie affiche qui a sélectionné quoi |
| `collab` | `crates/editor/src/collab.rs` | `EditorState::collab_host` / `collab_join` / `collab_leave` / `collab_status` / `collab_watchers`, `DEFAULT_PORT` | Phase 58 : édition à plusieurs (`se_collab`) branchée sur l'historique de l'éditeur ; une image = envoyer les commandes locales, appliquer celles des autres, présence |
| `viewport` | `crates/editor/src/viewport.rs` | `Viewport` (`render`, `pick`, `frame_all`, `screen_to_world`, `world_to_screen`, `set_clear_color`) | Rendu de la scène dans une texture affichée par egui |
| `gfx` | `crates/editor/src/gfx.rs` | `Gfx` | Fenêtre, surface wgpu, egui-winit + egui-wgpu |
| `actions` | `crates/editor/src/actions.rs` | `EDITOR_ACTIONS`, `EditorAction`, `Mcp` (`Tools`, `UiOnly`), `action_for`, `normalize_label` | Phase 42 : chaque action de l'éditeur et son outil MCP ; **ajouter un bouton = ajouter sa ligne ici** |
| `mcp_tools` | `crates/editor/src/mcp_tools.rs` | `editor_tool_defs` | Phase 42 : outils propres à l'éditeur `stop`, `select_entity`, `focus_view` (`EditorState::focus_request`), `clear_console`, phase 58 : `collab_host`, `collab_join` (`kind` human / ai), `collab_status`, `collab_leave` ; `run_tool` passe aussi par ces outils ; `run`/`step` par MCP mémorisent la scène comme Play |
| `theme` | `crates/editor/src/theme.rs` | `color::*`, `apply`, `panel_frame`, `section`, `pill`, `accent_button` | Thème « Forge Doux » (polices Manrope + JetBrains Mono, `crates/editor/assets/fonts`, licence OFL) |

Validation phase 42 : `crates/editor/tests/mcp_coverage.rs` — trouve tout seul les boutons du code de l'éditeur, exige une entrée dans `actions.rs` pour chacun et un outil MCP existant pour chaque action (100 % ; seules la sécurité MCP et la disposition des panneaux sont exemptées). `cargo test -p editor --test mcp_coverage -- --nocapture` affiche le tableau.

Validation phase 58 : `crates/editor/tests/collab.rs` — un hôte, un humain et une IA (outils MCP) modifient la même scène en même temps ; scènes identiques, présence, annulation, mauvais jeton refusé, départ.

Test de validation : `crates/editor/tests/pong.rs` — la scène `examples/pong` (créée uniquement via MCP : `write_script`, `create_entity`, `set_component`, `save_scene`) se joue et Stop la restaure. Jouer : `cargo run -p editor -- --project examples/pong --scene examples/pong/assets/scenes/pong.sescene`, Play, souris sur le viewport, W/S et flèches.

---

## Outils MCP implémentés

| Outil | Fichier | Phase |
|---|---|---|
| `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene`, `undo`, `redo`, `run`, `pause`, `step`, `screenshot`, `get_logs`, `write_script`, `reload_script` | `crates/mcp/src/dispatch.rs` | 5 (servis aussi par l'éditeur en phase 6) |
| `chat_send`, `chat_history`, `set_chat_filter`, `chat_pending_translations`, `chat_submit_translation`, `chat_set_member`, `voice_stats`, `voice_bots_talk`, `set_voice_range` | `crates/server/src/social.rs` (serveur de jeu) | 36 |
| `list_players`, `server_metrics`, `spawn_bots`, `kick_bots` ; `bandwidth_report`, `set_bandwidth_budget`, `combat_stats`, `combat_fire` | `crates/server/src/mcp.rs` | 9 ; 35 |
| `list_queue`, `whitelist_list`, `list_servers`, `server_register_status` (read) ; `set_max_slots`, `join_bots`, `whitelist_add`, `whitelist_remove` (run) | `crates/server/src/lobby.rs` | 37 |
| `sprite_create` (dont import Aseprite), `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_set_timing`, `anim_generate` | `crates/mcp/src/pixel.rs` | 14 |
| `get_render_settings`, `set_render_quality`, `set_render_effect` | `crates/mcp/src/render.rs` | 19, 20 |
| `get_lueur` | `crates/mcp/src/render.rs` | 70 |
| `crowd_settings_get`, `crowd_settings_set`, `crowd_stats`, `crowd_spawn_test`, `crowd_set_friends` | `crates/mcp/src/crowd.rs` | 33 |
| `character_list_parts`, `character_create`, `character_set`, `character_randomize`, `character_save` (`Command::WriteFile`), `character_preview` (PNG), `cloth_attach`, `cloth_set_params`, `lipsync_say` | `crates/mcp/src/character.rs` | 32 |
| `list_shards`, `shard_metrics`, `create_instance`, `close_instance`, `transfer_player`, `set_layer` | `crates/server/src/shard_tools.rs` | 34 |
| `audio_probe`, `audio_map`, `list_audio_options`, `set_music_state`, `request_music` | `crates/mcp/src/audio.rs` | 55 |
| `world_partition`, `world_open_map`, `world_status` (aperçu PNG), `world_set_source`, `world_add_interior`, `world_create_instance`, `world_list_maps` | `crates/mcp/src/world.rs` | 27 |
| `sprite_add_layer`, `sprite_set_layer`, `sprite_remove_layer`, `anim_remove_frame` | `crates/mcp/src/pixel.rs` | 42 |
| `view_from`, `record_video`, `read_ui`, `observe`, `press_action`, `playtest_report` | `crates/mcp/src/play.rs` | 43 |
| `explain_script`, `get_script_flow` | `crates/mcp/src/flow_tools.rs` | 44 |
| `bot_goto` (serveur) | `crates/server/src/mcp.rs` | 43 |
| `new_scene`, `remove_component`, `find_tools`, `tool_coverage` | `crates/mcp/src/editing.rs`, `catalog.rs` | 42 |
| `city_generate`, `vegetation_scatter`, `vegetation_brush` | `crates/mcp/src/populate.rs` | 28 |
| `proc_terrain`, `proc_forest`, `proc_maze`, `proc_dungeon`, `proc_caves`, `proc_rivers_roads`, `proc_village`, `proc_level_2d`, `proc_graph_run` (groupe « génération procédurale » ; graphe de zone `semis/<zone>.seproc` rejoué à chaque appel, un undo, aperçu PNG, points de vue suggérés) | `crates/mcp/src/proc.rs` | 82 |
| `mod_moddable_list`, `mod_set_moddable` (groupe « Greffe (mods) » ; case « moddable » du `.seproj`, seule la section `[mods]` est réécrite ; aussi panneau « Mods » de l'éditeur) | `crates/mcp/src/mods.rs` | 86 |
| `nav_build`, `nav_path`, `nav_add_obstacle`, `crowd_spawn`, `crowd_status` | `crates/mcp/src/nav.rs` | 28 |
| `get_environment`, `set_weather`, `set_time_of_day`, `set_season`, `set_wind` | `crates/mcp/src/environment.rs` | 22 |
| `ui_list`, `ui_get`, `ui_set`, `ui_click`, `ui_input`, `ui_open`, `ui_get_screen`, `ui_write_screen`, `ui_list_templates`, `ui_import_template` (groupe « interface ») | `crates/mcp/src/ui.rs` | 56 |
| `stop`, `select_entity`, `focus_view`, `clear_console` (éditeur seulement) | `crates/editor/src/mcp_tools.rs` | 42 |
| `profile_start`, `profile_stop`, `get_profile`, `export_profile`, `gpu_timings`, `list_crashes`, `read_crash`, `golden_capture`, `golden_check`, `perf_baseline`, `perf_check` | `crates/mcp/src/debug.rs` | 63 |
| `translation_coverage`, `list_missing_translations`, `set_translations`, `set_language`, `get_accessibility`, `set_accessibility` ; `screenshot` + `color_vision` | `crates/mcp/src/locale.rs` | 64 |
| `tilemap_create`, `tilemap_paint` (tuile, terrain auto-tilé, gomme), `tilemap_import_tmx`, `tilemap_info`, `sprite_normal_map`, `sprite_bake_style` | `crates/mcp/src/twod.rs` | 25 (lumières, parallax, météo, `PixelStyle`, `Billboard` : composants via `create_entity`/`set_component`) |
| `list_game_templates`, `create_game`, `list_games`, `get_game`, `generate_level`, `create_npc`, `create_quest`, `balance_game` | `crates/mcp/src/gamegen.rs` | 47 |
| `build_place`, `build_remove`, `furniture_place`, `ground_dig`, `plant_seed`, `plant_harvest`, `tree_spawn`, `tree_chop`, `property_create`, `property_set_owner`, `property_add_roommate`, `key_give`, `building_list` (groupe « monde modifiable ») | `crates/mcp/src/building.rs` | 29 |
| `spawn_builders` (serveur de jeu seulement) | `crates/server/src/mcp.rs` | 29 |
| `material_from_text`, `effect_from_text`, `check_shader`, `write_shader`, `set_render_style` (groupe « matériaux et effets ») | `crates/mcp/src/materials.rs` | 23 |
| `get_render_capabilities`, `set_upscaling`, `set_raytracing`, `screenshot_path_traced` (groupe « qualité du rendu ») | `crates/mcp/src/quality.rs` | 24 |

---

## Formats de fichiers implémentés

| Extension | Lecture | Écriture | Fichier |
|---|---|---|---|
| `.sescene` | `se_core::load_scene` | `se_core::save_scene` | `crates/core/src/scene.rs` |
| `.seprefab` | `se_core::load_prefab` / `resolve_prefab_file` | `PrefabFile::to_json` (outils MCP `prefab_create`, `prefab_variant`) | `crates/core/src/prefab.rs` |
| `.ktx2` (BC7 + zstd) | `se_render::ImageData::from_file` / `ktx2::read_ktx2` | `se_render::ktx2::write_ktx2` | `crates/render/src/ktx2.rs` |
| `.seproj` | `ProjectFile::to_toml` | `crates/build/src/project.rs` |
| `.sepak` | `se_build::mount_pak` | `se_build::write_pak` | `crates/build/src/pak.rs` |
| `input.toml` | `se_input::InputMap::load` | `InputMap::to_toml_string` | `crates/input/src/map.rs` |
| `<langue>.json` | `se_i18n::Translator::load_dir` | `LocaleFile::to_json` | `crates/i18n/src/translator.rs` |
| `.sestore` | `se_store::StoreCatalog::load` | `StoreCatalog::to_json` (outil `store_add_item`) | `crates/store/src/catalog.rs` |
| `news.json` | `se_community::NewsFeed::load` | `NewsFeed::save` (outil `post_news`) | `crates/community/src/news.rs` |
| `launcher.json` | `se_community::LauncherManifest::load` | (à la main) | `crates/community/src/manifest.rs` |
| `chat.toml` (v1) | `se_chat::ChatConfig::from_toml` | — | `crates/chat/src/config.rs` |
| `chat_filter.json` (v1) | `se_chat::ChatFilter::load` | `ChatFilter::to_json` (outil `set_chat_filter`) | `crates/chat/src/config.rs` |
| `voice.toml` (v1) | `se_voice::VoiceConfig::load` | — | `crates/voice/src/config.rs` |
| `accessibility.toml` | `se_ui::AccessibilitySettings::load_or_default` | `AccessibilitySettings::save` | `crates/ui/src/accessibility.rs` |
| réglages audio `.toml` | `se_audio::AudioSettings::load` | `AudioSettings::save` | `crates/audio/src/settings.rs` |
| `audio/music.toml` (musique dynamique) | `se_audio::MusicConfig::load` | `MusicConfig::save` | `crates/audio/src/music.rs` |
| `.seterrain` (+ PNG hauteurs / poids) | `se_terrain::TerrainFile` | `TerrainFile` | `crates/terrain/src/file.rs` |
| `.sevehicle` | `se_vehicle::VehicleType` | `VehicleType` (outil `vehicle_create_type`) | `crates/vehicle/src/file.rs` |
| `.seworld` (+ tuiles `.sescene`) | `se_world::WorldFile::load` | `WorldFile::to_json`, `Partition::write`, `WorldStreamer::write_back` | `crates/world/src/format.rs` |
| `.seserver` | `se_net::ServerConfig::load` | (à la main) | `crates/net/src/config.rs` |
| `.secluster` | `se_shard::ClusterMap::load` / `from_toml` | `ClusterMap::to_toml` | `crates/shard/src/map.rs` |
| `.sedeploy` | `se_deploy::DeployTarget::load` | `DeployTarget::to_toml` (outil MCP `set_deploy_target`) | `crates/deploy/src/target.rs` |
| `.seres` | `se_resources::ResourceManifest::load` | `ResourceManifest::to_toml` | `crates/resources/src/manifest.rs` |
| `.semanifest` | `se_assets::AssetManifest::load` | `se_assets::AssetManifest::save` | `crates/assets/src/manifest.rs` |
| `crowd.toml` | `se_ecs::CrowdSettings::from_toml` | `CrowdSettings::to_toml` (outil `crowd_settings_set`) | `crates/ecs/src/crowd.rs` |
| `.seui` | `se_ui::ScreenDoc` (`serde_json`) | outil MCP `ui_write_screen`, éditeur d'UI | `crates/ui/src/seui.rs` |
| `.sesprite` | `se_pixel::SpriteDoc::from_json` | `SpriteDoc::to_json` (pixels en texte, une ligne par rangée) | `crates/pixel/src/sprite.rs` |
| `.seanim` | `se_pixel::AnimSheet::from_json` | `export_sheet` + `AnimSheet::to_json` | `crates/pixel/src/anim.rs` |
| `.sepalette` | `se_pixel::Palette::from_json` | `Palette::to_json` | `crates/pixel/src/palette.rs` |
| `.ase`, `.aseprite` (import) | `se_pixel::import_aseprite` | — | `crates/pixel/src/aseprite.rs` |
| `.secrash` (JSON, rapport de crash) | `se_debug::crash::read_crash` | crochet de panique (`crash::install`), `write_report_to` | `crates/debug/src/crash.rs` |
| `.seperf` (JSON, référence de perf) | `se_debug::PerfBaseline::load` | `PerfBaseline::save` | `crates/debug/src/perf.rs` |
| `golden/<nom>.png` + `.json` | `se_debug::golden::check_file` | outil `golden_capture` | `crates/debug/src/golden.rs`, `crates/mcp/src/debug.rs` |
| `.secharacter` (JSON, `version` 1) | `se_character::Character::from_file` | `Character::to_pretty_json` (outil `character_save`) | `crates/character/src/character.rs` |
| `characters/catalog.json` (`version` 1) | `se_character::Catalog::load` | `tools/blender/personnage_pieces.py` | `crates/character/src/catalog.rs` |
| `.senedo` (poids NeDO : en-tête JSON versionné + f32) | `se_cloth::NedoWeights::from_file` | `tools/nedo/convert.py` | `crates/cloth/src/nedo.rs` |
| `.sekit` (kit modulaire, JSON, `version`) | `se_populate::Kit::from_json` | `Kit::to_json` (+ `default_kit_models` pour les `.glb`) | `crates/populate/src/kit.rs` |
| `.semod` (mod : dossier ou zip, manifeste `mod.toml` TOML `version`) | `se_mods::ModPackage::open`, `ModManifest::load` | `se_mods::write_semod`, `sign_mod` | `crates/mods/src/package.rs`, `manifest.rs` |
| `modkit.toml` (kit de mod exporté au build, TOML `version`) | `se_build::ModKitManifest::load` | `se_build::export_modkit` | `crates/build/src/mods.rs` |
| `.seproc` (graphe Semis, JSON, `version`) | `se_proc::ProcGraph::from_json` | `ProcGraph::to_json` (outils `proc_*`, panneau Semis) | `crates/proc/src/graph.rs` |
| `.seinstances` (instances de végétation, JSON, `version`) | `se_populate::InstancesFile::from_json` | `InstancesFile::to_json` | `crates/populate/src/vegetation.rs` |

### build (`se_build`, binaire `sebuild`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/build/src/lib.rs` | ré-exports ci-dessous | Point d'entrée |
| `project` | `crates/build/src/project.rs` | `ProjectFile` (`load`, `from_toml`, `to_toml`, `executable_name`, `assets_dir`), `SteamSettings` (`app_id`, `depot_id`, `require_steam`, `depot`), `PROJECT_VERSION`, `PROJECT_EXTENSION`, `is_safe_relative`, `sanitize_file_name` | Fichier `.seproj` (TOML versionné) |
| `pak` | `crates/build/src/pak.rs` | `write_pak`, `mount_pak`, `PakReport`, `MountedPak` (`assets_dir`, `start_scene`), `list_files`, `hash_file`, `PAK_EXTENSION`, `PAK_PROJECT_FILE`, `PAK_ASSETS_DIR` | Archive `.sepak` déterministe ; extraction unique dans le cache (empreinte FNV-1a), purge des anciennes versions |
| `dist` | `crates/build/src/dist.rs` | `build`, `BuildOptions`, `BuildReport` (`summary`), `default_workspace`, `DIST_PAK_NAME`, `RUNTIME_PACKAGE` | `game/` (exe + `data.sepak` + `steam_api64.dll`), `steam/` (VDF + `upload.ps1`), `build_report.txt` ; ne vide jamais un dossier qu'il n'a pas créé |
| `mods` | `crates/build/src/mods.rs` | `ModsSettings` (`set`, `list`, `is_patchable`, `is_replaceable`, `is_component_moddable`, `is_hook_open`, `validate`), `ModdableKind`, `matches_pattern`, `matches_any`, `export_modkit`, `ModKitReport`, `ModKitManifest`, `engine_version`, `MODKIT_DIR`, `MODKIT_FILE` | Phase 86 : section `[mods]` du `.seproj` (désactivée par défaut ; motifs `*`, `**`, dossier), kit de mod `game/modkit/` (données et assets ouverts, `schemas/components.json`, `hooks.md`, `README.md`) ; `ProjectFile::game_id` ; `BuildReport.modkit` ; avec des assets remplaçables, le pipeline n'en fait ni atlas ni KTX2 |
| `error` | `crates/build/src/error.rs` | `BuildError` | Erreurs lisibles (« scène de départ introuvable … ; scènes disponibles : … ») |
| `main` | `crates/build/src/main.rs` | binaire `sebuild` | `cargo run -p se_build --bin sebuild -- demo.seproj [--out D] [--steam] [--target T] [--runtime F]` |

Tests : `crates/build/tests/pak_dist.rs` (aller-retour build → montage, déterminisme, purge du cache, erreurs).
Phase 60 : `ProjectFile.pipeline` = `PipelineSettings` (`[pipeline]` : `keep`, `strip_unused`, `atlas`, `textures` = `auto|bc7|png`, `minify_json`) ; `BuildOptions.optimize` (`sebuild --no-optimize` pour l'ancien comportement) ; `write_pak_with` + `PakCompression` (`Deflate`, `Zstd`) ; `BuildReport.pipeline`. Exemple chiffré : `cargo run -p se_build --example pipeline_report -- dossier` (`report.json`, `atlas.png`, BC7 avant/après).

### assetpipe (`se_assetpipe`, phase 60)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/assetpipe/src/lib.rs` | `encode_png`, ré-exports | Point d'entrée |
| `refs` | `crates/assetpipe/src/refs.rs` | `analyze`, `UsageReport` (`summary`, `only_sprite_data`), `UnusedAsset`, `UnusedReason`, `Reference`, `RefKind`, `list_files`, `ENGINE_FILES`, `EDITOR_SOURCES` | Graphe des références (scènes, prefabs, JSON, TOML, chaînes Luau) depuis des racines ; assets inutilisés avec raison, références cassées |
| `atlas` | `crates/assetpipe/src/atlas.rs` | `pack`, `build_atlas`, `build_atlas_from_files`, `atlas_png`, `rewrite_sprites`, `Atlas`, `AtlasTable` | Rangement en étagères maison, marge anti-fuite, réécriture `Sprite.image` + `region` |
| `textures` | `crates/assetpipe/src/textures.rs` | `TextureMode` (`Auto`, `Bc7`, `Png`), `rgba_to_ktx2`, `compress_file`, `should_compress`, `png_size`, `ktx2_path`, `CompressedTexture` | PNG → KTX2 BC7 + zstd (pas pour le pixel art `nearest` en mode `auto`) |
| `import` | `crates/assetpipe/src/import.rs` | `import_file`, `import_psd`, `import_aseprite_files`, `convert_fbx`, `find_blender`, `BlenderRunner`, `SourceKind`, `ImportedFile` | PSD → PNG (aplati ou calque par calque), Aseprite → PNG + `.seanim` (via `se_pixel`), FBX → `.glb` par Blender (`SE_BLENDER`, `blender` du PATH ou module `bpy`) |
| `optimize` | `crates/assetpipe/src/optimize.rs` | `optimize`, `PipelineOptions` (`for_scene`), `PipelineReport` (`summary`, `reduction_percent`), `AtlasInfo` | Applique le tout à une copie des assets avant l'archive |
| `error` | `crates/assetpipe/src/error.rs` | `PipeError` | « Blender introuvable ; installer … » |

Codec KTX2 / BC7 : `crates/render/src/ktx2.rs` (`encode_bc7`, `decode_bc7`, `encode_bc7_block`, `decode_bc7_block`, `write_ktx2`, `read_ktx2`, `Ktx2Texture`, `TextureFormat`) ; `ImageData::from_file` lit les `.ktx2` (`from_ktx2_bytes`, `bc7_blocks`, `to_png`), envoi BC7 direct au GPU si `TEXTURE_COMPRESSION_BC`, sinon décodage RGBA.
Outils MCP (`crates/mcp/src/assetpipe.rs`, groupes « assets » et « prefabs ») : `find_unused_assets`, `asset_report`, `build_atlas`, `compress_textures`, `import_asset`, `prefab_create`, `prefab_variant`, `prefab_instantiate` (écritures par `Command::WriteFile`, instanciation par `Command::Batch`, tout annulable ; `confirm` avant écrasement).
Tests : unitaires du crate, `crates/mcp/tests/assetpipe_tools.rs` (l'IA pilote tout le pipeline par MCP), **validation** `crates/client/tests/asset_pipeline.rs` (data.sepak du jeu de démo 721 712 → 70 588 octets, −90 %, et le jeu optimisé se lance seul avec ses 1000 entités).

### platform (`se_platform`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/platform/src/lib.rs` | `Platform` (`init`, `is_steam`, `status`, `local_dir`, `run_callbacks`, `overlay_enabled`, `unlock_achievement`, `unlocked_achievements`, `read_settings`, `write_settings`), `PlatformConfig`, `Startup`, `PlatformError` | Même API avec ou sans Steam ; repli local si Steam absent |
| `paths` | `crates/platform/src/paths.rs` | `user_data_dir`, `cache_dir` | `%LOCALAPPDATA%/SimpleEngine/<jeu>` (Windows), `~/.local/share/simpleengine/<jeu>` (Linux) |

### lobby (`se_lobby`, phase 37)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `account` | `crates/lobby/src/account.rs` | `AccountId` (`new`, `parse`, `provider`, `local_id`, `session_key`), `AccountProof` (`dev`), `Account`, `IdentityProvider`, `DevProvider`, `Accounts` (`with`, `add`, `names`, `verify`), `Authenticator` (`start`, `submit`, `poll`), `AuthOutcome` | Identifiant stable `fournisseur:id` ; vérification des preuves sur un fil dédié (jamais dans le tick) |
| `discord` | `crates/lobby/src/discord.rs` | `DiscordOAuth` (`authorize_url`, `exchange_code`, `fetch_user`), `DiscordProvider`, `DiscordTokens`, `DiscordUser` | OAuth2 Discord via `HttpClient` injectable |
| `steam` | `crates/lobby/src/steam.rs` | `STEAM_TEST_APP_ID` (480), `SteamWebApiProvider`, `ticket_to_hex`, `ticket_from_hex`, `parse_steam_id` ; feature `steam` : `SteamworksProvider`, `client_proof` | Ticket de session Steam (API Web ou SDK) |
| `master` | `crates/lobby/src/master.rs` | `ServerInfo`, `ServerEntry`, `ServerFilter` (`matches`, `to_query`, `from_query`), `ServerRegistry` (`heartbeat`, `expire`, `list`), `ServerList`, `MasterServer` (`start`, `url`, `stop`), `MasterClient` (`heartbeat`, `unregister`, `list`), `Registrar` (`start`, `update`, `status`), `RegisterStatus`, `DEFAULT_TTL` | Serveur maître axum : `POST /v1/heartbeat`, `POST /v1/unregister`, `GET /v1/servers?name=&game=&min_players=&max_players=&free_slots=&not_empty=&tags=&protocol_version=&password=&region=&limit=` ; expiration sans battement |
| `favorites` | `crates/lobby/src/favorites.rs` | `Favorites` (`default_path`, `load`, `save`, `add`, `remove`, `contains`, `servers`), `Favorite`, `FAVORITES_FILE` | `favorites.json` (versionné) dans `se_platform::user_data_dir` |
| `whitelist` | `crates/lobby/src/whitelist.rs` | `Whitelist` (`load`, `save`, `add`, `remove`, `check`), `WhitelistCheck`, `WHITELIST_VERSION` | Liste blanche TOML versionnée |
| `queue` | `crates/lobby/src/queue.rs` | `JoinQueue` (`push`, `pop`, `remove`, `position`, `iter`, `take_ticket`), `QueueEntry` | File ordonnée : prioritaires d'abord, puis numéro d'arrivée |
| `relay` | `crates/lobby/src/relay.rs` | `TransportKind` (`udp`, `steam_relay`, `both`), `relay_addr`, `steam_id_of`, `require_steam` ; feature `steam` : `SdrServerSocket`, `SdrClientSocket` | Steam Datagram Relay comme socket `renet2_netcode` |
| `config` | `crates/lobby/src/config.rs` | `LobbyConfig` (section `[lobby]` du `.seserver` : `queue_size`, `accounts`, `whitelist`, `priority`, `password`, `master`, `heartbeat_secs`, `tags`, `region`, `game`, `transport`), `build_accounts`, `KNOWN_PROVIDERS` | Variables `SE_STEAM_WEB_API_KEY`, `SE_STEAM_APP_ID`, `SE_DEV_ACCOUNT_SECRET` |
| `http` | `crates/lobby/src/http.rs` | `HttpClient`, `HttpResponse`, `UreqHttp`, `redact`, `url_encode`, `url_decode` | HTTP injectable (faux client dans les tests) |
| `bin/semaster` | `crates/lobby/src/bin/semaster.rs` | — | `cargo run -p se_lobby --bin semaster -- --bind 0.0.0.0:7800 --ttl 30` |

Tests : `crates/lobby/tests/master.rs` (filtres, expiration, vrai HTTP + `Registrar`), `crates/lobby/tests/accounts.rs` (Discord OAuth2 et Steam API Web simulés, `Authenticator`).
### deploy (`se_deploy`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `target` | `crates/deploy/src/target.rs` | `DeployTarget` (`local_docker`, `from_toml`, `load`, `to_toml`, `game_port`, `probe_host`), `TargetKind` (`Docker`, `Ssh`), `DockerSettings`, `SshSettings`, `list_targets`, `DEPLOY_TARGET_VERSION`, `DEPLOY_TARGET_EXTENSION` | Fichier `.sedeploy` (TOML versionné, sans secret) |
| `job` | `crates/deploy/src/job.rs` | `plan`, `DeployJob` (`start`, `status`, `running`), `DeployStatus` (`summary`), `DeployPhase`, `StepState`, `StepStatus`, `CommandSpec`, `run_command` | Déploiement en arrière-plan : étapes, journal, durée ; simulation (`dry_run`) |
| `probe` | `crates/deploy/src/probe.rs` | `probe_server`, `resolve`, `ProbeReport` | Vrai handshake UDP `se_net` = « en ligne » |
| `schedule` | `crates/deploy/src/schedule.rs` | `RestartSchedule`, `RestartTracker` (`poll`, `next`), `DailyTime`, `DueRestart`, `parse_utc_offset` | Redémarrages planifiés (logique pure, heure injectée) |
| `backup` | `crates/deploy/src/backup.rs` | `run_backup`, `run_backup_at`, `create_archive`, `list_backups`, `BackupOptions`, `BackupReport`, `BackupEntry`, `DatabaseDump`, `DEFAULT_KEEP` | Archive zip + `pg_dump` facultatif, copie locale, envoi S3, rétention |
| `s3` / `sigv4` | `crates/deploy/src/s3.rs`, `sigv4.rs` | `S3Config` (`from_env`, `from_lookup`), `S3Client` (`ensure_bucket`, `put_object`, `get_object`, `delete_object`, `list_objects`), `S3Object`, `Signer`, `hmac_sha256` | Client S3 minimal signé AWS SigV4 (`sha2` + `ureq`, aucune dépendance ajoutée) |
| `clock` | `crates/deploy/src/clock.rs` | `now_unix`, `Civil` | Date UTC sans dépendance |

Outils MCP (`crates/mcp/src/deploy.rs`) : `set_deploy_target` (`run`, `confirm` pour écraser), `deploy_server` (`run`), `deploy_status` (`read`), `backup_now` (`run`), `list_backups` (`read`). Éditeur : bouton « Déployer » + fenêtre `crates/editor/src/panels/deploy.rs` (`DeployWindow`), `EditorState::deploy` / `deploy_status`.

Tests : `crates/deploy/tests/s3_backup.rs` (faux S3 ; vrai service si `SE_TEST_S3_*`), validation `crates/editor/tests/deploy_docker.rs` (ignoré sans Docker : `./scripts/test-deploy-local.sh`).
### admin (`se_admin`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `config` | `crates/admin/src/config.rs` | `AdminConfig` (`from_toml`, `load_or_default`, `role`, `role_names`, `authenticate`, `allows`), `AdminUser`, `WebSettings`, `DiscordSettings`, `hash_token`, `ADMIN_CONFIG_VERSION` | Fichier `admin.toml` (jetons stockés en SHA-256) |
| `roles` | `crates/admin/src/roles.rs` | `Role` (`builtin`, `allows`), `AdminPermission` (`ALL`, `name`) | owner / admin / moderator / support + rôles ajoutés |
| `sanctions` | `crates/admin/src/sanctions.rs` | `Sanctions` (`open`, `in_memory`, `add`, `remove`, `expire`, `ban_of`, `mute_of`, `active`), `Sanction` (`active`, `message`), `SanctionKind`, `human_duration`, `SANCTIONS_VERSION` | Bans / mutes par nom et jeton, `sanctions.json` |
| `history` | `crates/admin/src/history.rs` | `PlayerHistory` (`record`, `at_or_before`, `snapshots`, `players`, `forget`), `Snapshot`, `Components` | États passés des joueurs pour le rollback |
| `alerts` | `crates/admin/src/alerts.rs` | `AlertSink` (`local`, `with_webhook`, `from_env`, `raise`, `recent`, `has_webhook`, `cooldown`), `Alert`, `AlertLevel`, `discord_payload` | Webhook Discord sur un fil à part, limite par règle |
| `prometheus` | `crates/admin/src/prometheus.rs` | `Metric` (`gauge`, `counter`, `label`), `MetricKind`, `render_metrics` | Format texte Prometheus |
| `web` | `crates/admin/src/web.rs` + `console.html` | `AdminWeb` (`start`, `addr`, `url`, `stop`, champ `requests`), `WebRequest`, `STATE_TOOL`, `METRICS_TOOL` | Console web 127.0.0.1 : `/`, `/api/state`, `/api/call`, `/metrics` ; rôles vérifiés |
| `command` | `crates/admin/src/command.rs` | `AdminCommand` (`parse`), `parse_duration`, `COMMAND_HELP` | `/kick`, `/ban`, `/unban`, `/mute`, `/unmute`, `/rollback`, `/announce` |
| `tools` | `crates/admin/src/tools.rs` | `admin_tool_defs`, `is_admin_tool`, `permission_of` | Outils MCP `admin_find_player`, `admin_kick`, `admin_ban`, `admin_unban`, `admin_mute`, `admin_unmute`, `admin_rollback`, `admin_player_history`, `admin_announce`, `admin_sanctions`, `admin_alerts` |

| `guard` | `crates/admin/src/guard.rs` | `CheatGuard` (`observe_motion`, `observe_data`, `observe_inputs`, `observe_malformed`, `observe_admin_failure`, `report`, `reset_motion`, `detections`, `forget`), `CheatKind` (12 types), `GuardSettings` (`[anticheat]`), `Detection`, `Verdict`, `path_value` | Phase 41 : anti-triche (vitesse, téléportation, hors du monde, or, objets, stats, actions, rafales, paquets falsifiés, spam, chat toxique, jetons faux), ban auto après N avertissements |
| `moderation` | `crates/admin/src/moderation.rs` | `ChatModerator` (`check`, `classify`, `queue`, `decide`, `history`, `history_all`, `report`, `reports`, `resolve_report`, `export`, `forget`), `ChatVerdict`, `ChatRecord`, `Report`, `ModerationSettings` (`[moderation]`), `normalize` | Phase 41 : limite de messages, filtre (leet, accents), file d'examen pour l'IA, signalements, export/effacement RGPD |

Outils MCP phase 41 (`crates/admin/src/tools.rs`, exécutés par `crates/server/src/admin.rs`) : `anticheat_reports`, `moderation_queue`, `moderation_decide`, `list_reports`, `resolve_report`, `gdpr_export_player`, `gdpr_delete_player` (`confirm`). `Sanctions::of_player`, `pseudonymize` ; `PlayerStore::delete`, `BatchSaver::delete`, `Persistence::delete`. Test de validation : `crates/server/tests/anticheat.rs` (12 types de triche simulés, tous détectés ; ban auto ; modération IA ; RGPD ; serveur sécurisé refuse un client sans jeton).
### collab (`se_collab`) — phase 58

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/collab/src/lib.rs` | `CollabError`, `shareable` | Édition à plusieurs ; `WriteFile` non partagé (fichiers locaux) |
| `wire` | `crates/collab/src/wire.rs` | `PROTOCOL_VERSION`, `PeerKind` (`Human`, `Ai`), `PeerInfo`, `Msg` | Protocole TCP, une ligne JSON par message (Hello / Welcome / Refused / Commands / Apply / Resync / Presence / Roster) ; jeton + version |
| `session` | `crates/collab/src/session.rs` | `CollabSession` (`host`, `join`, `addr`, `is_host`, `peer_id`, `connected`, `peers`, `set_selected`, `before_local`, `after_local`, `pump`), `CollabEvent`, `DEFAULT_COLLAB_PORT` (7979), `ID_RANGE` | L'hôte ordonne : chaque éditeur applique ses commandes tout de suite et les envoie, l'hôte les applique et les relaie dans l'ordre ; plage d'IDs par éditeur (n × 2^40) ; refus de l'hôte → scène renvoyée (Resync) |

Test de validation : `crates/collab/tests/two_editors.rs`.

### vcs (`se_vcs`)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/vcs/src/lib.rs` | `Repo` (`open`, `init`, `root`, `branch`, `status`, `diff`, `log`, `commit`), `RepoStatus`, `FileStatus`, `FileState` (`label`), `CommitInfo`, `VcsError` | Git par le binaire `git` (aucune dépendance) ; auteur par défaut « SimpleEngine » si aucun n'est configuré ; erreurs lisibles (« git introuvable dans le PATH », « pas un dépôt git : … ») |

### mcp — build (phase 16)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `build` | `crates/mcp/src/build.rs` | `BuildJobs` (ressource du monde), `start_build`, `last_build`, `build_running` | Outils `build_game` (permission `run`, build en arrière-plan, `confirm` pour remplacer) et `build_status` (`read`) ; bouton « Build » de l'éditeur (`EditorState::build`, `build_running`, fin annoncée dans la console) |

### debug (`se_debug`, phase 63)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/debug/src/lib.rs` | ré-exports ci-dessous, `DebugError` | Point d'entrée ; feature `tracy` |
| `profiler` | `crates/debug/src/profiler.rs` | `Profiler` (`with_capacity`, `start`, `stop`, `is_recording`, `begin_frame`, `end_frame`, `open_scope`, `close_scope`, `record_gpu`, `set_gpu_supported`, `gpu_supported`, `gpu_history`, `last_gpu_ms`, `frames`, `frame_count`, `samples`, `stats`, `summary`, `chrome_trace`), `ProfilerHandle` (ressource ECS clonable : `lock`, `scope` → `Scope`, `begin_frame`…), `FrameProfile`, `ScopeSample`, `ScopeStats`, `DEFAULT_FRAME_CAPACITY` (600) | Portées imbriquées par image, anneau, export Chrome trace (Perfetto). Branché dans l'éditeur (`mcp`, `logique`, `rendu`, `interface` + GPU), le client fenêtré (`mcp`, `logique`, `rendu` + GPU) et le serveur (un tick = une image : `entrées`, `logique`, `réplication`) |
| `tracy` | `crates/debug/src/tracy.rs` | `init` | Feature `tracy` : chaque portée devient un `tracing::span` envoyé à Tracy (`tracing-tracy`) |
| `crash` | `crates/debug/src/crash.rs` | `install`, `note`, `set_scene`, `default_dir`, `installed_dir`, `report_from_panic`, `build_report`, `write_report`, `write_report_to`, `read_crash`, `list_crashes`, `CrashReport`, `CrashSummary`, `CRASH_VERSION`, `CRASH_EXTENSION`, `RECENT_LOG_LINES` | Crochet de panique → `.secrash` (version, OS, fil, message, fichier:ligne, pile, 50 derniers logs, scène). Installé par `client`, `server`, `editor` (`<dossier utilisateur>/<app>/crashes`) ; la console de l'éditeur alimente `note` |
| `golden` | `crates/debug/src/golden.rs` | `compare_images`, `compare_png`, `check_file`, `encode_png`, `decode_png`, `GoldenTolerance` (`channel` 8, `max_ratio` 0,02 %), `GoldenResult` (`summary`, `diff_png`, `bounds`) | Comparaison pixel à pixel + image de diff (référence grisée, différences en rouge) |
| `perf` | `crates/debug/src/perf.rs` | `PerfBaseline` (`from_samples`, `load`, `save`), `PerfMetric`, `PerfReport` (`compare`, `summary`), `PerfComparison`, `PERF_VERSION`, `PERF_EXTENSION`, `MIN_ABSOLUTE_MS`, `DEFAULT_THRESHOLD_PCT` (15) | Références `.seperf` ; régression = moyenne + seuil % et ≥ 0,05 ms |

Tests : `crates/debug/tests/crash_report.rs` (panique simulée → rapport lisible), tests unitaires (golden, perf, trace Chrome valide), `crates/render/tests/offscreen.rs` (`gpu_frame_time_is_measured_when_supported`), `crates/mcp/tests/debug_tools.rs`, `crates/client/tests/golden_render.rs`.
### character (`se_character`) — phase 32

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/character/src/lib.rs` | `register_character_components` (« Character », « LipSync », « Cloth »), `install_character` (+ système `advance_lipsync`), `CharacterPreviewer`, `PreviewFn` (aperçu GPU fourni par le client, ressource non-`Send`) | Point d'entrée |
| `catalog` | `crates/character/src/catalog.rs` | `Catalog` (`load`, `from_json`, `part`, `parts_in`, `ids_in`), `PartInfo` (`model_path`, champ `fit` : morphs ajoutés aux vêtements selon le corps), `SLOTS`, `REQUIRED_SLOTS`, `CATALOG_DIR`, `CATALOG_VERSION` | Pièces `.glb` sur l'armature commune de `personnage.glb` |
| `character` | `crates/character/src/character.rs` | `Character` (composant + `.secharacter` : `random`, `validate`, `patched`, `available_morphs`, `draw_parts`, `from_file`, `to_pretty_json`), `Proportions`, `PartDraw`, `Rng`, `parse_hex`, `color_key`, `COLOR_KEYS`, `MOUTH_MORPHS`, `PROPORTION_RANGE`, `CHARACTER_VERSION`, `CHARACTER_EXTENSION` | Description modulaire, tirage déterministe, fusion partielle validée (erreurs avec les choix possibles) |
| `lipsync` | `crates/character/src/lipsync.rs` | `LipSync` (`from_text`, `from_amplitude`, `weights_at`, `current_weights`, `duration`, `finished`), `Viseme`, `VisemeKey`, `phonemes_fr`, `advance_lipsync` | Visèmes depuis un texte français (règles) ou l'enveloppe d'un son |
| `cloth` | `crates/character/src/cloth.rs` | `Cloth` (`new`, `validate`), `CLOTH_SOLVERS` | Réglage d'un vêtement simulé (données ECS, simulation côté client) |

Tests : `crates/character/tests/catalog.rs`.

### cloth (`se_cloth`) — phase 32

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `mesh` | `crates/cloth/src/mesh.rs` | `ClothModel` (`new`, `square`, `masses`, `stretch_diagonal`, `normals`, `vertex_count`), `Csr` | Soudure des sommets, arêtes, charnières, listes d'adjacence (remplacent les atomiques flottantes) |
| `energy` | `crates/cloth/src/energy.rs` | `energy`, `gradient`, `stretching`, `bending`, `contact_potential`, `EnergyInput` | Énergie d'Euler implicite (formules NeDO) en f64 |
| `nedo` | `crates/cloth/src/nedo.rs` | `NedoWeights` (`from_file`, `from_bytes`, `offset`), `NedoHistory`, `NedoOutput`, `forward_cpu`, `erf`, `TENSORS`, `WIDTH` | Poids `.senedo` et inférence de référence |
| `cpu` | `crates/cloth/src/cpu.rs` | `CpuCloth` (`new`, `step`, `positions`, `set_positions`, `uses_nedo`) | Solveur de référence |
| `gpu` | `crates/cloth/src/gpu.rs`, `cloth.wgsl` | `GpuCloth` (`new`, `step`, `positions`, `set_positions`, `set_iterations`, `uses_nedo`) | Même solveur en WGSL (4 tampons de stockage), écrit dans le tampon de sommets du rendu |
| `capsule`, `params`, `error` | `crates/cloth/src/*.rs` | `Capsule` (`closest`, `distance`, `push_out`), `MAX_CAPSULES`, `ClothParams`, `SolverKind`, `ClothError` | Corps, paramètres (défauts = NeDO), erreurs |

Tests : `crates/cloth/tests/solver.rs` (CPU = PyTorch < 1e-4 sur `tests/data/nedo_reference.json`, WGSL = CPU < 1e-4 sur un carré, tissu qui ne traverse pas une capsule). Outils hors moteur : `tools/nedo/convert.py` (`.pt` → `.senedo`), `tools/nedo/reference.py`. Poids : `assets/nedo/nedo-2026-12-05.senedo` (Apache 2.0).

### Phase 32 dans les autres crates

| Crate | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `se_render` | `three/model.rs`, `three/renderer.rs`, `pbr.wgsl`, `offscreen.rs`, `window.rs` | `MorphTarget`, `MeshData::morph_targets`, `ModelData::morph_names`, `ModelInstance::morph_weights`, `Frame3d::morph_weights`, `MAX_MORPH_TARGETS`, `Renderer3d::morph_names` / `mesh_vertex_buffer` / `update_mesh_vertices` / `set_model_bounds`, `OffscreenRenderer::gpu_and_3d`, `WindowRenderer::gpu_and_3d` | Blend shapes glTF sur GPU (poids par instance), maillages écrits par un calcul GPU |
| `se_audio` | `crates/audio/src/info.rs` | `sound_envelope` | Enveloppe d'amplitude (lip sync) |
| `client` | `crates/client/src/character_view.rs` | `push_character`, `resolve_characters`, `CharacterSlot`, `CharacterRenderer` (`render`), `portrait_camera`, `install_preview` | Personnages dans `collect_3d` : une palette d'os partagée par toutes les pièces, poids de blend shapes (morphs + bouche) |
| `client` | `crates/client/src/cloth_view.rs` | `ClothSystem` (`new`, `simulate`, `tick`, `inspect`, `uses_nedo`), `NEDO_WEIGHTS` | Composant `Cloth` → `GpuCloth` (épingles skinnées, capsules sur les os) ; ressource non-`Send`, utilisée par `Scene3d::simulate_cloth` |
| `client` | `crates/client/src/creator.rs` | `CharacterCreator` (`new`, `apply`, `frame_input`, `update`, `render`, `sprites`, `render_preview`, `character`, `focus`, `focused_label`, `status`, `wants_quit`), `CreatorAction`, `CreatorTextures` | Créateur en jeu (`se_ui`), chaque choix est une `Command` |
| `client` | `crates/client/examples/character_creator.rs` | — | `cargo run -p client --example character_creator [-- --seed N --mcp \| --screenshot f.png --actions down,right]` |

Tests phase 32 : `crates/client/tests/characters_mcp.rs` (**validation** : 50 personnages par le vrai serveur MCP HTTP, sauvegardés, relus, planche PNG), `crates/client/tests/character_creator.rs` (créateur sans fenêtre, blend shapes GPU), `crates/client/tests/character_cloth.rs` (cape NeDO sur un personnage qui marche). `SE_SHOT_DIR=d` écrit les captures.
### chat (`se_chat`) — phase 36

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `command` | `crates/chat/src/command.rs` | `parse_line`, `ChatLine`, `COMMANDS` | Ligne tapée → message (`/me`, `/do`, `/g`, `/guild`, `/w`, `/lang`, `/radio`, `/call`, `/hangup`, `/vc`, `/help`) ; commande inconnue → liste des commandes |
| `hub` | `crates/chat/src/hub.rs` | `ChatHub` (`new`, `config`, `filter`, `set_filter`, `stats`, `members`, `sync_members`, `set_guild`, `set_language`, `find`, `submit`, `system`, `announce`, `drain_outbox`, `drain_voice_actions`, `history`, `pending_translations`, `submit_translation`, `run_translator`), `ChatMember`, `Outgoing`, `ChatStats`, `VoiceAction` | Serveur : proximité (grille AOI), global, guilde, privé, filtre, limitation de débit (seau à jetons), historique, file de traduction par langue de destinataire, actions vocales pour `se_voice` |
| `message` | `crates/chat/src/message.rs` | `ChatMessage` (`display`, `bubble_text`, `to_json`, `from_json`), `ChatChannel` (`parse`, `label`), `ChatKind` | Message envoyé aux clients en JSON |
| `bubbles` | `crates/chat/src/bubbles.rs` | `BubbleBoard` (`new`, `push`, `active`), `Bubble` | Bulles liées à une entité (côté client, fondu final) |
| `translate` | `crates/chat/src/translate.rs` | `Translator` (trait), `GlossaryTranslator` (`add`), `TranslationJob` | Traduction IA : la file est vidée par MCP (`chat_pending_translations` → `chat_submit_translation`) ou par un `Translator` branché |
| `config` | `crates/chat/src/config.rs` | `ChatConfig` (`from_toml`), `ChatFilter` (`new`, `load`, `from_json`, `to_json`, `apply`), `CHAT_CONFIG_VERSION`, `CHAT_FILTER_VERSION` | `chat.toml`, `chat_filter.json` |
| `error` | `crates/chat/src/error.rs` | `ChatError` | Erreurs lisibles (« joueur 42 introuvable, joueurs : … ») |

Tests : `crates/chat/tests/chat.rs` (commandes, canaux, /me /do et bulles, filtre versionné, débit, file de traduction, commandes vocales).

### voice (`se_voice`) — phase 36

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `codec` | `crates/voice/src/codec.rs` | `VoiceCodec` (trait), `AdpcmCodec` (`encode_frame`, `decode_frame`), `SAMPLE_RATE` (8000), `FRAME_MS` (20), `FRAME_SAMPLES` (160), `ENCODED_FRAME_BYTES`, `rms` | IMA ADPCM 4 bits, trames indépendantes (32 kbit/s) |
| `frame` | `crates/voice/src/frame.rs` | `UpFrame`, `DownFrame` (`encode`, `decode`, `gain_f32`, `encoded_len`), `VoiceMode` (`Proximity`, `Radio`, `Phone`, `Channel`), `FLAG_RADIO`, `FLAG_CHANNEL`, `UP_HEADER_BYTES`, `DOWN_HEADER_BYTES`, `gain_to_u8` | Trames montantes / descendantes (gain calculé par le serveur sur 8 bits) |
| `router` | `crates/voice/src/router.rs` | `VoiceRouter` (`new`, `config`, `set_config`, `stats`, `member`, `member_mut`, `remove`, `retain`, `set_radio`, `set_channel`, `call`, `hang_up`, `route`), `VoiceMember`, `VoiceStats` | Serveur : proximité via grille, gain selon la distance, radio par fréquence (pleine voix), téléphone 1 à 1, canaux nommés, limite de voix par auditeur (les plus fortes), coût et débit mesurés |
| `mixer` | `crates/voice/src/mixer.rs` | `VoiceMixer` (`new`, `push_bytes`, `push`, `frames`, `heard`, `buffered`, `mix`), `HeardVoice`, `MAX_QUEUE_MS` | Client : décodage, gain, effet radio / téléphone, somme + limiteur doux |
| `config` | `crates/voice/src/config.rs` | `VoiceConfig` (`load`, `from_toml`, `validate`, `gain_at`), `Attenuation` (`parse`), `VOICE_CONFIG_VERSION` | `voice.toml` |
| `synth` | `crates/voice/src/synth.rs` | `tone`, `tone_frame`, `bot_pitch` | Voix synthétiques des bots et des tests |
| `lib` | `crates/voice/src/lib.rs` | `parse_frequency` | « 101.5 » → 101 500 kHz |

**Validation phase 36** : `cargo test --release -p se_voice --test hundred_bots -- --nocapture` (100 bots parlent ensemble : niveau mixé décroissant avec la distance, nul au-delà du rayon, radio à pleine voix à 5 km ; 1000 participants dont 100 orateurs : coût du routage par tick et débit par auditeur). Capture : `cargo run --release -p se_voice --example voice_map -- sortie.png` (carte de chaleur des 100 bots + courbe niveau / distance).
### gameplay (`se_gameplay`) — bloc M (phases 48+)

Installé par le client, le serveur et l'éditeur (`se_gameplay::install(&mut engine, GameplayConfig::new(<ressources>))`, avant l'hôte de scripts). Chaque action est un `ServiceDef` : fonction Luau `espace.fonction({…})` **et** outil MCP `espace_fonction` (même schéma ; permission `read`, `scenes` pour l'état, `scripts` pour les données). Côté MCP, l'action devient une `Command::Batch` (annulable, journal IA).

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `lib` | `crates/gameplay/src/lib.rs` | `install`, `GameplayConfig`, `GameplayRegistry`, `register_gameplay_components` | Composants, définitions, systèmes, services Luau |
| `tx` | `crates/gameplay/src/tx.rs` | `Tx` (`get`, `require`, `set`, `remove`, `create`, `delete`, `ids_with`, `singleton`, `emit`, `write_file`, `finish`), `Pending` (`apply`, `into_command`), `GameComponent`, `Staged`, `staged`, `find_entity`, `EntityIndex`, `publish` | Transaction tout ou rien : lectures qui voient les écritures en attente ; application typée directe ou commande annulable |
| `service` | `crates/gameplay/src/service.rs` | `ServiceDef`, `ServiceKind`, `Param`, `req`, `opt`, `Args`, macro `service!`, `services`, `find_service`, `call_direct`, `run_direct`, `run_for_command`, `install_script_services` | Une action = une fonction Luau = un outil MCP |
| `data` | `crates/gameplay/src/data.rs` | `GameData` (`item`, `recipe`, `max_stack`, `merge`, `load_file`, `load_all`), `DataFile`, `ItemDef`, `RecipeDef`, `ShopDef`, `DATA_VERSION`, `is_valid_id`, `safe_data_path` | Définitions JSON `<ressource>/data/*.json` (sections `items`, `recipes`, `shops`) |
| `inventory` | `crates/gameplay/src/inventory.rs` | `Inventory` (`count`, `room_for`, `add`, `remove`, `add_all`, `remove_all`, `totals`, `weight`), `ItemStack`, `give`, `take`, `transfer` | Services `inventory.open/get/count/has/give/take/transfer/move` |
| `economy` | `crates/gameplay/src/economy.rs` | `Wallet`, `Shop`, `ShopEntry` (`unit_price`), `EconomyLedger`, `exchange`, `add_coins`, `note_created`, `note_destroyed`, `audit`, `AuditReport`, `holders`, `Holder` | Services `wallet.get/grant/burn/pay`, `trade.exchange`, `shop.open/get/buy/sell`, `economy.audit` ; prix dynamiques (×0,5 à ×2 selon le stock) ; audit « présent = créé − détruit » |
| `craft` | `crates/gameplay/src/craft.rs` | `Crafting`, `CraftJob`, `CraftingStation`, `craft_system`, `craftable`, `STATION_RANGE` | Services `craft.recipes/start/queue/cancel` ; recettes longues en file, postes à 3 m |
| `data_services` | `crates/gameplay/src/data_services.rs` | — | Services `data.load/sources/items/shops/define_item/define_recipe/define_quest/define_dialogue/define_skill/define_job`, `events.since/emit` |
| `quests` | `crates/gameplay/src/quests.rs` | `QuestDef`, `ObjectiveDef`, `ObjectiveKind` (`collect`, `craft`, `kill`, `talk`, `event`, `flag`), `Reward`, `XpReward`, `QuestLog`, `ActiveQuest`, `accept_quest`, `complete_quest`, `check_available`, `quest_system`, `QuestCursor` | Phase 49 : prérequis, embranchements exclusifs (`excludes`), progression par évènements et inventaire, quêtes à rendre (`turn_in`) ; services `quest.list/status/accept/abandon/turn_in/progress/set_flag` |
| `dialogue` | `crates/gameplay/src/dialogue.rs` | `DialogueDef` (`validate`), `NodeDef`, `ChoiceDef`, `Condition`, `Action`, `DialogueState`, `dialogue_view` | Phase 49 : dialogues à choix conditionnels avec actions ; services `dialogue.list/start/view/choose/end` |
| `progression` | `crates/gameplay/src/progression.rs` | `SkillDef` (`level_for`), `Skills`, `SkillProgress`, `SkillReq`, `add_xp`, `check_skill`, `JobDef`, `Job`, `join_job`, `job_system` | Phase 49 : compétences (XP, niveaux ; recettes `skill` + `xp`) et métiers (salaire créé, XP par paie) ; services `skill.list/get/add_xp`, `job.list/join/leave/get` |
| `survival` | `crates/gameplay/src/survival.rs` | `Vitals`, `DayCycle` (`hour`, `is_night`), `ResourceNode`, `Crop`, `Creature`, `CreatureSpawner`, `ConsumableDef`, `ResourceNodeDef`, `CropDef`, `CreatureDef`, `survival_system`, `REACH` | Phase 50 : faim, soif, santé, endurance, mort ; cycle jour/nuit ; ressources qui repoussent (outil requis éventuel) ; cultures (arrosage) ; créatures et terriers ; sections de données `consumables`, `nodes`, `crops`, `creatures` ; services `survival.spawn_player/status/time/set_time/eat/gather/plant/water/harvest/attack/place/revive` |
| `rp` | `crates/gameplay/src/rp.rs` | `Estate`, `Phone`, `PhoneMessage`, `Dispatch`, `EmergencyCall`, `CriminalRecord`, `rp_system`, `POLICE_JOB`, `MEDIC_JOB` | Phase 51 : biens immobiliers à acheter/revendre avec clés et verrou (distincts des parcelles `Property` de se_building), téléphone (SMS, appels d'urgence), centrale, police (amendes, prison, perquisition), médecins (réanimation facturée) ; services `estate.create/get/list/buy/sell/lock/give_key/enter`, `phone.give/get/sms/emergency`, `dispatch.list/accept/close`, `police.fine/arrest/release/record`, `medic.revive/heal` |
| `life` | `crates/gameplay/src/life.rs` | `Needs` (`lowest`), `Mood`, `ActiveMoodlet`, `Relationships`, `Relation`, `LifeActivity`, `LifeObject`, `Autonomy`, `LifeRng`, `ActivityDef`, `InteractionDef`, `MoodletDef`, `NEEDS`, `interact`, `life_system` | Phase 52 : life sim façon Sims ; besoins (faim, énergie, hygiène, distraction, social) en pertes par jour de jeu, humeur = besoins + humeurs passagères, relations (amitié, amour), activités sur objets à capacité, interactions acceptées selon amitié et humeur, autonomie déterministe ; sections de données `activities`, `interactions`, `moodlets` ; services `life.spawn/status/definitions/do/stop/interact/relations/make_object/add_moodlet/set_autonomy` |
| `mmo` | `crates/gameplay/src/mmo.rs` | `Party`, `Combatant`, `Monster`, `DungeonInstance`, `AuctionHouse`, `Listing`, `ClassDef`, `MonsterDef`, `DungeonDef`, `EncounterDef`, `mmo_system`, `hold_auctions` | Phase 53 : classes (tank, soigneur, dégâts), groupes (5) et raids (40), donjons instanciés isolés (menace, provocation, soins, rencontres, boss à souffle, butin tiré au sort, récompense, échecs) ; hôtel des ventes (séquestre compté par l'audit, dépôt 5 %, recherche au meilleur prix, achat tout ou rien, annulation, expiration) ; sections `classes`, `monsters`, `dungeons` ; services `mmo.set_class/attack/heal/taunt`, `party.create/join/leave/get`, `dungeon.enter/status/leave`, `auction.list/search/buy/cancel` |
| `npc` | `crates/gameplay/src/npc/` (`mod.rs`, `brain.rs`, `memory.rs`, `director.rs`) | `Npc`, `NpcPlace`, `NpcObserver`, `NpcStats`, `npc_system`, `NpcBrainDef`, `BrainKind`, `BtNode`, `UtilityOption`, `Consideration`, `Curve`, `GoapGoal`, `RoutineSlot`, `NpcActionDef`, `eval_bt`, `eval_utility`, `plan_goap`, `NpcMemory` (`remember`, `recall`), `Director`, `DirectorEventDef`, `director_system`, `tension_of`, `LOD0_RANGE`, `LOD1_RANGE`, `THINK_INTERVAL` | Phase 54 : PNJ à cerveaux data-driven (arbre de comportement, utility AI, GOAP), routines horaires, LOD d'IA (réflexion 4 Hz / 1 Hz / 0,2 Hz selon la distance aux observateurs, temps rattrapé), lieux `goto` (le plus proche), mémoire + prompt pour LLM externe, directeur d'évènements par tension ; sections `npc_brains`, `npc_actions`, `director_events` ; services `npc.spawn/spawn_many/status/set_var/observe/place/stats/remember/memories/talk/say`, `director.status/set/trigger` |
| `events` | `crates/gameplay/src/events.rs` | `GameEvents` (`push`, `since`, `last_seq`), `GameEvent`, `EVENT_CAPACITY` | Évènements de gameplay (fabrication, échange, achat…) |
| `rng` | `crates/gameplay/src/rng.rs` | `Rng` (`new`, `next_u64`, `below`, `unit`, `chance`) | Hasard déterministe sérialisable |

Extension Luau générique (dans `se_script`) : `crates/script/src/extension.rs` — `ScriptExtensions` (`add`, `entries`, `names`), `ScriptExtension`, `ScriptFn`, `RESERVED_NAMESPACES` ; chaque extension devient `espace.fonction(table)` dans les scripts.

Outils MCP : `crates/mcp/src/gameplay.rs` (`defs`, `ToolContext::call_gameplay`).

Ressource officielle : `assets/resources/inventaire/` (`inventaire.seres`, `data/objets.json` : 17 objets, 9 recettes, boutiques `bazar` et `forgeron` ; `server/main.luau` ouvre les boutiques des entités `{"Data": {"shop_template": "…"}}`).

Ressource officielle phase 49 : `assets/resources/quetes/` (`data/competences.json` : 6 compétences, 6 métiers ; `data/histoire.json` : 4 quêtes dont un embranchement, dialogue `ancien`).

Ressource officielle phase 50 : `assets/resources/survie/` (`data/survie.json` : 6 consommables, 7 ressources récoltables, culture `ble`, créatures `lapin` et `cerf` ; `server/main.luau` transforme les entités `{"Data": {"survival_node": "…"}}` / `{"survival_spawner": "…"}`).

Ressource officielle phase 51 : `assets/resources/rp/` (`data/rp.json` : métier `policier`, objets menottes et trousse de secours ; `server/main.luau` met en vente les entités `{"Data": {"property_price": …}}` et donne un téléphone aux `{"phone": true}`).

Ressource officielle phase 52 : `assets/resources/vie/` (`data/vie.json` : 8 activités, 5 interactions, 6 humeurs passagères ; `server/main.luau` transforme les entités `{"Data": {"life_object": […]}}` / `{"life_character": true}`).

Ressource officielle phase 53 : `assets/resources/mmo/` (`data/mmo.json` : 4 classes, 6 monstres, donjons `crypte` (raid 10 à 25) et `caverne` (1 à 5), butin).

Ressource officielle phase 54 : `assets/resources/pnj/` (`data/pnj.json` : cerveaux `villageois` (utility + routine), `garde` (arbre), `marchand` (GOAP), 10 actions, 3 évènements du directeur).

Tests : `crates/gameplay/tests/npc_10k.rs` (**validation phase 54** : 10 000 PNJ, 20 observateurs, directeur, 3 min de jeu ; ~8 ms/tick en debug ; `SE_NPC_TICKS`, `SE_NPC_REPORT`), `crates/mcp/tests/npc_tools.rs` (l'IA crée des PNJ, déclenche le directeur, annule, fait parler un PNJ à mémoire), `crates/gameplay/tests/mmo_raid.rs` (**validation phase 53** : raid de 20 bots dans la crypte en même temps qu'un groupe de 5 dans la caverne, puis hôtel des ventes, audit exact ; `SE_MMO_REPORT`), `crates/mcp/tests/mmo_tools.rs` (l'IA entre en donjon, frappe, annule, vend et achète par MCP), `crates/gameplay/tests/life_week.rs` (**validation phase 52** : 50 personnages autonomes, 10 maisons, une semaine de jeu ; `SE_LIFE_TICKS`, `SE_LIFE_REPORT`), `crates/mcp/tests/life_tools.rs` (l'IA crée personnages et objets, lance une activité, annule, fait interagir), `crates/gameplay/tests/rp_server.rs` (**validation phase 51** : serveur RP headless, 200 bots dont 15 policiers et 15 médecins, 10 min de jeu, audit de l'économie ; `SE_RP_TICKS`, `SE_RP_REPORT`), `crates/mcp/tests/rp_tools.rs` (l'IA achète, perquisitionne, envoie un SMS, traite un appel, verbalise, annule, emprisonne par MCP), `crates/gameplay/tests/survival_bot.rs` (**validation phase 50** : un bot survit 3 jours de jeu en récoltant, cultivant et chassant, un témoin inactif meurt ; `SE_SURVIVAL_TICKS`, `SE_SURVIVAL_REPORT`), `crates/mcp/tests/survival_tools.rs` (l'IA récolte, chasse, mange par MCP, annule), `crates/mcp/tests/quest_chain.rs` (**validation phase 49** : chaîne à embranchements écrite par l'IA puis jouée par MCP ; `SE_QUEST_REPORT`), `crates/gameplay/tests/economy_bots.rs` (**validation phase 48** : 1000 bots, 72 000 ticks, échanges, fabrication, boutiques, tentatives de triche, audit toutes les 5 min ; `SE_BOTS_TICKS`, `SE_BOTS_REPORT`), `crates/gameplay/tests/luau_api.rs` (script Luau qui récolte, fabrique et vend), `crates/mcp/tests/gameplay_tools.rs` (l'IA définit objets et recettes, échange, achète, annule).
### cine (`se_cine`) — phase 59

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/cine/src/lib.rs` | ré-exports ci-dessous | Sans GPU : le rendu est fourni par l'application (fonction de capture) |
| `timeline` | `crates/cine/src/timeline.rs` | `Cinematic` (`new`, `from_json`, `to_json`, `frame_count`, `add_key`, `add_camera_key`, `add_event`, `camera_at`, `events_between`, `sample_tracks`, `commands_at`, `add_anim_clip` (phase 80 : clip d'animation placé sur la timeline)), `Track`, `Key`, `Ease` (`linear`, `ease_in`, `ease_out`, `ease_in_out`, `smoothstep`, `constant`), `Target` (ID ou nom), `CineEvent`, `CameraPose`, `apply_at`, `restore`, `CINE_VERSION`, `CINE_EXTENSION`, `CAMERA_FIELDS` | Évaluation déterministe → `Command::SetComponent` (plusieurs pistes d'un même composant fusionnées) ; champ pointé `translation`, `color.3`… |
| `photo` | `crates/cine/src/photo.rs` | `PhotoFilters` (`apply`, `clamped`, `is_neutral`) | Mode photo : exposition (IL), contraste, saturation, vignette, grain déterministe, noir et blanc |
| `replay` | `crates/cine/src/replay.rs` | `Replay` (`new`, `from_json`, `to_json`, `duration`, `tick_at`, `state_at`), `ReplayFrame`, `ReplayRecorder` (ressource : `new`, `capture`, `capture_at`, `recorded_ticks`, `replay`, `finish`), `record_replay_system`, `install_replay_system`, `state_commands`, `WorldState`, `REPLAY_VERSION`, `REPLAY_EXTENSION` | Enregistrement par tick (1er état complet puis deltas), saut à n'importe quel tick par un lot de commandes |
| `avi` | `crates/cine/src/avi.rs` | `AviWriter` (`new`, `push_jpeg`, `finish`), `encode_jpeg`, `inspect_avi`, `AviInfo` | Vidéo AVI MJPEG écrite à la main (RIFF, `avih`/`strh`/`strf`, `movi`, index `idx1`) |
| `video` | `crates/cine/src/video.rs` | `export_frames`, `VideoOptions` (`for_cinematic`), `RenderFn`, `find_ffmpeg`, `transcode_mp4` | Rendu image par image (cinématique + replay éventuel), filtres, JPEG ; monde restauré à la fin, même en cas d'erreur |

Formats :

| Extension | Contenu | Format |
|---|---|---|
| `.secine` | Cinématique : `version`, `name`, `duration` (s), `fps`, `tracks` [{`target` (nom ou ID), `component`, `field`, `keys` [{`t`, `value`, `ease`}]}], `camera` {`eye`/`look_at`/`center`/`view_height` → clés}, `events` [{`t`, `text`}] | JSON |
| `.sereplay` | Replay : `version`, `tick_rate`, `start_tick`, `end_tick`, `frames` [{`tick`, `set` {id → composants}, `removed` {id → noms}, `despawned` [id]}] | JSON compact |

Tests : unitaires dans chaque module ; `crates/mcp/tests/cine_tools.rs` (outils sans GPU : clés, erreurs lisibles, aperçu sans effet durable, export annulable, photo noir et blanc, replay continu puis saut + undo) ; validation `crates/client/tests/cine_video.rs`. Dépendance : feature `jpeg` du crate `image` (déjà utilisé).

### agents (`se_agents`) — phase 45

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `role` | `crates/agents/src/role.rs` | `AgentRole` (`LevelDesign`, `Script`, `Art`, `Qa`, `Economy`, `Translation` ; `ALL`, `as_str`, `parse`, `instructions`, `allowed_tools`, `allows`, `filter_tools`) | Spécialités : consignes en français et outils MCP permis (QA en lecture seule) |
| `provider` | `crates/agents/src/provider.rs` | `LlmProvider` (`name`, `model`, `complete`), `ScriptedProvider` (`new`, `from_calls`, `remaining`), `ChatMessage`, `ChatRole`, `ToolCall`, `ToolSpec`, `CompletionRequest`, `Completion` | Interface d'un modèle ; faux fournisseur scripté (aucune clé API payante) |
| `cost` | `crates/agents/src/cost.rs` | `TokenUsage`, `PriceTable` (`prices.toml` : `load`, `from_toml_str`, `cost` ; `local`/`fake` = 0), `ModelPrice`, `Budget` (`max_tokens`, `max_cost`, `exceeded`), `estimate_tokens`, `PRICE_TABLE_VERSION` | Coût en tokens et budget d'un agent |
| `executor` | `crates/agents/src/executor.rs` | `ToolExecutor` (`tools`, `call`), `EngineExecutor` (`new`, `with_scene`, `scene`), `ToolOutcome`, `engine_tool_specs`, `outcome_from_reply` | Exécute les outils de `se_mcp` sur un moteur local (Command + journal IA, client « agent:<nom> ») |
| `agent` | `crates/agents/src/agent.rs` | `Agent` (`new`, `with_prices`, `run`), `AgentConfig`, `AgentReport`, `StopReason`, `DEFAULT_MAX_STEPS` | Boucle modèle → outils ; arrêt : fini, budget, étapes, erreur du fournisseur |
| `session` | `crates/agents/src/session.rs` | `Session` (`new`, `push`, `extend`, `for_agent`, `usage`, `cost`, `tool_calls`, `save`, `load`), `SessionEvent`, `replay`, `ReplayReport`, `ReplayDifference`, `SESSION_VERSION` | Session IA en JSON versionné ; rejeu sans le modèle avec comparaison des résultats |
| `branch` | `crates/agents/src/branch.rs` | `SceneBranches` (`open`, `list`, `create`, `load`, `save`, `changes`, `merge`, `delete`, `root`), `diff_scenes`, `merge_scenes`, `entity_key`, `SceneDiff`, `MergeReport`, `MAIN_BRANCH` | Branches de scène (`<nom>.sescene` + `<nom>.base.sescene`), fusion à trois voies par entité (clé = `Name`) et composant |
| `night` | `crates/agents/src/night.rs` | `NightPlan` (`night.toml` : `from_toml_str`, `load`, `tasks`), `NightAgentPlan`, `NightTask`, `run_night`, `NightReport` (`main_is_green`, `merged`, `to_markdown`), `NightAgentResult`, `NightOutcome`, `NIGHT_PLAN_VERSION` | Mode nuit : agents en parallèle (un fil chacun) sur `nuit-<agent>`, vérification, fusion, retour arrière si `main` casse, rapport du matin |
| `fleet` | `crates/agents/src/fleet.rs` | `FleetGateway` (`start`, `addr`, `url`, `token_url`, `issuer`, `stop`), `FleetConfig` (`fleet.toml`), `FleetServer`, `OAuthIssuer` (`issue`, `validate`, `revoke`), `OAuthClient`, `OAuthToken`, `hash_secret`, `McpHttpClient` (`connect`, `request`, `list_tools`, `call_tool`), `FLEET_CONFIG_VERSION` | Passerelle MCP de flotte (outils `<serveur>__<outil>` + `fleet_servers`), jetons OAuth 2 `client_credentials` à durée limitée, `/oauth/token`, `/.well-known/oauth-authorization-server`, toujours sur 127.0.0.1 |

Tests : `crates/agents/tests/night.rs` (validation : 3 agents en parallèle + 1 fautif écarté, `main` vert, rejeu identique, budget), `crates/agents/tests/fleet.rs` (2 moteurs derrière la passerelle, OAuth, portée en lecture seule, révocation). Démo : `cargo run -p se_agents --example nuit -- <dossier>` (captures avant / après + rapport).
### gen (`se_gen`) — phase 46

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `mesh` | `crates/gen/src/mesh.rs` | `Mesh` (`append`, `placed`, `rotated`, `bounds`, `smooth_normals`, `triangle_count`), `Material`, `Part`, `Model` (`add`, `bounds`, `triangle_count`), `Bone`, `Skeleton`, `shapes` (`cuboid`, `frustum`, `cylinder`, `sphere`, `gable`) | Modèle en mémoire et formes de base low poly |
| `generate` | `crates/gen/src/generate.rs` | `text_to_model`, `image_to_model`, `apply_style`, `known_objects`, `Generated` | Générateur intégré : 26 recettes par mots-clés (FR/EN), graine déterministe ; extrusion d'image ; palette imposée à un modèle importé |
| `pipeline` | `crates/gen/src/pipeline.rs` | `retopologize`, `decimate`, `unwrap_uvs`, `generate_lods`, `Lod`, `LodSettings`, `auto_rig_humanoid` | Soudure + nettoyage, simplification par grille, UV triplanaires, LOD chaînés, squelette humanoïde 7 os (peau rigide) |
| `glb` | `crates/gen/src/glb.rs` | `write_glb`, `read_glb` | Écriture glTF binaire (maillages, PBR, textures PNG, `skin`) ; relecture d'un `.glb` (Blender…) en `Model` |
| `blender` | `crates/gen/src/blender.rs` | `BlenderProvider` (`detect`, `with_script`, `with_timeout`, `last_log`), `BlenderRunner` (`describe`, `version`), `find_blender`, `BLENDER_PROVIDER`, `BLENDER_INSTALL_HINT`, `BLENDER_TIMEOUT` | Fournisseur Blender : script Python `bpy` sans fenêtre (préambule `se_material`/`se_assign`/`se_smooth` aux couleurs du guide) ou finition du modèle intégré → `.glb` relu |
| `style` | `crates/gen/src/style.rs` | `StyleGuide` (`style.toml` : `load`, `save`, `from_toml_str`, `color`, `material`, `adopt_references`, `score`), `StyleScore`, `MATERIAL_ROLES`, `parse_hex`, `to_hex`, `srgb_to_linear`, `linear_to_srgb`, `STYLE_VERSION` | Guide de style : palette par rôle, rugosité, budget de triangles, références (k-moyennes) ; note de cohérence |
| `texture` | `crates/gen/src/texture.rs` | `TextureKind`, `generate_texture` | 8 textures procédurales tuilables (PNG) teintées par la palette |
| `audio` | `crates/gen/src/audio.rs` | `SoundKind`, `generate_sound`, `Mood`, `generate_music`, `generate_babble`, `encode_wav`, `check_wav`, `SAMPLE_RATE` | Bruitages, musique (mélodie, basse, accords), voix « babillage », en WAV |
| `provider` | `crates/gen/src/provider.rs` | `ModelProvider`, `TextureProvider`, `AudioProvider`, `ProvidedModel`, `BuiltinGenerator` | Interfaces de fournisseur ; générateur intégré gratuit (aucun service payant) |
| `asset` | `crates/gen/src/asset.rs` | `ModelRequest`, `generate_model_files`, `generate_model_from_image`, `save_generated_file`, `GeneratedManifest` (`generated.json`), `GeneratedModel`, `GeneratedFile`, `LodFile`, `check_name`, `MANIFEST_FILE`, `GENERATED_MANIFEST_VERSION` | Chaîne complète vers fichiers `.glb` / `_lodN.glb` et manifeste versionné |

Outils MCP (`crates/mcp/src/generation.rs`, groupe « génération ») : `generate_model` (`provider` : `integre` ou `blender`), `generate_model_from_image`, `blender_status`, `blender_model` (script `bpy`, permission `scripts`), `generate_texture`, `generate_sound`, `generate_music`, `generate_voice`, `get_style_guide`, `set_style_guide` (fichiers dans `<assets>/generated/`, guide dans `<assets>/style.toml`, `confirm` pour remplacer).
Tests : `crates/gen/tests/village.rs` (validation : 20 objets importés par le lecteur `.glb` du moteur, style cohérent, LOD, squelette), `crates/gen/tests/blender.rs` (vrai Blender, sauté s'il manque), `crates/mcp/tests/gen_tools.rs`. Démos : `cargo run -p se_gen --example village -- <dossier>`, `cargo run -p se_gen --example blender_puits -- <dossier>` (intégré vs Blender). Guide : `docs/blender.md`.

### gamegen (`se_gamegen`) — phase 47

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `spec` | `crates/gamegen/src/spec.rs` | `GameSpec` (`from_description`, `with_template`), `GameTemplate` (`ALL`, `parse`, `summary`, `default_roles`), `Setting` (`ALL`, `parse`, `as_str`), `ROLES`, `zone_of`, `base_wage`, `safe_slug` | Lecture d'une phrase : modèle, décor, métiers, nombre de joueurs, titre |
| `level` | `crates/gamegen/src/level.rs` | `Level` (`zone`), `Zone`, `generate_level` | Niveau 2D : sol, routes, place, un bâtiment par lieu, décor selon le cadre |
| `npc` | `crates/gamegen/src/npc.rs` | `Npc` (`entity`), `create_npc`, `NPC_VERSION` | PNJ employeur depuis une phrase (métier, prénom, dialogue, position devant son lieu) |
| `quest` | `crates/gamegen/src/quest.rs` | `Quest`, `QuestStep` (`Talk`, `GoTo`), `create_quest`, `validate_quest`, `QUEST_VERSION` | Quête depuis une phrase (étapes dans l'ordre du texte), vérification lisible |
| `economy` | `crates/gamegen/src/economy.rs` | `Economy` (`for_roles`, `median_wage`, `pay`), `BalanceReport`, `balance_game`, `ECONOMY_VERSION` | Salaires, prix, argent de départ, récompenses équilibrés |
| `project` | `crates/gamegen/src/project.rs` | `GameProject` (`from_spec`, `regenerate_level`, `add_npc`, `add_quest`, `rebalance`, `sync_scene`, `issues`), `core_script`, `write_project`, `write_core_script`, `load_project`, `create_game`, `WrittenProject`, `PLAYER_SPRITE`, `TICK_RATE` | Projet complet sur disque (`.seproj`, scène, `.seserver`, ressource `.seres` + `server/coeur.luau`, `data/*.json` = source de vérité) |

Outils MCP (`crates/mcp/src/gamegen.rs`, groupe « jeu complet ») : `list_game_templates`, `create_game`, `list_games`, `get_game`, `generate_level`, `create_npc`, `create_quest`, `balance_game` (jeux dans `<racine>/games/<nom>/`, `confirm` pour remplacer).
Tests : `crates/gamegen/tests/rp_multijoueur.rs` (validation : une phrase → vrai serveur + 2 vrais clients UDP ; embauche, quête, paie décidées par le serveur), `crates/mcp/tests/game_tools.rs`. Démo : `cargo run -p se_gamegen --example rp -- <dossier>`.
### nav (`se_nav`) — phase 28
| `ground` | `crates/nav/src/ground.rs` | trait `Ground` (hauteur, pente, zones interdites), `FlatGround`, `HeightGrid` (`from_fn`) | Le sol vu par la navigation ; `se_terrain::Terrain` l'implémente (eau et trous bloqués ; ressource `NavGroundSource`) |
| `shape` | `crates/nav/src/shape.rs` | `ObstacleShape` (`box` / `circle`), `Footprint` (`rect`, `contains`, `aabb`) | Empreintes au sol |
| `mesh` | `crates/nav/src/mesh.rs` | `NavMesh` (`build`, `find_path`, `snap`, `nearest_walkable`, `random_point`, `update_obstacles`, `refresh_ground`, `is_walkable`, `height`, `stats`), `NavConfig`, `NavRoute`, `NavStats`, `PolyId`, `CellRect` | Grille marchable → régions convexes par tuile → portails ; A* + entonnoir ; reconstruction locale par tuile |
| `flow` | `crates/nav/src/flow.rs` | `FlowField` (`build`, `direction`, `distance`, `goal`), `FlowCache` | Champs de directions (Dijkstra) en cache par destination, budget par tick |
| `agent` | `crates/nav/src/agent.rs` | composants `NavAgent`, `NavWander`, `NavObstacle` ; `NavPath` (cache) ; ressources `NavWorld`, `NavGroundSource` ; `CrowdSettings`, `CrowdStats`, `NavMode`, `NavState` ; `install_nav`, `build_nav_world`, `register_nav_components`, `nav_sync_obstacles`, `nav_step_agents`, `collect_obstacles`, `EXTERNAL_OBSTACLE_BIT` | Systèmes à pas fixe déterministes (agents par `EntityId`), séparation, contournement, arrivées, abandon après blocage |
| `rng`, `error` | `crates/nav/src/rng.rs`, `error.rs` | `Rng` (sérialisable), `NavError` | Hasard déterministe ; erreurs lisibles (zone, point non marchable, non relié) |
Tests : `crates/nav/tests/crowd.rs` (foule dans des rues, déterminisme, obstacle ajouté par `Command` puis annulé : chemins invalidés et contournement).
### brain (`se_brain`, marque Instinct) — phases 66-68

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `spec` | `crates/brain/src/spec.rs` | `BrainSpec` (`from_toml_str`, `to_toml`, `validate`, `inputs`, `outputs`, `named_targets`), `Sense` (`target`, `nav_distance`, `nav_direction`, `rays`, `nearby`, `var`, `clock`, `bias` ; `KINDS`, `width`), `Action` (`move_to`, `speed`, `steer`, `choice`, `flag`, `value` ; `KINDS`, `width`, `output_name`), `Target` (`Named`, `Point`, `Step { var, of }` ; `pick`, `leaves`), `TrainingSpec`, `Algorithm` (`es`, `ppo`, `imitation`), `NearbyOf`, `NetKind`, `Activation`, `Precision`, `Lod`, `SEBRAIN_VERSION`, `MAX_LAYER`, `MAX_RAYS` | Format `.sebrain` (TOML) : sens, actions, architecture, empreinte des poids |
| `net` | `crates/brain/src/net.rs` | `Network` (`random`, `quantize`, `to_f32`, `params`, `set_params`, `forward`, `param_count`, `weight_bytes`, `memory_size`, `to_bytes`, `from_bytes`), `Matrix` (`F32`, `I8`, `new_i8`), `Dense`, `Gru`, `Scratch`, `WEIGHTS_MAGIC`, `WEIGHTS_VERSION` | Réseaux MLP / GRU en Rust pur ; `i8` calculé en `i16` (SIMD SSE2) ; fichier `.sebrain.bin` |
| `math` | `crates/brain/src/math.rs` | `tanh`, `tanh_pade`, `tanh_in_place`, `sigmoid`, `sin_turn`, `floor_fast`, `quantize_127`, `dot_f32`, `dot_i8`, `dot_i16`, `BrainRng` | Calcul déterministe (mêmes bits partout, sans `libm`) |
| `file` | `crates/brain/src/file.rs` | `LoadedBrain`, `load_brain`, `save_brain`, `export_brain`, `default_weights_name`, `sha256_hex` | Lecture / écriture ; poids refusés si l'empreinte ou la forme ne correspond pas |
| `library` | `crates/brain/src/library.rs` | `BrainLibrary` (ressource : `new`, `get`, `get_or_load`, `insert`, `reload`, `forget`, `require`, `paths`, `failures`) | Cerveaux chargés une fois, échecs retenus |
| `component` | `crates/brain/src/component.rs` | `Brain` (chemin, `enabled`, `memory`, `last_tick`, `decisions`), `BrainOutput` (`choices`, `values`, `tick`), `BrainVars`, `BrainFocus`, `BrainMotor` (vitesse `steer`, ticks bloqués), `register_brain_components` | État dans l'ECS |
| `system` | `crates/brain/src/system.rs` | `install_brains`, `brain_step`, `brain_move` (action `steer` : glisse le long des murs et des joueurs), `BODY_RADIUS`, `decide_now` (un cerveau désactivé décide s'il est nommé), `redecode`, `apply_decisions`, `write_output`, `Decision` (`output`), `BrainSettings` (`threads`, `parallel_min`), `BrainStats`, `GRID_CELL`, `RAY_SAMPLES` | Sens → réseau → actions à pas fixe, ordre des `EntityId`, LOD, plusieurs fils sans changer un bit |
| `script` | `crates/brain/src/script.rs` | `install_script_api`, `decide_json` | `brain.decide(entité)` en Luau (lecture) |
| `grad` | `crates/brain/src/grad.rs` | `ActionTarget`, `Sample`, `FitReport`, `imitate`, `distill`, `agreement`, `check_trainable`, `outputs_for`, `targets_of` | Phase 67 : rétropropagation MLP (Adam), imitation de démonstrations, distillation d'un comportement coûteux |
| `arena` | `crates/brain/src/arena.rs` | `Arena` (`new`, `run_episode`, `goals`, `walk_map`, `players_start`), `Episode`, `StepState`, `WalkMap`, `LuauReward`, `default_reward`, `GOAL_VAR` (« but »), `TRAIN_PATH`, `EVAL_SEED_OFFSET` | Phase 67 : terrains headless (vrai moteur, navmesh, cartes générées par graine, joueurs qui se promènent), récompense Luau `reward(before, after)` |
| `train` | `crates/brain/src/train.rs` | `train` (ES / PPO léger / imitation selon `[training]`), `train_custom` + `Environment` + `MakeEnv` (terrain écrit pour un jeu), `evaluate`, `evaluate_unseen`, `evaluate_custom`, `TrainJob` (arrière-plan : `start`, `stop`, `progress`, `is_finished`, `result`), `BrainTrainer` (ressource), `TrainProgress`, `CurvePoint`, `TrainState`, `EvalReport`, `DemoFile` (`.sedemo`), `load_demos` | Phase 67 : stratégies d'évolution (paires antithétiques, rangs, Adam, tous les cœurs, reproductible), meilleur cerveau gardé, courbe |

Tests : `crates/brain/tests/validation.rs` (déterminisme 1 fil / 4 fils, LOD, fichiers modifiés refusés, performance `--release` : 1000 PNJ < 2 ms, à lancer seul), `crates/brain/tests/training.rs` (phase 67 : pilote écrit à la main, épisode déterministe, porteur d'eau ≥ 90 % sur 100 cartes jamais vues en `--release`), `crates/brain/tests/distill.rs` (GOAP à faits nommés distillé : ≥ 10× plus rapide, ≥ 95 % d'accord en `--release`). Banc : `cargo run --release -p se_brain --example bench`. Démo : `cargo run --release -p se_brain --example pietons -- <dossier> [générations]` (piétons à personnalité sur une rue de ville `se_populate`, vidéo `ffmpeg` ; `PILOTE=1` pour les gestes imposés).

Module `talk` (phase 68, dialogues IA maison) :

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `talk::tokenizer` | `crates/brain/src/talk/tokenizer.rs` | `Tokenizer` (`train`, `encode`, `decode`, `piece`, `vocab_size`, `from_merges`, `rebuild`), `Special`, `SPECIALS`, `BYTE_BASE`, `pre_split` | BPE sur octets maison, déterministe |
| `talk::ops` | `crates/brain/src/talk/ops.rs` | `mm_nt`, `mm_nn_add`, `mm_tn_add`, `transpose_into`, `dot`, `rmsnorm`, `rmsnorm_back`, `gelu`, `gelu_grad`, `softmax` | Calcul de base sans `unsafe` (vectorisé par le compilateur) |
| `talk::model` | `crates/brain/src/talk/model.rs` | `TalkConfig` (`check`, `param_count`), `Layout`, `BlockLayout`, `TalkModel` (`new`, `from_params`, `loss_and_grad`, `session`), `Sequence`, `Session` (`feed`, `fork`, `room`, `logits`) | Transformeur décodeur : entraînement (rétropropagation) et inférence avec cache |
| `talk::train` | `crates/brain/src/talk/train.rs` | `TalkTrainOptions`, `AdamState`, `LossPoint`, `train_model`, `batch_grad`, `lr_at`, `thread_count`, `SHARDS` | AdamW, lots sur tous les cœurs (résultat identique quel que soit leur nombre) |
| `talk::world` | `crates/brain/src/talk/world.rs` | `Persona`, `ShopItem`, `LoreFact`, `QuestInfo`, `TalkWorld`, `Turn`, `Intent` (`as_text`), `candidates`, `ground`, `Grounding`, `retrieve`, `prompt_tokens`, `example_tokens`, `fold`, `stems` | Ancrage : fiche, faits utiles, quêtes, mémoire courte |
| `talk::data` | `crates/brain/src/talk/data.rs` | `Exchange`, `Topic`, `TOPICS`, `Split`, `random_world`, `generic_dataset`, `persona_dataset`, `exchange`, `corpus` | Générateur de jeux de données maison (mondes inventés, 9 catégories, tournures d'évaluation à part) |
| `talk::infer` | `crates/brain/src/talk/infer.rs` | `Talker` (`reply`), `GenOptions`, `Reply` (`words_per_s`) | Réponse : génération contrainte, intention choisie parmi les permises, mots interdits |
| `talk::eval` | `crates/brain/src/talk/eval.rs` | `evaluate`, `score_reply`, `sequences`, `lexicon`, `TalkEval` (`weakest`), `ExchangeScore` | Note automatique : intention, ancrage, cohérence (nombres et noms propres), français |
| `talk::iterate` | `crates/brain/src/talk/iterate.rs` | `finetune`, `IterateOptions`, `IterateResult`, `TalkProgress`, `TalkJob` (`start`, `stop`, `progress`, `is_finished`, `result`), `eval_set`, `eval_lexicon` | Boucle d'itérations notées, en arrière-plan |
| `talk::file` | `crates/brain/src/talk/file.rs` | `TalkSpec`, `TalkVersion`, `save_talk`, `load_talk`, `export_talk`, `read_talk_spec`, `talk_to_bytes`, `talk_from_bytes`, `talk_weights_name`, `SETALK_VERSION`, `SETALK_MAGIC` | Format `.setalk` + `.setalk.bin` (poids `i8` par blocs, empreinte) |
| `talk::ecs` | `crates/brain/src/talk/ecs.rs` | `TalkNpc`, `TalkMemory`, `TalkLore`, `TalkSettings`, `TalkLibrary` (`get`, `insert`, `forget`, `speed`), `TalkAnswer`, `TalkSource`, `talk_ask`, `validate_intent`, `register_talk_components`, `install_talk`, `install_talk_engine` | ECS, `talk.ask` en Luau, décision du serveur, repli sur les dialogues écrits |

Tests phase 68 : tests unitaires de `talk` (gradients par différences finies, inférence = entraînement, tokeniseur, format), `crates/brain/tests/talk_validation.rs` (forgeron : 20 questions jamais vues, vitesse, mémoire, lore, quête, note qui monte, en `--release`). Modèle de base : `assets/talk/base.setalk`, recréé par `cargo run --release -p se_brain --example talk_base` (variables `DIM`, `LAYERS`, `STEPS`, `N`, `OUT_ROOT`).

Mini vies livrées dans le jeu (phase 69) :

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `living` | `crates/brain/src/living.rs` | `Living` (`satisfaction`, `loss_of`), `LivingPlace`, `living_tick`, `living_step`, `install_living`, `register_living_components`, `install_living_script_api`, `DEFAULT_NEEDS`, `DEFAULT_LOSS`, `NEED_VAR_PREFIX`, `HERE_VAR_PREFIX` | Besoins qui baissent, lieux qui les comblent, variables `besoin_*` / `ici_*` pour le cerveau ; Luau `living.setup` (navmesh), `living.place`, `living.spawn` |
| `routine` | `crates/brain/src/routine.rs` | `train_routine`, `routine_score`, `rule_samples`, `check_routine`, `RoutineOptions`, `RoutineResult`, `RoutinePoint` | Entraînement hors ligne d'une routine : imitation d'une règle simple puis stratégies d'évolution dans un village simplifié |
| `online` | `crates/brain/src/online.rs` | `OnlineLearning`, `OnlineState` (`status`), `LearnerStatus`, `OnlineWindow`, `online_step`, `install_online_learning`, `revert_to_frozen`, `frozen_path`, `PLUS_SUFFIX`, `MINUS_SUFFIX` | Apprentissage pendant la partie, désactivé par défaut et borné (cerveaux listés, écart max au gelé, budget CPU, retour automatique) |
| `machine` | `crates/brain/src/machine.rs` | `MachineProfile` (`detect`, `is_weak`), `TalkTier`, `choose_tier`, `total_memory_mb` | Détection de machine faible, choix micro / petit / dialogues écrits |
| `bench` | `crates/brain/src/bench.rs` | `run_bench`, `BenchOptions`, `BenchReport`, `bench_world`, `mini_vie_spec`, `BENCH_PLACES` | Banc d'essai `brain_bench` (outil MCP, bouton de l'éditeur, exemple) |
| `script` (ajout) | `crates/brain/src/script.rs` | `reload_json` | Luau `brain.reload({prefix})` : `restart <ressource>` remplace un cerveau à chaud ; `talk.reload`, `talk.configure` dans `talk::ecs` |
| `talk::ecs` (ajouts) | `crates/brain/src/talk/ecs.rs` | `TalkNpc.written`, `TalkSettings.micro_model` / `tier`, `TalkLibrary` (`decide_tier`, `tier`), `TalkAnswer.model` / `tier` | Niveau de dialogue choisi une fois par machine, répliques écrites de repli |
| `resources` | `crates/build/src/resources.rs` | `stage_resources`, `RESOURCES_DIR`, `TALK_DIR` | `.seproj` `resources = ["mini-vie"]` : ressources officielles, cerveaux et modèles `talk/` embarqués dans le `.sepak` ; le runtime les démarre |

Ressource officielle `assets/resources/mini-vie` (script `server/main.luau`, cerveau `data/villageois.sebrain` recréé par `cargo run --release -p se_brain --example mini_vie_train`), modèle micro `assets/talk/micro.setalk` (`NAME=micro DIM=128 LAYERS=4` avec l'exemple `talk_base`), jeu de démo `examples/mini-vie` (200 villageois). Section `[brain_learning]` du `.seserver` : `se_net::BrainLearningConfig`, branchée par `server::install_mini_ia`. Exemples `brain_bench`, `mini_vie_train`. Tests phase 69 : `crates/brain/tests/online.rs`, **validation** `crates/server/tests/mini_vie.rs` (jeu buildé, 200 PNJ, 2 fils, cerveau réentraîné poussé par `restart mini-vie` sans déconnexion ; `--release`).
### populate (`se_populate`) — phase 28
| `kit` | `crates/populate/src/kit.rs` | `Kit`, `KitPiece`, `PieceKind`, `default_kit`, `default_kit_models`, `BuildingPlan`, `Placement`, `Side`, `Style`, `assemble_building`, `KIT_VERSION`, `KIT_EXTENSION`, `DEFAULT_KIT_DIR` | Kit modulaire `.sekit` ; bâtiments assemblés (murs, fenêtres, portes, toits) |
| `glb` | `crates/populate/src/glb.rs` | `GlbBuilder`, `MeshPart` | Écriture de `.glb` low-poly (sans toucher à `se_render`) |
| `vegetation` | `crates/populate/src/vegetation.rs` | `Vegetation` (composant), `Species`, `ScatterRules`, `scatter`, `Brush`, `brush_add`, `brush_remove`, `default_species`, `Instance`, `Exclusions`, `InstancesFile`, `InstanceGroup` | Poisson disk (Bridson) filtré par pente / altitude / distances ; pinceau |
| `city` | `crates/populate/src/city.rs` | `City` (`generate`, `entities`, `obstacles`, `building_footprints`, `street_point`, `summary`), `CityParams`, `CityPiece`, `Landmark` (composants), `Block`, `BlockKind`, `Road`, `Prop`, `Rect`, `SIDEWALK_HEIGHT`, `city_ground`, `placement_components` | Rues / avenues, îlots, parcelles, bâtiments du kit, places, parcs, décor, lieux remarquables |
| racine | `crates/populate/src/lib.rs` | `register_populate_components`, `PopulateError` | Composants `CityPiece`, `Landmark`, `Vegetation` (+ navigation) |
Tests : `crates/populate/tests/city_crowd.rs` (**validation phase 28** : ville 600 m, navmesh, 500 PNJ, 2000 ticks ; seuils de temps en release) ; `crates/client/tests/city_crowd_mcp.rs` (tout par MCP : ville, végétation, navmesh, obstacle dynamique + undo, 500 PNJ, captures).
### proc (`se_proc`) — phase 82 (Semis)
| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `graph` | `crates/proc/src/graph.rs` | `ProcGraph` (`from_json`, `to_json`, `validate`, `order`), `ProcNode`, `ProcOp` (`tool`, `ALL`), `run_graph`, `ProcWorld` (`fingerprint`, `marker`), `Structure`, `StructurePlan`, `Marker`, `VillageOut`, `LevelOut`, `NodeReport`, `highest_point`, `GRAPH_VERSION`, `GRAPH_EXTENSION` | Graphe `.seproc`, exécution déterministe (graine par nœud), repères nommés, zones interdites, tunnel d'accès des donjons |
| `text` | `crates/proc/src/text.rs` | `graph_from_text`, `TextGraph` | Texte libre FR/EN → graphe |
| `shape` | `crates/proc/src/shape.rs` | `TerrainShapeParams`, `TerrainKind`, `shape_recipe` | Île, montagnes, canyon, plaines → recette `se_terrain` |
| `forest` | `crates/proc/src/forest.rs` | `ForestParams`, `Essence`, `Forest`, `generate_forest`, `forest_species` | Essences, densité, clairières, lisières |
| `maze` | `crates/proc/src/maze.rs` | `MazeParams`, `Maze` (`solve`, `distances`, `wall_grid`, `fully_connected`), `generate_maze`, `Cell`, `OPEN_*` | Labyrinthes 2D/3D (growing tree + boucles), sorties, solution |
| `dungeon` | `crates/proc/src/dungeon.rs` | `DungeonParams`, `Dungeon` (`solve`, `unreachable_rooms`, `distances`), `generate_dungeon`, `Room`, `RoomKind`, `Tile`, `KeyItem`, `LockedDoor` | Salles BSP, couloirs, étages, portes verrouillées sur passages obligés, clés en amont |
| `caves` | `crates/proc/src/caves.rs` | `CaveNetworkParams`, `cave_network`, `CaveMapParams`, `cave_map` | Réseau de tunnels 3D (`se_terrain::Cave`), carte 2D (automate) |
| `rivers` | `crates/proc/src/rivers.rs` | `RiversRoadsParams`, `river_sources`, `river_path`, `road_path` (A*), `river_spline`, `road_spline` | Rivières par la pente, routes évitant eau et pentes |
| `village` | `crates/proc/src/village.rs` | `VillageParams`, `village_city_params` | Village = petite ville `se_populate` sur terrain aplani |
| `level2d` | `crates/proc/src/level2d.rs` | `Level2dParams`, `Level2dKind`, `Level2d` (`tilemap`), `Tile2d`, `generate_level2d`, `tileset_png`, `tile_color` | Niveaux 2D (plateforme, donjon, labyrinthe, grottes) → `Tilemap` |
| `mesh` | `crates/proc/src/mesh.rs` | `maze_glb`, `dungeon_glb`, `MazeDims`, `DungeonDims`, `MazeStyle`, `KEY_COLORS` | Modèles `.glb` (haies / pierre, sols, murs, plafond, portes, clés, escaliers) |
| `preview` | `crates/proc/src/preview.rs` | `preview_png`, `level_png` | Aperçu de dessus sans GPU |
| `rng`, `grid` | `crates/proc/src/rng.rs`, `grid.rs` | `ProcRng`, `sub_seed`, `Grid`, `DIRS4` | Hasard déterministe (SplitMix64), grilles |
| racine | `crates/proc/src/lib.rs` | `ProcError` + ré-exports | |
Tests : unitaires (labyrinthes connexes et solubles, donjons solubles avec portes vraiment bloquantes, grottes en une région, lecture du texte), `crates/proc/tests/semis.rs` (graphe depuis la phrase de validation, déterminisme, aperçu), `crates/mcp/tests/proc_tools.rs` (MCP sans GPU : même graine dans un moteur neuf, outils un par un, repères, confirmation, undo), `crates/client/tests/semis82.rs` (**validation phase 82** : captures GPU vue aérienne, labyrinthe, intérieur du donjon). Éditeur : panneau « Semis » (`crates/editor/src/panels/semis.rs`).
### building (`se_building`) — phase 29
| racine | `crates/building/src/lib.rs` | `install`, `install_engine` (ajoute `tick` à la boucle à pas fixe), `is_installed`, `tick`, `BUILDING_DATA_VERSION` + ré-exports | Point d'entrée ; installé automatiquement par le serveur et les outils MCP |
| `components` | `crates/building/src/components.rs` | `WorldObject` (uid stable), `BuildPiece`, `PieceKind`, `Door`, `Furniture`, `GroundEdit`, `Plant`, `PlantStage`, `Tree`, `TreeState`, `Property`, `Roommate`, `Rights`, `Key`, `Ledger` ; ressources `BuildClock`, `BuildRules` ; `register_building_components`, `COMPONENT_NAMES` | Composants ECS (registre : scènes, `get_component`/`set_component`, persistance) |
| `grid` | `crates/building/src/grid.rs` | `Cell`, `Edge`, `Side`, `Axis`, `Slot`, `CELL_SIZE` (3 m), `LEVEL_HEIGHT` (3 m), `FINE_STEP` (0,5 m), `snap_to_cell`, `snap_fine`, `snap_angle`, `surface_height`, `level_of` | Grande grille (pièces) et grille fine (meubles), rotation au quart de tour |
| `request` | `crates/building/src/request.rs` | `BuildRequest` (JSON `{"action": …}` : place, remove, place_furniture, move_furniture, pick_up_furniture, dig, plant, harvest, spawn_tree, chop, toggle_door, lock_door, create_property, set_owner, add_roommate, remove_roommate, give_key, revoke_key), `Actor`, `plan` (validation → `Command`), `apply`, `after_command`, `Planned`, `Outcome`, `furniture_footprint` | Serveur autoritaire : soutien, collisions, permissions, coûts ; refus lisibles (ce qui manque + ce qui existe) |
| `index` | `crates/building/src/index.rs` | `WorldObjects` (ressource : `entity`, `kind`, `uids`, `count`, `at`, `piece`, `parcel_at`, `keys_of`, `next_uid`…), `ObjectKind`, `PieceInfo`, `FurnitureInfo`, `slot_of`, `sync` | Index reconstruit depuis l'ECS (changements détectés, undo compris) |
| `objects` | `crates/building/src/objects.rs` | `ObjectData`, `snapshot`, `take_changes`, `mark_clean`, `load_objects`, `LoadReport`, `META_UID`, `META_KIND` | Objets ↔ données persistées (+ objet « meta » : horloge, prochain uid) |
| `ground` | `crates/building/src/ground.rs` | trait `GroundEditor`, `HeightGrid`, `dig_falloff`, `ground_edits`, `replay_ground_edits` | Creuser : modifications rejouables ; `se_terrain::Terrain` l'implémente (creuser = `apply_dig`, remblayer = pinceau relever) |
| `growth` | `crates/building/src/growth.rs` | `advance_growth`, `stage_at` | Croissance des plantes, repousse des souches (déterministe, `BuildClock`) |
| `visual` | `crates/building/src/visual.rs` | `visual_of`, `piece_visual`, `refresh_visual`, `blocks_ground`, `cube_glb`, `CUBE_MODEL` | `Transform3d` + `Model3d` (cube `assets/models/building/cube.glb` teinté) dérivés, non persistés ; `NavObstacle` ajouté aux murs, fenêtres, portes fermées du rez-de-chaussée, meubles au sol et arbres debout (les PNJ les contournent) |
| `catalog` | `crates/building/src/catalog.rs` | `piece_cost`, `furniture`, `FURNITURE`, `plant`, `PLANTS`, `tree`, `TREES`, `WOOD`, `STONE` | Coûts, meubles (bed, table, chair, chest, lamp, shelf, sofa), plantes (radis, carotte, ble), arbres (chene, pin, bouleau) |
Tests : `crates/building/tests/world.rs` (soutien, rotation, démolition, meubles, creuser + rejeu, croissance, abattage → souche → repousse, permissions, undo, rechargement identique), `crates/mcp/tests/building_tools.rs` (tout par MCP, refus lisibles, confirmation, undo). Validation : `crates/server/tests/building_restart.rs`.
### installer (`installer`, binaire `simpleengine-setup`) — installeur du moteur
Doc : `docs/installeur.md`. Construit par `scripts/package-installer.ps1` / `.sh`, publié par `.github/workflows/release.yml`.
| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/installer/src/lib.rs` | `PRODUCT`, `PUBLISHER`, `GITHUB_REPO`, `SETUP_VERSION`, `ICON_PNG`, `ICON_ICO`, `current_target`, `setup_exe_name`, `Result`, `SetupError` | Constantes du produit, icône officielle (kit `assets/branding/`) |
| `payload` | `crates/installer/src/payload.rs` | `Payload` (`from_exe`, `from_zip`, `open_file`), `PayloadManifest` (`size_of`, `default_components`, `resolve_components`), `Component`, `FileEntry`, `find_footer`, `program_len`, `check_relative`, `RangeReader`, `FOOTER_MAGIC`, `MANIFEST_VERSION` | Charge utile zip collée au bout de l'exe (pied 24 octets) ou archive portable |
| `install` | `crates/installer/src/install.rs` | `install`, `InstallRequest`, `InstallReport`, `Progress`, `verify`, `repair`, `remove_version`, `remove_all_files`, `installed_manifest`, `sha256_reader`, `hex` | Extraction vérifiée (SHA-256) dans `versions/X.partial` puis renommage |
| `state` | `crates/installer/src/state.rs` | `InstallState` (`load`, `save`, `current_version`, `find`, `upsert`, `current_exe`), `InstalledVersion`, `SystemOptions`, `Channel`, `default_root`, `detect_root`, `human_size`, `total_size` | `install.json` à la racine de l'installation |
| `pack` | `crates/installer/src/pack.rs` | `pack`, `PackRequest`, `PackOutput`, `build_manifest`, `write_payload_zip`, `write_setup`, `copy_program`, `standard_components`, `component_for`, `list_files` | Fabrique l'installeur et l'archive portable |
| `releases` | `crates/installer/src/releases.rs` | `Release` (`version`, `summary`, `date_fr`, `asset`, `portable_name`, `sources_url`), `Asset`, `fetch_releases`, `parse_releases`, `for_channel`, `update_for`, `download_portable`, `parse_sums` | API GitHub releases, téléchargement vérifié par `SHA256SUMS.txt` |
| `system` | `crates/installer/src/system.rs` | `integrate`, `unintegrate`, `launch`, `open_url`, `pick_folder`, `clipboard_text`, `schedule_self_delete`, `project_dir_for`, `UNINSTALL_KEY`, `PROG_ID` | Raccourcis (icône officielle écrite dans le dossier d'installation), registre HKCU (PowerShell), `.desktop` Linux, `.seproj` |
| `version` | `crates/installer/src/version.rs` | `Version` (`parse`, `is_prerelease`), `is_newer` | Comparaison semver |
| `ui::paint` | `crates/installer/src/ui/paint.rs` | `Painter` (formes, `text`, `image`, `logo`, `glow`, `shadow`, `to_rgba`), `Fonts`, `Weight` (dont `Brand` = Chakra Petch), `R`, `decode_image` | Rendu logiciel `tiny-skia` + texte `ab_glyph` |
| `ui::model` | `crates/installer/src/ui/model.rs` | `Model`, `Screen`, `Action`, `Work`, `ComponentRow`, `RowState`, `Fetch`, `Confirm`, `SysToggle` | État de l'interface, sans effet de bord |
| `ui::screens` | `crates/installer/src/ui/screens.rs` | `draw`, `Frame`, `Pointer`, `Slides`, `Kind`, `Icon`, `draw_icon`, `draw_logo`, `draw_wordmark`, `wordmark_width`, `is_drag_zone`, `wrap`, `render_rgba` | Écrans Braise, Atelier, Hub, options, confirmation |
| `ui::app` | `crates/installer/src/ui/app.rs` | `run`, `Msg`, `uninstall_confirm`, `uninstall_everything` | Fenêtre `winit` + `softbuffer`, tâches de fond |
| `ui::demo` | `crates/installer/src/ui/demo.rs` | `model`, `SCREENS` | Modèles de démonstration (`--screenshot`, tests) |
Tests : `crates/installer/tests/install.rs` (empaquetage → installation → vérification → réparation → côte à côte → désinstallation, archive corrompue refusée, annulation), `crates/installer/tests/screens.rs` (rendu des 6 écrans, clics → actions).

### store (`se_store`) — phase 62

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `catalog` | `crates/store/src/catalog.rs` | `StoreCatalog` (`from_json`, `load`, `load_or_default`, `to_json`, `validate`, `item`, `ids`, `categories`, `upsert`), `StoreItem` (`new`, `closed_reason`), `Currency`, `LimitedOffer`, `RealMoneySku`, `STORE_VERSION`, `STORE_EXTENSION` | Catalogue `.sestore` (JSON versionné) : offres (l'`id` est celui de l'objet du gameplay reçu), catégories, prix en pièces, offres limitées (fenêtre de dates, maximum par joueur), produits en argent réel décrits |
| `purchase` | `crates/store/src/purchase.rs` | `PurchaseOrder` (`new`), `Receipt`, `plan_purchase`, `purchase`, `unix_now` | Décision du serveur dans une transaction du gameplay (`se_gameplay::Tx`) : pièces débitées de `Wallet`, objet donné dans `Inventory`, grand livre tenu (audit exact), `Command::Batch` annulable et journalisée ; refus lisibles (« solde 30, prix 50 ») |
| `real_money` | `crates/store/src/real_money.rs` | `RealMoneyGate` (`enabled` = `false`, `start_purchase` → `RealMoneyDisabled`) | Aucun paiement réel sans l'accord de Thomas |
| `error` | `crates/store/src/error.rs` | `StoreError` | Erreurs lisibles |

Test : `crates/store/tests/purchase.rs` (refus puis achat, audit de l'économie, undo, offre limitée, argent réel refusé). Catalogue de démo : `assets/store.sestore`. Créditer des pièces : service du gameplay `wallet.grant` (outil MCP `wallet_grant`).

### community (`se_community`) — phase 62

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| racine | `crates/community/src/lib.rs` | `fetch_text`, `unix_now` | Lecture d'un fichier ou d'une URL `http(s)://` (délai 5 s) |
| `news` | `crates/community/src/news.rs` | `NewsFeed` (`load`, `from_json`, `save`, `post`), `NewsItem`, `NEWS_FILE`, `NEWS_VERSION` | Fil d'actualités |
| `manifest` | `crates/community/src/manifest.rs` | `LauncherManifest` (`load`, `from_json`, `check`), `VersionStatus` (`label`), `compare_versions`, `LAUNCHER_MANIFEST_FILE` | Dernière version / version minimale (« Mets à jour via Steam ») |
| `error` | `crates/community/src/error.rs` | `CommunityError` | Erreurs lisibles |

Liste de serveurs : serveur maître de la phase 37 (`se_lobby::MasterClient`). Modération : administration de la phase 39 (`se_admin`, outils `admin_*`, `list_reports`). Données de démo : `assets/community/{news,launcher}.json`.

### launcher (binaire `launcher`) — phase 62

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `lib` | `crates/launcher/src/lib.rs` | `LauncherState` (`new`, `refresh`, `selected_server`, `can_play`), `DataSource` (`news`, `manifest`, `master`, `servers`, `filter`), `LauncherView` (`new`, `build`, `handle`, `ui_size`, champs `ui`, `status`), `LauncherAction`, `play_command` | État sans fenêtre + UI `se_ui` (thème Forge) |
| `main` | `crates/launcher/src/main.rs` | `main()` | `cargo run -p launcher -- [--master URL] [--game NOM] [--news F\|URL] [--manifest F\|URL] [--servers F\|URL] [--client EXE] [--name N] [--installed V] [--headless] [--screenshot F.png] [--size LxH]` ; Jouer lance `client --connect ip:port --name N` |

Test : `crates/launcher/tests/launcher.rs` (vrai serveur maître, serveur plein refusé, choix à la souris, Jouer, version trop ancienne, serveur maître injoignable).
### mods (`se_mods`) — phases 86-90 (Greffe)

| Module | Fichier | Éléments publics | Rôle |
|---|---|---|---|
| `manifest` | `crates/mods/src/manifest.rs` | `ModManifest` (`new`, `from_toml`, `load`, `to_toml`, `semver`, `check_compat`), `ModCompat`, `ModPermissions`, `ModSide`, `ModSideSection`, `ModSignature`, `is_valid_id`, `lenient_version`, `KNOWN_PERMISSIONS`, `MOD_MANIFEST`, `MOD_EXTENSION`, `MOD_FORMAT_VERSION` | `mod.toml` : id `auteur.nom`, semver, licence (CC-BY-4.0 par défaut), compatibilité jeu/moteur, dépendances, permissions, côté, signature |
| `package` | `crates/mods/src/package.rs` | `ModPackage` (`open`, `id`, `files`), `SignatureState`, `files_hash`, `list_mod_files`, `generate_key`, `sign_mod`, `verify`, `write_semod` | Dossier ou archive `.semod` (extraite une fois dans le cache), empreinte SHA-256 des fichiers, signature ed25519 de l'auteur |
| `order` | `crates/mods/src/order.rs` | `load_order`, `LoadOrder` (`ids`, `depends_on`, `related`) | Ordre par dépendances seulement (tri topologique, égalités par id), versions vérifiées, boucles nommées |
| `patch` | `crates/mods/src/patch.rs` | `merge_patch` (RFC 7386 + tableaux fusionnés par `id`, `_remove`), `json_patch` (RFC 6902), `diff_paths`, `overlaps`, `escape_token`, `toml_to_json`, `json_to_toml` | Patchs de données, TOML par le même arbre |
| `vfs` | `crates/mods/src/vfs.rs` | `activate`, `find_mods`, `GameInfo` (`from_project`), `LoadPolicy`, `ModsActivation` (`summary`), `ModLayer`, `RefusedMod`, `MERGE_PATCH_SUFFIX`, `JSON_PATCH_SUFFIX` | Couches sur les assets du `.sepak` (intact) : `assets/` ajoute ou remplace (assets remplaçables seulement), `patches/<f>.patch` / `.jsonpatch` (données moddables, composants moddables), conflits entre mods sans lien = lancement bloqué ; vue écrite une fois dans le cache |
| `error` | `crates/mods/src/error.rs` | `ModError` | Chaque erreur nomme le mod, le fichier et ce qui est permis |

Client : `GameSource::apply_mods` (`crates/client/src/game.rs`). Éditeur : panneau « Mods » (`crates/editor/src/panels/mods.rs`). Tests : unitaires du crate, `crates/mcp/src/mods.rs`, **validation** `crates/client/tests/mods.rs` (jeu de démo compilé avec `[mods]` : voiture ajoutée par JSON Patch + texture remplacée, `.sepak` identique octet pour octet, mod qui remplace la scène refusé, kit de mod exporté).
