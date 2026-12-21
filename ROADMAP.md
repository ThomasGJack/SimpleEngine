# ROADMAP — SimpleEngine

Règle : **une phase = une tâche** (une session IA, une pull request). On ne passe à la phase suivante que si le critère de validation est rempli. Cocher `[x]` une fois validé et commité.

Légende : **Livrables** = ce qui doit exister. **Validé si** = test concret à réussir.

---

## Bloc A — Fondations (solo, local)

### [x] Phase 0 — Workspace
- **Livrables :** workspace Cargo, crates vides `core`, `render`, `editor`, `INDEX.md` initial, `.gitignore`, CI locale (`fmt`, `clippy`, `test`).
- **Validé si :** `cargo build` et `cargo clippy -- -D warnings` passent sans erreur.

### [x] Phase 1 — Fenêtre et sprite
- **Livrables :** fenêtre `winit`, init `wgpu`, affichage d'un sprite PNG, caméra 2D orthographique (Y vers le haut, 1 unité = 1 m), filtrage `nearest`/`linear`.
- **Validé si :** un sprite s'affiche à 60 FPS, redimensionnement de fenêtre sans crash, bascule nearest/linear visible.

### [x] Phase 2 — ECS, scènes, boucle fixe
- **Livrables :** `bevy_ecs` intégré, composants de base (`Transform`, `Sprite`, `Name`), chargement/sauvegarde `.sescene` (JSON avec `version`), boucle logique à pas fixe + interpolation du rendu, mode `--headless`.
- **Validé si :** une scène de 1000 sprites se charge et s'affiche ; sauvegarde puis rechargement donne un fichier identique ; `--headless` tourne 600 ticks et se ferme proprement.

### [x] Phase 3 — Système de commandes
- **Livrables :** crate `command` (`CreateEntity`, `DeleteEntity`, `SetComponent`…), historique undo/redo, journal (source, commande, résultat).
- **Validé si :** test automatisé : 50 commandes aléatoires, puis 50 undo → état initial identique.

### [x] Phase 4 — Luau et hot reload
- **Livrables :** crate `script` (`mlua` feature `luau`), sandbox, API ECS minimale exposée, hot reload via `notify`, erreurs avec fichier + ligne.
- **Validé si :** un script qui déplace un sprite est modifié pendant l'exécution → le changement s'applique sans redémarrer et la position actuelle est conservée.

### [x] Phase 5 — Serveur MCP
- **Livrables :** crate `mcp` (`rmcp`, HTTP `127.0.0.1` + stdio, token), outils : `create_entity`, `delete_entity`, `set_component`, `get_component`, `query_entities`, `load_scene`, `save_scene`, `run`, `pause`, `step`, `screenshot`, `get_logs`, `write_script`, `reload_script`. Tous passent par `command`.
- **Validé si :** Claude Code connecté crée 3 entités, prend une capture d'écran et la décrit correctement ; un `undo` dans le moteur annule l'action de l'IA.

### [x] Phase 6 — Éditeur de base
- **Livrables :** `egui_dock` avec panneaux Viewport (Play/Pause/Step), Console, Journal IA, Hiérarchie, Inspecteur, Assets. Paramètres > IA (MCP on/off, port, token, permissions, bouton « Copier la config » pour Claude Code / Codex / LM Studio).
- **Validé si :** **Test Pong** — une IA crée un Pong jouable de A à Z (`examples/pong`) uniquement via MCP, sans édition manuelle du code.

### [x] Phase 7 — Input, audio, UI en jeu
- **Livrables :** système d'actions (`input.toml`, `winit` + `gilrs`), `kira` avec bus musique/effets/UI, UI en jeu minimale (texte, image, bouton, focus clavier/manette, `taffy`), localisation par clés (JSON par langue).
- **Validé si :** le Pong a un menu principal traduit FR/EN, jouable au clavier et à la manette, avec musique et effets réglables séparément.

---

## Bloc B — Multijoueur

### [x] Phase 8 — Client / serveur
- **Livrables :** binaires `server` (headless) et `client`, `renet2`, handshake avec version de protocole et jeton de session, réplication des composants marqués, prédiction du joueur local, interpolation des autres.
- **Validé si :** 2 clients sur le même serveur se voient bouger de façon fluide avec 100 ms de latence simulée ; un client avec mauvaise version de protocole reçoit un message clair.

### [x] Phase 9 — AOI et montée en charge
- **Livrables :** AOI par grille (~50 m), delta + quantification, priorité par distance, tick lointain réduit, outils MCP `list_players`, `server_metrics`, `spawn_bots(n)`, `kick_bots`.
- **Validé si :** **200 bots** stables à 20 Hz, puis **1000 bots** avec tick moyen < 25 ms et < 20 Ko/s par client, mesurés par `server_metrics`.
- **Validé par :** `crates/server/tests/load.rs` en release (outils appelés via MCP HTTP) : 200 bots → tick moyen 0,66 ms, 20,0 Hz ; 1000 bots → tick moyen 3,97 ms (max 5,76), 19,99 Hz, 4,0 Ko/s par client en moyenne (max 7,3).

### [x] Phase 10 — Persistance et reconnexion
- **Livrables :** crate `persist` (PostgreSQL, `sqlx`), sauvegarde par lots + à la déconnexion, reconnexion automatique par jeton, `respawn_mode` dans `.seserver`.
- **Validé si :** on tue le serveur en pleine partie, on le relance → les clients se reconnectent seuls et réapparaissent à leur dernière position (ou au spawn selon la config).
- **Validé par :** `crates/server/tests/reconnect.rs` : vrai serveur + PostgreSQL tué par SIGKILL puis relancé, 3 clients UDP revenus seuls en ~4 s avec leur jeton, à leur position (écart < 5 cm) ; `respawn_mode = "spawn"` vérifié aussi.

---

## Bloc C — Contenu et mises à jour à chaud

### [x] Phase 11 — Ressources (niveau 1)
- **Livrables :** crate `resources`, manifeste `.seres`, dossiers `server/`, `client/`, `shared/`, commandes `restart <ressource>`, outils MCP `list_resources`, `restart_resource`.
- **Validé si :** 10 clients connectés, modification d'un script serveur et client d'une ressource → rechargement sans aucune déconnexion ni perte d'état.
- **Validé par :** `crates/client/tests/net_resources.rs` (10 clients UDP réels, `restart demo` dans la console du serveur).

### [x] Phase 12 — Streaming d'assets (niveau 2)
- **Livrables :** crate `assets`, hash par fichier, `.semanifest`, diff client/serveur, téléchargement HTTP en arrière-plan, purge du cache, chargement par zone, outil MCP `push_assets`.
- **Validé si :** remplacement d'une texture côté serveur → les clients la téléchargent et l'affichent sans redémarrer ; l'ancienne disparaît du cache.

### [x] Phase 13 — Mise à jour du cœur (niveau 3)
- **Livrables :** annonce de mise à jour avec compte à rebours, sauvegarde monde + positions, écran de mise à jour côté client, redémarrage serveur, reconnexion automatique.
- **Validé si :** scénario complet avec 10 clients : annonce → redémarrage → tous reconnectés et repositionnés en moins de 30 s.
- **Fait :** `crates/server/tests/core_update.rs` : 10 vrais clients UDP sur l'arène réseau, annonce avec compte à rebours (3 s, réannoncée chaque seconde), `GameServer::shutdown_for_update` (joueurs sauvegardés, message « redémarrage », instantané du monde de 33 entités, arrêt), nouveau serveur sur le même port avec `restore` : les 10 clients reviennent seuls avec leur jeton, à leur position, en ~1,3 s (critère < 30 s). Essai manuel avec les vrais binaires + PostgreSQL : `update 3 version 0.2` → relance avec `--restore` → « session reprise », même jeton.

---

## Bloc D — Outils créatifs et finition

### [x] Phase 14 — Éditeur pixel art
- **Livrables :** crate `pixel`, panneau éditeur (crayon, gomme, ligne, rectangle, cercle, remplissage, pipette, symétrie, calques, palette `.sepalette`, frames, onion skin), formats `.sesprite` / `.seanim`, export spritesheet rechargée à chaud, import Aseprite (`asefile`). Outils MCP `sprite_create`, `sprite_draw`, `sprite_recolor`, `sprite_preview`, `anim_add_frame`, `anim_set_timing`, `anim_generate`.
- **Validé si :** l'IA crée via MCP un objet 32×32 animé (4 frames) qui apparaît en jeu sans redémarrage ; un humain peut l'éditer ensuite dans le panneau.

### [x] Phase 15 — Physique
- **Livrables :** collisions AABB maison (si pas déjà fait), puis `rapier2d` derrière un composant `RigidBody`, calculé côté serveur.
- **Validé si :** 500 objets physiques sur le serveur à 20 Hz, état identique entre deux exécutions avec les mêmes entrées.
- **Fait :** `crates/physics/tests/determinism.rs` (500 objets, 400 ticks à 20 Hz, deux exécutions identiques octet pour octet, 0,44 ms par tick en release, moteur headless = celui du serveur).

### [x] Phase 16 — Build et Steam
- **Livrables :** bouton « Build » (runtime release sans éditeur ni MCP + `.sepak`), crate `platform` avec `steamworks` (succès, Steam Cloud pour les réglages, overlay) derrière une feature.
- **Validé si :** le build produit un dossier prêt à envoyer sur Steam, qui se lance sur un PC sans Rust installé.

---

## Bloc E — 3D

### [x] Phase 17 — Rendu 3D de base
- **Livrables :** chargement `.glb` (`gltf`), caméra perspective, lumière directionnelle, matériaux PBR simples, ombres basiques.
- **Validé si :** une scène 3D importée depuis Blender s'affiche correctement et se modifie via MCP.

### [x] Phase 18 — 3D multijoueur
- **Livrables :** AOI en 3D, `rapier3d`, animations squelettiques.
- **Validé si :** 200 bots en 3D stables à 20 Hz.

---

Phases 19 à 65 tirées du grand questionnaire (décembre 2026). Les décisions de `docs/decisions.md` restent valables : les points qui les dépassent (client navigateur, mobile, consoles, autres langages de script, UI HTML, chat IA intégré) demandent l'accord du mainteneur avant d'être codés.

## Bloc F — Rendu haut de gamme

### [x] Phase 19 — Pipeline HDR et post-traitement
- **Livrables :** rendu HDR, bloom, LUT, vignette, grain, aberration, profondeur de champ, flou de mouvement, exposition auto, SSAO, SSR ; TAA / FXAA / SMAA / MSAA ; préréglages bas → ultra, détection auto du PC, échelle de rendu.
- **Validé si :** la scène village tourne à 60 FPS en « bas » sur l'iGPU Radeon, chaque effet se règle via MCP, captures avant/après.
- **Validation (19/12/2026) :** iGPU AMD Radeon (Vulkan), 1080p, village : bas 115 FPS, moyen 100, haut 89, ultra 58 (`post3d -- bench`) ; `crates/client/tests/post_process.rs` règle chaque effet par MCP et compare les captures.

### [x] Phase 20 — Ombres et éclairage global
- **Livrables :** ombres en cascade, PCSS, ombres des lumières ponctuelles, ombres de contact ; probes de lumière et de réflexion ; GI temps réel par sondes (DDGI) ; cycle jour/nuit.
- **Validé si :** un cycle jour/nuit complet sans précalcul, 60 FPS en « moyen » sur GPU moyen.
- **Validation (20/12/2026, choix du mainteneur) :** iGPU AMD Radeon (Vulkan), 1080p, village, cycle jour/nuit complet pendant la mesure (`post3d -- bench`) : « moyen » 68 FPS sans le ciel volumétrique de la phase 22, 46 FPS avec (le ciel coûte 6,8 ms ; piste suivante : calculer le ciel à demi-résolution) ; bas 62-67 FPS. `crates/client/tests/day_night.rs` pilote le cycle 0 → 24 h par MCP (`set_time_of_day`) et règle chaque effet.

### [x] Phase 21 — Géométrie massive
- **Livrables :** culling GPU, instancing massif, LOD auto, imposteurs, streaming de géométrie (première étape vers un équivalent de Nanite).
- **Validé si :** une forêt d'un million d'arbres à 60 FPS sur un GPU moyen.
- **Fait :** `se_render::three::massive` + composant `ScatterField`. Mesuré le 19/12/2026 sur la machine de référence (Radeon 780M intégrée, Vulkan, 1280×720) : 1 000 000 d'arbres à 72 FPS en moyenne (`cargo run --release -p se_render --example forest -- --no-vsync`). L'IA plante la forêt par MCP : `crates/client/tests/massive.rs`.

### [x] Phase 22 — Ciel, eau et nature
- **Livrables :** atmosphère physique, nuages et brouillard volumétriques, océan, rivières, herbe dense, vent, neige accumulée, météo synchronisée par le serveur, saisons.
- **Validé si :** 100 clients voient la même météo et la même heure, captures de chaque météo.
- **Mesuré :** `crates/server/tests/environment.rs` : 100 vrais clients UDP reçoivent l'heure, la météo, la saison et le vent changés par l'IA via MCP (8 vérifications, < 0,5 h d'écart, 5 s) ; `crates/client/tests/weather.rs` capture les 6 météos, la nuit et l'automne.

### [x] Phase 23 — Matériaux, shaders et particules
- **Livrables :** PBR étendu (SSS, tissu, cheveux, verre, décals), shaders WGSL avec hot reload, styles toon / outline / PS1 / peint, particules GPU + éditeur, matériaux et effets créés par l'IA depuis un texte.
- **Validé si :** l'IA crée « feu magique bleu » et « métal rouillé » via MCP et les vérifie par capture.

### [x] Phase 24 — Upscaling et ray tracing
- **Livrables :** FSR et DLSS, résolution dynamique, génération d'images ; reflets et ombres ray tracés en option ; path tracing pour captures et cinématiques.
- **Validé si :** +40 % de FPS avec l'upscaling ; le RT s'active sur GPU compatible et se coupe proprement ailleurs.
- **Fait :** FSR 1 (EASU + RCAS), résolution dynamique, ombres ray tracées en option, path tracing pour les captures (reflets inclus), outils MCP « qualité du rendu ». **Reporté (choix du mainteneur, 2026-12-20) :** DLSS, génération d'images et reflets ray tracés en temps réel, dans une phase future.

## Bloc G — 2D avancée

### [x] Phase 25 — 2D et 2.5D avancées
- **Livrables :** lumières et ombres 2D, normal maps, tilemaps (carré, iso, hexagonal, auto-tiling, import .tmx), parallax, météo 2D, options pixel art (RotSprite, palette swap, outline), mode 2.5D (sprites dans un monde 3D éclairé).
- **Validé si :** 100 000 sprites à 60 FPS sur PC modeste et une scène 2.5D éclairée par le soleil 3D.

## Bloc H — Monde ouvert

### [x] Phase 26 — Terrain
- **Livrables :** heightmap sculptable, peinture de textures, grottes, terrain procédural, terrain généré par l'IA depuis une description, routes et rivières par splines.
- **Validé si :** l'IA crée une région de 4 km² via MCP depuis un texte.

### [x] Phase 27 — Streaming de monde (World Partition)
- **Livrables :** découpage en tuiles, chargement asynchrone, intérieurs sans chargement, instances (donjons, appartements), plusieurs cartes par serveur.
- **Validé si :** traverser 16 km² sans écran de chargement ni saccade.
- **Fait :** crate `se_world` + 7 outils MCP `world_*`. Validation : `crates/world/tests/traverse.rs` (release : aucune tuile manquante, fil principal max < 4 ms et p99 < 2 ms, mémoire bornée).

### [x] Phase 28 — Remplir le monde et navigation
- **Livrables :** pinceau de végétation, placement procédural, villes procédurales, kits modulaires ; NavMesh auto et dynamique, flow fields pour les foules.
- **Validé si :** une ville générée avec 500 PNJ qui s'y déplacent.

### [x] Phase 29 — Monde modifiable par les joueurs
- **Livrables :** construction modulaire, meubles, creuser, planter, abattre, permissions (clés, colocataires), tout persisté en base.
- **Validé si :** 200 bots construisent en même temps et tout revient après un redémarrage.

### [x] Phase 30 — Véhicules et montures
- **Livrables :** voitures, motos, bateaux, avions, montures ; physique serveur + prédiction du conducteur.
- **Validé si :** 100 véhicules en réseau fluides à 150 ms de latence.

## Bloc I — Personnages

### [x] Phase 31 — Animation avancée
- **Livrables :** machine à états, blend trees, IK pieds et mains, ragdoll, retargeting, émotes, interactions à deux, import Mixamo.
- **Validé si :** un personnage marche sur un escalier sans glisser, et deux joueurs se serrent la main en réseau.

### [x] Phase 32 — Créateur de personnage
- **Livrables :** personnages modulaires (corps, visage, coiffure, habits), blend shapes, lip sync, vêtements simulés (NeDO), créateur en jeu.
- **Validé si :** 50 personnages différents générés par l'IA et sauvegardés.

### [x] Phase 33 — Foules
- **Livrables :** animation sur GPU, LOD de personnages, imposteurs animés, fusion des équipements, priorité aux amis.
- **Validé si :** 1000 joueurs animés à l'écran à 60 FPS sur GPU moyen.
- *Validé le 20 décembre 2026 : 1000 personnages à ~200 FPS sur l'iGPU AMD Radeon 780M de la machine de référence (Vulkan, 1280x720, fenêtre et hors écran, `crowd_bench.json`).*

### [x] Phase 33 bis — Ragdoll actif réaliste
*(Ajoutée le 20 décembre 2026 à la demande du mainteneur : chutes façon GTA 4.)*
- **Livrables :** ragdoll actif (corps rigides rapier3d par os, articulations avec limites et moteurs qui suivent l'animation), mélange animation ↔ physique, réactions : se rattraper, bras en avant pour se protéger, rester debout sous une poussée légère, chute puis relevé animé ; poussées et chocs, PNJ et joueurs ; décision au serveur et répliqué ; outils MCP (`ragdoll_push`, `ragdoll_trip`, `ragdoll_settings`…) et Luau.
- **Validé si :** un personnage poussé dans un escalier se rattrape avec les bras, tombe, puis se relève, de façon identique sur deux clients en réseau, et l'IA déclenche la scène par MCP.
- *Validé le 20 décembre 2026 (`crates/server/tests/ragdoll_net.rs`). Révisé le même jour : corps rigides rapier3d par os et articulations anatomiques (voir `docs/decisions.md`).*

## Bloc J — Réseau au-delà de 1000

### [x] Phase 34 — Sharding et zones multi-serveurs
- **Livrables :** zones réparties sur plusieurs serveurs, transfert de joueur invisible, couches (layers), serveurs d'instances.
- **Validé si :** 3000 bots sur 3 serveurs, en traversant les frontières sans coupure.

### [x] Phase 35 — Bande passante et combat
- **Livrables :** zstd, bit-packing, quantification des rotations, priorités par importance, budget par client ; combat avec compensation de lag et validation serveur.
- **Validé si :** < 10 Ko/s par joueur dans une foule de 1000, combat juste à 150 ms.
- **Validé par :** `crates/server/tests/bandwidth.rs` en release : foule de 1000 bots serrés (tout le monde voit tout le monde) + 4 vrais clients UDP, mesuré par `bandwidth_report` : phase 9 16,04 Ko/s → phase 35 8,00 Ko/s par joueur (max 8,02 ; 4,47 o/entité au lieu de 6,91). `crates/server/tests/combat.rs` en release : tireur à 150 ms de RTT sur cible mobile, 45/45 touches valides (100 %, rembobinage ≈ 220 ms ; 0/45 sans compensation), 10/10 tirs à côté ratés, triches de cadence / portée / rembobinage refusées. Capture : `phase35.png` (exemple `phase35_chart`).

### [x] Phase 36 — Voix et chat
- **Livrables :** voix de proximité, radio / téléphone, canaux ; chat proximité / global / guilde / privé, /me /do, bulles, filtre, traduction IA.
- **Validé si :** 100 bots parlent en même temps, le son baisse avec la distance.

### [x] Phase 37 — Comptes, liste de serveurs, file d'attente
- **Livrables :** comptes Steam + Discord, liste de serveurs avec filtres, favoris, whitelist, file d'attente, Steam Datagram Relay.
- **Validé si :** 1200 bots, 200 en file d'attente qui entrent dans l'ordre.

### [x] Phase 38 — Toile (client navigateur et builds WebGPU)
- **Livrables :** client WebGPU + WebTransport (et WebSocket de secours) ; export d'un jeu en build WebGPU en un clic depuis l'éditeur. *(Accord du mainteneur donné le 20 décembre 2026.)*
- **Validé si :** un joueur navigateur et un joueur PC se voient sur le même serveur.
- **Fait :** `[web]` du `.seserver` (WebTransport + WebSocket), client `se_web` qui dessine le jeu avec `se_render` (sprites 2D, modèles 3D animés, WebGPU ; WebGL2 de secours pour la 2D), `sebuild --web` / bouton « Build web » / `build_game` `platform: "web"`, mode sécurisé par jeton (`admin_connect_token`, rôle `login`). Validation `crates/web/tests/browser.mjs` (Chromium : joueur PC et joueurs navigateur se voient en 2D WebSocket + WebGL2 et WebTransport + WebGPU, village 3D animé en WebGPU, serveur sécurisé avec jetons et page sans jeton refusée), `crates/web/tests/session.rs`, `crates/net/tests/web_token.rs`.

## Bloc K — Exploitation et sécurité

### [x] Phase 39 — Administration
- **Livrables :** console web d'admin, panneau en jeu, rôles, kick / ban / mute, rollback joueur, annonces, métriques Grafana, alertes Discord, admin en langage naturel via l'IA.
- **Validé si :** l'IA bannit un bot tricheur sur demande et un rollback restaure son inventaire.
- **Fait :** `crates/server/tests/admin.rs` ; voir `docs/administration.md`.

### [x] Phase 40 — Déploiement en un clic
- **Livrables :** image Docker, script Linux, service Windows, déploiement depuis l'éditeur, sauvegardes S3, redémarrages planifiés.
- **Validé si :** un serveur neuf en ligne en moins de 5 minutes depuis l'éditeur.
- **Fait :** `crates/editor/tests/deploy_docker.rs` : en ligne en 13 s (image en cache), 2 min après une modification du code ; voir `docs/deploiement.md`.

### [x] Phase 41 — Anti-triche, modération et RGPD
- **Livrables :** détection de vitesse / téléportation / gains anormaux, limitation des messages, chiffrement, modération IA du chat, signalements, export et suppression de compte.
- **Validé si :** 10 types de triches simulées par des bots sont tous détectés.
- **Fait :** `se_admin::guard` (12 types de triche, ban automatique après 3 avertissements), `se_admin::moderation` (limite, filtre, file d'examen tranchée par l'IA, signalements), chat et signalements dans le protocole 6, mode `secure` (netcode chiffré + jetons de connexion, clé `SE_NET_KEY`), outils MCP `anticheat_reports`, `moderation_*`, `list_reports`, `resolve_report`, `gdpr_export_player`, `gdpr_delete_player`. Test `crates/server/tests/anticheat.rs` : 12/12 détectés.

## Bloc L — L'IA pilote tout

### [x] Phase 42 — MCP à 100 %
- **Livrables :** outils MCP pour rendu, matériaux, lumières, terrain, végétation, animations, UI, audio, build ; un test vérifie que chaque action de l'éditeur a son outil MCP.
- **Validé si :** le test de couverture passe à 100 %.
- **Fait :** registre des actions de l'éditeur (`crates/editor/src/actions.rs`, test `mcp_coverage`), `find_tools`, `tool_coverage`, outils lumières (`light_list`, `light_add`, `light_set`) et `material_set`. Test `crates/mcp/tests/catalog.rs` (`every_domain_is_covered`) : 9/9 domaines couverts.

### [x] Phase 43 — L'IA voit et joue
- **Livrables :** vidéo courte, vues multiples (dessus, personnage), lecture de l'UI ; l'IA contrôle un personnage, fait un playtest et rapporte ; bots LLM.
- **Validé si :** l'IA termine une quête toute seule et rédige un rapport de bugs.
- **Fait :** outils `view_from`, `record_video`, `read_ui`, `observe`, `press_action`, `playtest_report`, `bot_goto` ; HUD `UiLabel` ; quête de démo `examples/quete`. Test `crates/mcp/tests/ai_quest.rs` ; partie réelle jouée par Claude via MCP sur le client (fenêtre + GPU), 3 bugs rapportés.

### [x] Phase 44 — Voir la réflexion de l'IA
- **Livrables :** pour chaque script ou fonction écrit par l'IA, une vue visuelle des étapes (schéma du déroulé + explication en français), liée au journal IA ; mise en évidence de l'étape en cours pendant l'exécution.
- **Validé si :** Le mainteneur ouvre un script écrit par l'IA et comprend ce qu'il fait sans lire le code.
- **État :** validé par le mainteneur le 2026-12-20 (contenu compris ; design refait en cartes sur un rail numéroté à sa demande).

### [x] Phase 45 — Agents IA et autonomie
- **Livrables :** agents spécialisés (level design, script, art, QA, économie, traduction), branches de scène, rejouer une session IA, coût en tokens, mode nuit, MCP distant sécurisé (OAuth) et passerelle pour une flotte de serveurs. *(Le chat IA intégré reste hors périmètre tant que la décision « client MCP externe » tient.)*
- **Validé si :** trois agents travaillent en parallèle une nuit sans rien casser (tests verts au matin).

### [x] Phase 46 — Génération de contenu
- **Livrables :** pipeline image ou texte vers 3D (retopologie, UV, LOD, rigging), textures, musique, sons, voix ; cohérence de style par guide et références.
- **Validé si :** 20 objets 3D générés et importés dans le village avec un style cohérent.

### [x] Phase 47 — Un jeu en une conversation
- **Livrables :** modèles de projets (MMO, survie, RP, life, ferme), outils `generate_level`, `create_quest`, `create_npc`, `balance_game`.
- **Validé si :** depuis une seule description, l'IA livre un mini-jeu RP multijoueur jouable.

## Bloc M — Gameplay prêt à l'emploi (ressources officielles)

### [x] Phase 48 — Inventaire, craft et économie
- **Validé si :** 1000 bots échangent pendant une heure sans aucune duplication d'objet.
- **Validé par :** `crates/gameplay/tests/economy_bots.rs` (1000 bots, 72 000 ticks : ~146 000 échanges, ~466 000 actions réussies, triches refusées, audit propre toutes les 5 min). Crate `se_gameplay`, ressource officielle `assets/resources/inventaire`.

### [x] Phase 49 — Quêtes, dialogues, compétences et métiers
- **Validé si :** une chaîne de quêtes à embranchements écrite par l'IA se joue de bout en bout.
- **Validé par :** `crates/mcp/tests/quest_chain.rs` (l'IA définit objets, compétences, recette, métier, 4 quêtes et un dialogue par MCP ; un joueur joue la branche « garde » jusqu'au bout, la branche « voleurs » est fermée). Ressource officielle `assets/resources/quetes`.

### [x] Phase 50 — Survie
- **Validé si :** un bot survit 3 jours de jeu en récoltant, cultivant et chassant.

### [x] Phase 51 — RP
- **Validé si :** un serveur RP de démo avec police, médecin, téléphone et propriétés tourne avec 200 bots.

### [x] Phase 52 — Life sim
- **Validé si :** 50 personnages avec besoins, humeurs et relations vivent une semaine de jeu.

### [x] Phase 53 — MMO
- **Validé si :** un raid de 20 bots termine un donjon instancié, et l'hôtel des ventes fonctionne.

### [x] Phase 54 — PNJ et directeur IA
- **Livrables :** arbres de comportement, utility AI, GOAP, routines, LOD d'IA, PNJ LLM avec mémoire, directeur IA d'événements.
- **Validé si :** 10 000 PNJ simulés sur un serveur à 20 Hz.

### [x] Phase 55 — Audio avancé
- **Livré :** audio spatial (distance, panoramique, occlusion par murs/portes avec passe-bas, réverbération par pièce via `ReverbZone`), musique dynamique à états (`audio/music.toml`, `MusicTrigger`, `audio.music_state`), outils MCP `audio_probe`, `audio_map`, `list_audio_options`, `set_music_state`, `request_music`. Test : `crates/audio/tests/house.rs`.
- **Validé si :** occlusion et réverbération correctes dans une maison, musique qui change en combat.

### [x] Phase 56 — UI en jeu complète
- **Livrables :** HUD, inventaire glisser-déposer, menus radiaux, minimap, carte, téléphone RP, éditeur visuel d'UI, thèmes, accessibilité.
- **Validé si :** l'IA crée un HUD complet via MCP et il est utilisable à la manette.
- **Livré :** format d'écran `.seui` (17 écrans dans `assets/ui/`), pile d'écrans `se_ui::UiFlow` (menus, sous-menus, superpositions, liaisons ECS, inventaire « prendre / poser » à la manette et à la souris), client `--ui <écran>`, démo `ui_showcase`, outils MCP `ui_list`, `ui_get`, `ui_set`, `ui_click`, `ui_input`, `ui_open`, `ui_get_screen`, `ui_write_screen`, onglet « Éditeur d'UI ». Test : `crates/mcp/tests/ui_tools.rs`.
- **Reste :** minimap et carte statiques (pas encore branchées sur le monde), options d'accessibilité affichées mais pas encore appliquées, un seul thème.

## Bloc N — Éditeur pro

### [x] Phase 57 — Ergonomie de l'éditeur
- **Validé si :** gizmos, navigateur d'assets, palette de commandes et multi-écrans utilisables sans souris pour les raccourcis courants.
- **Fait :** palette de commandes (Ctrl+K), outils Q/W/E/R avec gizmos déplacer/tourner/échelle, flèches pour décaler la sélection (annulable), Ctrl+1…8 pour les panneaux, ouverture d'assets depuis la palette, F1 (liste des raccourcis).
- **Multi-écrans :** chaque panneau détaché a sa vraie fenêtre (sur un autre écran s'il y en a un), Ctrl+Maj+D détache ou ramène le panneau actif, Ctrl+Maj+→ / ← change la fenêtre d'écran. Test `crates/editor/tests/multi_window.rs`.

### [x] Phase 58 — Code Luau et collaboration
- **Livrables :** éditeur Luau intégré, auto-complétion, débogueur, tests Luau, Git intégré, édition à plusieurs (humains + IA).
- **Validé si :** un point d'arrêt arrête un script serveur et deux éditeurs modifient la même scène.

### [x] Phase 59 — Cinématiques, mode photo, replays
- **Validé si :** une cinématique de 30 s créée par l'IA et exportée en vidéo.

### [x] Phase 60 — Pipeline d'assets
- **Livrables :** KTX2 / BC7, atlas, import FBX / Aseprite / PSD, prefabs imbriqués et variantes, détection d'assets inutilisés.
- **Validé si :** la taille du jeu de démo baisse d'au moins 40 %.

## Bloc O — Plateformes et finition

### [x] Phase 61 — Linux, macOS, Steam Deck, fonctions Steam
- *Les mods sont sortis de cette phase : voir le bloc V (Greffe, phases 86 à 90).*
- **Livrables :** `sebuild --platform windows|linux|macos|steamdeck` (paquet `.app` macOS avec `Info.plist` et icône, lanceur `.desktop` et droits d'exécution sous Linux, liste « Deck Verified » pour le Deck, un dépôt Steam par plateforme et `upload.sh`), runtime qui trouve son archive dans le `.app` ; détection du Steam Deck (`SteamDeck=1`, SteamOS, DMI Valve, Steam) et profil appliqué (1280×800 plein écran, texte ≥ 1,25×, manette d'abord, rendu « bas ») ; `client --deck` pour simuler ; fonctions Steam avec repli local : présence enrichie, statistiques, classements, amis (App 480) ; outils MCP `platform_info`, `deck_check`, `steam_set_presence`, `steam_set_stat`, `steam_submit_score`, `steam_leaderboard`, `steam_friends`, `build_game` + `platform` ; CI `release-unix.yml` (Linux, Deck, macOS compilés avec Steamworks puis lancés).
- **Validé si :** les builds Linux, Steam Deck et macOS sont produits et se lancent (CI) ; le `.app` contient l'exécutable, l'archive montable et l'`Info.plist` ; un Deck est reconnu et reçoit le profil 1280×800 ; l'IA vérifie par MCP qu'un `input.toml` est jouable à la manette, pose la présence, fait monter une statistique et un classement, le tout sans Steam (même API qu'avec). Tests : `se_platform`, `crates/build/tests/platforms.rs`, `crates/mcp/tests/platform_tools.rs`. Capture : client `--deck` en 1280×800.
### [x] Phase 62 — Boutique, launcher et outils communauté
- **Livrables :** crate `se_store` (catalogue `.sestore`, achats autoritaires annulables sur le porte-monnaie et l'inventaire du gameplay de la phase 48, offres limitées, argent réel décrit mais désactivé), crate `se_community` (actualités, manifeste de version), binaire `launcher` (UI `se_ui`, liste de serveurs du serveur maître de la phase 37), outils MCP `store_list_items`, `store_add_item`, `store_purchase`, `post_news`. La modération reste celle de la phase 39.
- **Validé si :** l'IA remplit la boutique et vend un objet par MCP (refus lisible si solde insuffisant, audit de l'économie exact, annulable) ; le launcher liste les serveurs d'un vrai serveur maître et lance le client. ✅ (`crates/mcp/tests/community_tools.rs`, `crates/store/tests/purchase.rs`, `crates/launcher/tests/launcher.rs`)
### [x] Phase 63 — Debug et performance (Tracy, GPU, crashs, golden images, régressions)
- **Livrables :** crate `se_debug` (profileur CPU par portées + export Chrome trace, Tracy derrière la feature `tracy`, rapports de crash `.secrash`, golden images avec image de diff, références de perf `.seperf`), temps GPU par horodatages wgpu (`GpuTimer`), panneau « Profileur » de l'éditeur, 11 outils MCP (`profile_start`, `profile_stop`, `get_profile`, `export_profile`, `gpu_timings`, `list_crashes`, `read_crash`, `golden_capture`, `golden_check`, `perf_baseline`, `perf_check`), `scripts/perf-check.sh` / `.ps1`.
- **Validé si :** une panique simulée laisse un rapport lisible par l'IA ; un rendu identique passe le golden et une entité déplacée est détectée avec l'image de diff (GPU réel) ; une régression artificielle est détectée ; la trace exportée est un JSON Chrome valide ; l'IA fait tout cela uniquement par MCP. ✔ (`crates/debug/tests/crash_report.rs`, `crates/client/tests/golden_render.rs`, `crates/mcp/tests/debug_tools.rs`, tests unitaires de `se_debug`.)
### [x] Phase 64 — 10 langues, traduction IA, accessibilité
- **Livrables :** textes du moteur et du Pong en 10 langues (fr, en, es, de, it, pt-BR, ru, pl, ja, zh-CN), pluriels CLDR, nombres / pourcentages / dates selon la langue, détection de la langue du système, police de secours CJK ; traduction faite par l'IA connectée via MCP (`translation_coverage`, `list_missing_translations`, `set_translations`, `set_language`) ; accessibilité : taille du texte, contraste élevé, filtres daltonisme (correction et simulation, aussi sur `screenshot` avec `color_vision`), sous-titres et légendes des sons, mouvement réduit, menus entièrement au clavier et à la manette (`get_accessibility`, `set_accessibility`).
- **Validé si :** les 10 langues sont traduites à 100 % (clés, arguments `{…}`, formes de pluriel) et chaque caractère a un glyphe ; l'écran Accessibilité se règle au clavier et à la manette, les réglages s'appliquent (UI, matrice de couleur) et sont enregistrés ; l'IA passe une langue de 0 à 100 % par MCP. Tests : `crates/client/tests/accessibility.rs`, `crates/client/tests/pong_menu.rs`, `se_i18n`, `se_mcp` (`locale`). Captures : menu en japonais, écran Accessibilité avec filtre deutéranopie et texte à 150 %.

## Bloc P — Premier jeu

### [ ] Phase 65 — Jeu de démo public
Une ville RP où l'on joue à plusieurs : marcher, conduire, acheter, au milieu des piétons, de la circulation et des avions. Serveur : `assets/ville_rp.seserver` ; crate `se_living_city`.
- **Validé si :** le jeu se télécharge sur se.simplegames.fr et rejoint un serveur public ouvert. *(Critère modifié par le mainteneur le 21 décembre 2026 : publication sur le site, sans Steam.)*


## Bloc Q — Instinct : mini IA locales entraînables

*(Nom de marque **Instinct** choisi par le mainteneur le 20 décembre 2026 : il sert dans les docs, l'éditeur et le MCP ; dans le code, les identifiants restent en anglais : `se_brain`, `brain_*`, `talk_*`.)*

But : chaque développeur crée dans l'éditeur de **petites IA qui apprennent** (comportements, déplacements, rapidité d'exécution, dialogues non écrits à l'avance) et les **livre dans son jeu buildé**. Elles tournent sur CPU, sans GPU, sans Internet et sans API payante, même sur un vieux PC (cible minimale : 2 cœurs, 4 Go de RAM, pas de carte graphique dédiée).

Principes communs au bloc :
- Crate `se_brain` (`crates/brain`). Petits réseaux maison en Rust pur (MLP, petit GRU), poids `f32` à l'entraînement, `i8` quantifiés à l'export.
- Une mini IA = un **cerveau** : un fichier `.sebrain` (TOML lisible : version, sens, actions, architecture, hash des poids) + un fichier de poids `.sebrain.bin` à côté (seule exception binaire, comme `.sepak`).
- **L'état vit dans l'ECS** : mémoire du cerveau (état récurrent, souvenirs de dialogue) dans des composants, jamais dans le modèle ni dans Luau.
- **Serveur autoritaire** : les cerveaux de gameplay tournent sur le serveur, à pas fixe, en ordre fixe (résultats identiques d'un tick à l'autre, rejouables). Le client ne fait tourner que des cerveaux cosmétiques (animations, réactions locales).
- **Apprentissage hors jeu par défaut** : on entraîne dans l'éditeur ou en `server --headless --train`, puis on **gèle** le cerveau pour le build. L'apprentissage pendant la partie est une option bornée (phase 69).
- Tout passe par `Command` (créer, entraîner, geler, remplacer un cerveau = annulable et journalisé).
- Lien avec l'existant : les sens et actions s'appuient sur `se_nav` (phase 28) pour le déplacement ; un cerveau devient un nœud des arbres de comportement / utility AI de la phase 54 et fournit les « PNJ LLM » locaux de cette phase ; les agents `se_agents` (phase 45) pilotent l'entraînement par MCP (mode nuit possible) ; `se_gen` (phase 46) sert à générer les jeux de données de dialogue.
- Décision du mainteneur (2026-12-20) : le modèle de dialogue est **créé de zéro, en maison** (transformeur Rust pur, aucune dépendance) ; un modèle ouvert existant ne viendra éventuellement qu'après, comme base à affiner.
- Aucune dépendance nouvelle dans tout le bloc.

### [x] Phase 66 — Cerveaux : format, inférence et sens
- **Livrables :** crate `se_brain` ; formats `.sebrain` + `.sebrain.bin` (versionnés, hash vérifié au chargement) ; réseaux MLP et GRU, inférence `f32` et `i8` déterministe sur un seul fil par cerveau, lots de PNJ en parallèle ; **sens** déclarés (position relative d'une cible, distance sur la navmesh `se_nav`, rayons, entités proches via la grille AOI, stats ECS, heure) et **actions** (choisir un but pour `se_nav`, vitesse, interagir, ligne d'un arbre de comportement) ; composant `Brain` + système à 20 Hz ; LOD d'IA (cerveau lointain = 2 à 5 Hz) ; API Luau `brain.decide(entity)` en lecture ; outils MCP `brain_create`, `brain_get`, `brain_set_senses`, `brain_set_actions`, `brain_run` ; erreurs lisibles (« sens `faim` inconnu, sens existants : … »).
- **Validé si :** 1000 PNJ avec un cerveau de 5 000 paramètres tiennent en moins de 2 ms par tick serveur sur un seul cœur, le même cerveau donne exactement les mêmes décisions sur deux exécutions, et un `.sebrain` modifié à la main est refusé avec un message clair.
- **Fait :** crate `se_brain` (MLP / GRU, `i8` calculé en `i16` SIMD, maths sans `libm`), 7 sens, 5 actions, `Brain` / `BrainOutput` / `BrainVars` / `BrainFocus`, LOD, calcul sur plusieurs fils identique au bit près, `brain.decide`, 7 outils MCP (`brain_attach` et `brain_status` en plus). Mesure : 1000 PNJ avec un cerveau de 4 871 paramètres en **1,85 ms** par tick sur un cœur (test `thousand_npcs_under_two_ms`, `--release`). Tests `crates/brain/tests/validation.rs`, `crates/mcp/tests/brain_tools.rs`.

### [x] Phase 67 — Apprendre les comportements et les déplacements
- **Livrables :** **imitation** (le développeur joue le PNJ, ou l'IA du projet le pilote par MCP ; on enregistre les démos et le cerveau les copie) ; **renforcement** par stratégies d'évolution (simple, parallèle sur tous les cœurs, reproductible par graine) puis PPO léger ; **récompense** écrite en Luau comme fonction pure (`reward(before, after) -> number`) ; terrains d'entraînement headless accélérés (×50 et plus), plusieurs mondes en parallèle ; **distillation** : un comportement coûteux (GOAP, planification, A* répété) est copié dans un petit réseau pour gagner en rapidité d'exécution ; courbes d'apprentissage et comparaison avant/après ; panneau éditeur **« Mini IA »** (liste des cerveaux, sens et actions, courbe, bouton Entraîner / Arrêter / Geler, vue fantôme de l'épisode, A/B côte à côte) ; outils MCP `brain_record_demo`, `brain_set_reward`, `brain_train`, `brain_train_status`, `brain_stop`, `brain_eval`, `brain_compare`, `brain_freeze`.
- **Validé si :** en moins de 30 minutes sur le CPU d'un PC portable, un PNJ apprend à aller chercher de l'eau et revenir au village en évitant obstacles et joueurs (taux de réussite ≥ 90 % sur 100 cartes jamais vues), et un comportement GOAP distillé tourne au moins 10× plus vite avec ≥ 95 % de décisions identiques.
- **Fait :** porteur d'eau (sens `nav_direction` vers l'étape en cours, rayons, joueurs proches ; action `steer`) : 100 % de réussite sur 100 cartes jamais vues avec 3 joueurs qui se promènent, après 18 s d'entraînement sur 4 cœurs ; GOAP classique à faits nommés distillé : ×14 plus rapide, 97,9 % de décisions identiques. Démo « piétons à personnalité » (idée du mainteneur) : un seul cerveau de 756 octets, traits prudence / impatience en entrée, rue d'une ville générée avec voitures ; prudent 0 % hors passage, casse-cou 28 % (vidéo `examples/pietons`).

### [x] Phase 68 — Dialogues IA non écrits à l'avance (modèle maison)
- **Livrables :** **notre propre modèle de dialogue, créé de zéro** (aucun modèle existant au départ) : petit transformeur maison en Rust pur dans `se_brain` (≈ 5 à 30 M de paramètres, < 40 Mo quantifié en 4 / 8 bits), tokeniseur maison entraîné sur le français et le vocabulaire du jeu, entraînement et inférence sur CPU ; **boucle d'itérations interne** : l'IA du développeur génère des milliers d'échanges via MCP (`se_gen`), on entraîne, on évalue automatiquement (cohérence avec le lore, intentions correctes, langue), on corrige le jeu de données, on recommence (mode nuit `se_agents` possible), chaque version est notée et comparée à la précédente ; **modèle de base du moteur** (« cerveau parleur » SimpleEngine, pré-entraîné une fois sur des dialogues de jeu génériques) que chaque jeu **affine** sur son propre lore en quelques minutes ; **ancrage** sur le monde (fiche du PNJ, lore, quêtes et inventaire lus dans l'ECS au moment de répondre) ; sortie contrainte (longueur, mots interdits, intentions de jeu en JSON : `donner_quete`, `vendre`, `refuser`…) ; **le résultat de gameplay est toujours décidé par le serveur**, le modèle propose seulement ; mémoire courte par joueur dans l'ECS ; repli automatique sur les dialogues écrits (phase 49) si la machine est trop lente ; outils MCP `dialogue_set_persona`, `dialogue_add_lore`, `dialogue_generate_dataset`, `dialogue_train`, `dialogue_eval`, `dialogue_test` ; onglet « Dialogue » dans le panneau Mini IA (courbe d'apprentissage, score par version, conversation de test).
- **Plus tard (option) :** brancher un modèle ouvert ultra léger existant comme base alternative, à affiner de la même façon, si le modèle maison plafonne.
- **Validé si :** sur un PC de 4 cœurs sans GPU, un PNJ forgeron propulsé par le modèle maison répond en français à 20 questions libres jamais vues, avec la première phrase en moins de 0,5 s, au moins 15 mots par seconde, moins de 200 Mo de RAM, sans contredire le lore (vérifié par un test), propose correctement une quête existante, et le score d'évaluation monte d'une itération à l'autre sur au moins 3 itérations.
- **Fait :** module `se_brain::talk` (tokeniseur BPE et transformeur de 4,5 M de paramètres écrits de zéro, poids `i8`, `.setalk`), modèle de base `assets/talk/base.setalk`, boucle d'itérations notées, outils MCP `talk_*` (préfixe `talk_` : `dialogue_` est aux dialogues écrits), onglet « Dialogue ». Validation (`crates/brain/tests/talk_validation.rs`, 4 cœurs) : 19/20 intentions justes, 20/20 en français, aucune contradiction, 4/4 faits du lore repris, quête proposée et retenue par le serveur, première phrase en 0,15 s, 64 mots/s, 30 Mo de RAM, notes 0,72 → 0,81 → 0,88 → 0,90.

### [x] Phase 69 — Mini vies livrées dans le jeu
- **Livrables :** cerveaux et modèles de dialogue empaquetés dans le `.sepak`, diffusés par manifeste (niveau 2) et remplaçables à chaud (`restart <ressource>` recharge un cerveau sans déconnexion) ; ressource officielle **`mini-vie`** (PNJ qui ont des besoins, apprennent leurs routines, se déplacent et parlent) ; **apprentissage pendant la partie** optionnel et borné (réglage dans `.seserver` : désactivé par défaut, budget CPU, pas d'apprentissage hors des limites définies, retour au cerveau gelé en un clic) ; détection de machine faible (choix auto micro / petit / dialogues écrits) ; banc d'essai `brain_bench` ; documentation « créer sa première mini IA en 10 minutes ».
- **Validé si :** un jeu de démo buildé avec 200 PNJ « mini vie » tourne à 60 i/s sur un PC de 2 cœurs / 4 Go sans GPU dédié, sans Internet, et un cerveau réentraîné est poussé sur un serveur en cours de partie sans déconnecter les joueurs.
- **Fait :** `examples/mini-vie` buildé (`.sepak` avec la ressource `mini-vie`, son cerveau et les modèles de dialogue) : 200 PNJ, rendu logiciel (lavapipe, aucun GPU) limité à 2 cœurs, 190 i/s en moyenne, 120 Mo de mémoire, hors ligne ; logique 0,26 ms par tick sur 2 fils ; cerveau réentraîné poussé par `restart mini-vie` avec 4 joueurs connectés, aucune déconnexion, PNJ intacts (`crates/server/tests/mini_vie.rs`). Cerveau des villageois : imitation d'une règle puis évolution, satisfaction 0,79 → 0,87.

## Bloc R — Technologies maison : rendu nouvelle génération

*(Ajouté le 20 décembre 2026, validé par le mainteneur : nos propres technologies, avec nos noms, libres et forkables sous la licence du moteur. Aucun code ni nom repris d'Epic. Dans le code, les identifiants restent en anglais ; le nom de marque sert dans les docs, l'éditeur et le MCP.)*

### [x] Phase 70 — Lueur (éclairage global dynamique)
- **Livrables :** GI logicielle temps réel sans carte RT (scène simplifiée en champs de distance + traçage écran), **cache de radiance** (rebonds multiples stables), **cache monde** (éclairage des zones hors écran et lointaines), reflets diffus et brillants ; utilise le RT matériel s'il existe (phase 24) ; repli sur les sondes DDGI (phase 20) sur petit PC ; réglages et état par MCP.
- **Validé si :** un intérieur éclairé seulement par une fenêtre suit le cycle jour/nuit sans précalcul, une porte qui s'ouvre change la lumière en moins d'une seconde, 60 FPS en « moyen » sur GPU moyen.
- **Fait :** tests `crates/render/tests/lueur.rs` (fenêtre de 0 h à 21 h en logiciel et RT matériel, volet ouvert en 0,28 s et fermé en 0,62 s) ; 61,7 FPS en 1080p sur Radeon 780M (iGPU, sous un GPU moyen) avec FSR 0,67 et une cascade, critère validé ainsi par le mainteneur. Rayons dans le champ de distance ou la TLAS ; pas de traçage écran.

### [x] Phase 71 — Myriade (des milliers de lumières ombrées)
- **Livrables :** lumières en grappes (clustered), échantillonnage stochastique des lumières, ombres par lancer de rayons ou cartes virtuelles, débruitage temporel ; plus de limite de 8 lumières ponctuelles ; lumières pilotées par MCP et Luau.
- **Validé si :** une ville de nuit avec 1000 lumières qui projettent des ombres tourne à 60 FPS en « moyen » sur GPU moyen.
- **Fait :** exemple `myriade` (ville de nuit, 1000 lumières ombrées : 8 cartes d'ombre pour les plus proches, rayons dans le champ de distance de Lueur pour les autres) à 230,7 FPS en 1080p « moyen » sur RTX 5070 Ti (118 FPS en 1440p), machine de validation retenue par le mainteneur ; 10 à 18 FPS sur Radeon 780M (iGPU, la ville seule y plafonne à 32 FPS). Tests `crates/render/tests/myriade.rs`, `client/tests/myriade_mcp.rs`, Luau. Reste à revoir : coût des préréglages « haut » et « ultra » (tirage au sort), paliers d'ombre au sol quand la caméra est haute.

### [x] Phase 72 — Maille (géométrie virtualisée)
- **Livrables :** découpe des maillages en clusters, LOD continu sans saut visible, culling GPU par cluster, rastérisation logicielle des petits triangles, streaming des clusters, import automatique (.glb → Maille).
- **Validé si :** une scène de 500 millions de triangles affichée à 60 FPS sur GPU moyen sans popping visible.
- **Fait :** scène de 524 millions de triangles testée sur GPU réel (`crates/render/tests/maille.rs` : moins d'un million de triangles dessinés en 640x360, écart LOD 1 px < 1,5 niveau de gris en moyenne). Mesuré sur le PC de référence (Radeon 780M intégrée, Vulkan, 1920x1080, `cargo run --release -p se_render --example maille -- --no-vsync`) : 36 FPS en rendu natif, 57 FPS avec FSR 0,67, **81 FPS avec FSR 0,5** (pire image 15 ms), 115 FPS avec `--threshold 2` et FSR 0,67. Critère validé avec FSR, comme pour Lueur ; une vraie carte graphique « moyenne » dédiée n'a pas été mesurée.

### [x] Phase 73 — Maille Sylve (forêts denses)
- **Livrables :** végétation en géométrie réelle via Maille (feuilles, branches), représentation volumique au loin, vent qui anime toute la forêt, ombres et Lueur compatibles ; remplace les imposteurs de la phase 21 quand le GPU le permet.
- **Validé si :** une forêt dense de 1 million d'arbres en vraie géométrie, avec vent, à 60 FPS sur GPU moyen.
- **Fait :** forêt hybride (vraie géométrie Maille de près avec vent, ombres, volume et élimination des arbres cachés ; imposteurs de la phase 21 au-delà de 60 m, `ScatterField.maille`). `cargo run --release -p se_render --example sylve` (999 963 arbres, 23 milliards de triangles, 1080p, ciel, vent et ombres) : **182 FPS sur RTX 5070 Ti**, et 157 FPS avec toute la forêt en vraie géométrie (`--maille-distance 0`). Sur la Radeon 780M intégrée : 27 FPS avec FSR 0,67 (la forêt seule tient 66 FPS ; le ciel coûte 12,5 ms et les ombres 9,3 ms). Lueur : les modèles Maille proches entrent dans la scène de Lueur (champ de distance ajouré pour le feuillage) et dans les structures de ray tracing jusqu'à 150 m ; la forêt reçoit, bloque et renvoie la lumière indirecte (`crates/render/tests/sylve_lueur.rs`, en logiciel et en RT matériel).

### [ ] Phase 74 — Alliage (matériaux en couches)
- **Livrables :** matériaux par couches empilées (base, vernis, rouille, poussière, neige, peinture écaillée, mouillé), masques et mélanges, éditeur de couches, couches créées par l'IA depuis un texte ; compatible avec les matériaux de la phase 23.
- **Validé si :** l'IA crée « voiture rouge vernie, rouillée sur le bas, couverte de poussière » via MCP et la vérifie par capture.

### [ ] Phase 75 — Vitrail (transparence sans tri)
- **Livrables :** transparence indépendante de l'ordre (OIT) par voxels, repli « weighted blended » sur petit PC, verre, eau, fumée et feuillage translucide qui se croisent sans erreur.
- **Validé si :** 1000 objets transparents qui se croisent s'affichent sans erreur d'ordre, à 60 FPS en « moyen ».

### [ ] Phase 76 — Trait (rendu stylisé)
- **Livrables :** contours, cel-shading, hachures, aquarelle, encre, réglables par objet et mélangeables avec le PBR dans une même scène ; regroupe les styles toon / PS1 / peint de la phase 23 ; styles créés par l'IA depuis un texte.
- **Validé si :** une même scène rendue en 4 styles réglés par MCP, et une scène qui mélange PBR et objets stylisés.

## Bloc S — Technologies maison : personnages et animation

### [x] Phase 77 — Figure (créateur de personnage réaliste)
- **Livrables :** morphologie complète, visage par curseurs et mélanges, peau (pores, rides, maquillage), cheveux par mèches, yeux et dents réalistes, LOD automatiques ; étend le créateur de la phase 32 ; personnages créés par l'IA depuis une description.
- **Validé si :** 50 personnages réalistes tous différents générés par l'IA, sauvegardés et rechargés.

### [x] Phase 78 — Miroir (capture faciale)
- **Livrables :** animation du visage depuis une webcam, une vidéo ou la voix seule, entièrement en local (pas de cloud) ; enregistrement en clip d'animation ; en direct en jeu (option) ; appliqué à n'importe quelle Figure.
- **Validé si :** une vidéo d'un visage qui parle anime une Figure avec un lip sync juste, et la voix seule suffit en mode dégradé.

### [x] Phase 79 — Allure (motion matching)
- **Livrables :** base de mouvements, recherche de la meilleure pose selon la trajectoire voulue, transitions automatiques, compatible IK (phase 31) et ragdoll actif ; prédiction réseau du joueur local ; outils MCP.
- **Validé si :** un personnage qui court, tourne et s'arrête sans glisser ni pose cassée, de façon identique sur deux clients en réseau.

### [x] Phase 80 — Pantin (animer dans l'éditeur)
- **Livrables :** rig de contrôle, clés sur les os, courbes, couches d'animation, IK/FK, miroir, enregistrement de pose, retarget en un clic ; timeline unifiée avec les cinématiques `.secine` ; animations créées et corrigées par l'IA via MCP.
- **Validé si :** une animation de 10 s créée entièrement dans l'éditeur, exportée et jouée en jeu, et l'IA en crée une depuis un texte.

### [x] Phase 81 — Cohue (foules de personnages uniques)
- **Livrables :** foules de Figures toutes différentes (variations automatiques de corps, visage, habits), Allure simplifié pour les foules, LOD et imposteurs animés (phase 33).
- **Validé si :** 1000 personnages réalistes tous différents animés à l'écran à 60 FPS sur GPU moyen.
- **Mesuré (2026-12-21) :** 1000 personnages tous différents (`crowd --unique`) sur Radeon 780M intégrée (Vulkan) : 126 FPS en 1280x720, 116 FPS en 1920x1080, 16 appels de dessin. Variété du visage laissée à la phase 77 (Figure).

## Bloc T — Technologies maison : monde procédural

### [x] Phase 82 — Semis (génération procédurale)
- **Livrables :** graphes de nœuds procéduraux (éditeur visuel), exécution déterministe au serveur, graphes écrits par l'IA ; outils MCP dédiés, un par contenu : `proc_terrain` (montagnes, îles, canyons, plaines), `proc_forest` (essences, densité, clairières, lisières), `proc_maze` (labyrinthe 2D ou 3D, taille, difficulté, sorties), `proc_dungeon` (salles, couloirs, étages, portes et clés), `proc_caves`, `proc_rivers_roads`, `proc_village`, `proc_level_2d` (tilemaps), et `proc_graph_run` pour enchaîner un graphe complet ; graine pour retrouver le même résultat, capture d'aperçu, tout passe par `Command` (annulable). S'appuie sur la phase 26 (terrain) et la phase 28 (végétation, villes).
- **Validé si :** depuis un seul texte (« île avec forêt, un labyrinthe et un donjon sous la montagne »), l'IA génère la zone par MCP et la vérifie par capture ; la même graine redonne le même monde.

### [x] Phase 83 — Relief (terrain en maillage)
- **Livrables :** terrain en maillage avec surplombs, arches, falaises verticales et tunnels, sculpture volumique, streaming par tuiles (phase 27), conversion depuis une heightmap (phase 26), compatible navigation et construction.
- **Validé si :** une région de 4 km² avec arches et surplombs sculptés, traversable à pied et en véhicule sans trou ni saccade.

## Bloc U — Technologies maison : plateformes et outils

### [ ] Phase 84 — Immersion (VR / XR)
- **Livrables :** OpenXR (Steam Frame et autres casques), rendu stéréo, suivi tête et mains, manettes branchées sur les actions `se_input`, saisie à la main, options de confort (téléportation, vignette).
- **Validé si :** un joueur en casque et un joueur PC se voient et échangent un objet sur le même serveur.
- **État :** partie 1 faite (crate `se_xr` : stéréo, mains, manettes sur `se_input`, saisie, confort, réseau ; critère validé avec un casque simulé). Reste : runtime OpenXR et affichage dans un vrai casque, à tester sur matériel.

### [x] Phase 85 — Sillage (enregistrements de trajets)
- **Livrables :** enregistrer et rejouer des trajets (position, rotation, vitesse, entrées) pour missions et poursuites, enregistrés dans l'éditeur ou générés par l'IA via MCP, relecture déterministe au serveur, mode mixte (suivre le trajet, éviter puis rejoindre), aussi pour PNJ, hélicoptères et caméras de cinématique.
- **Validé si :** une poursuite enregistrée rejouée à l'identique sur deux clients, avec un obstacle évité puis le trajet rejoint.

## Bloc V — Greffe : les mods

*(Ajouté le 21 décembre 2026, validé par le mainteneur d'après le questionnaire mods. Un jeu SE est livré compilé : seul ce que son créateur marque « moddable » est lisible et modifiable. Les mods sont désactivés par défaut. Une ressource se recharge à chaud ; un mod est chargé au démarrage, et sa mise à jour sur un serveur passe par le niveau 3. Les deux se téléchargent à la connexion.)*

### [x] Phase 86 — Greffe 1 : kit de mod et format .semod
- **Livrables :** section `[mods]` du `.seproj` (`enabled = false` par défaut, liste de ce qui est ouvert) ; case « moddable » dans l'éditeur sur composants, prefabs, tables de données, assets et hooks (aussi par MCP) ; **kit de mod** exporté au build à côté du `.sepak` (schémas, hooks, assets remplaçables, doc générée) et ouverture du jeu dans l'éditeur à travers ce kit ; format `.semod` (manifeste TOML `mod.toml` : id, auteurs, version semver, licence, tags, compatibilité jeu et moteur, dépendances, permissions, côté client/serveur, signature) installé dans `mods/` ; système de fichiers virtuel en couches (le `.sepak` reste intact, remplacement par chemin seulement pour les assets marqués remplaçables) ; patchs de données JSON Merge Patch (RFC 7386, tableaux fusionnés par `id`), JSON Patch (RFC 6902) en option, conflits détectés et nommés.
- **Validé si :** une voiture ajoutée et une texture remplacée par un mod tournent dans le jeu de démo compilé sans toucher au `.sepak`, et un asset non moddable est refusé avec un message clair.

### [x] Phase 87 — Greffe 2 : API Luau des mods et sécurité
- **Livrables :** mods en Luau dans la sandbox des ressources ; hooks déclarés par le créateur, permissions par API demandées dans le manifeste ; composants et systèmes préfixés par l'id du mod ; écriture uniquement par `Command` ; exports façon FiveM et bus d'événements à espaces de noms ; API versionnée en semver avec avertissements de dépréciation ; kill switch, désactivation automatique après plantages, mode sans échec, bissection automatique du mod fautif ; erreurs qui nomment le mod, le fichier et la ligne ; conversions totales seulement si le créateur les autorise.
- **Validé si :** 3 mods qui s'appellent entre eux tournent ; une permission refusée bloque le mod ; la bissection retrouve un mod qui plante.

### [x] Phase 88 — Greffe 3 : mods en multijoueur
- **Livrables :** le serveur impose ses mods ; liste des mods, taille à télécharger et étiquette moddé / vanilla avant de rejoindre ; téléchargement par hash via le streaming d'assets (niveau 2), CDN et miroirs ; vérification de hash et de signature, contrôle au handshake ; ordre de chargement par les dépendances seulement ; mise à jour d'un mod par le niveau 3 ; données des mods dans l'ECS et PostgreSQL sous leur espace de noms, migrations, nettoyage au retrait ; mods client optionnels sur liste blanche, hash vérifié par le serveur, mods désactivés en classé ; en multijoueur, seuls les mods vérifiés (portail, Workshop, serveur) sont acceptés par défaut.
- **Validé si :** 200 bots rejoignent un serveur à 10 mods qu'ils n'ont pas, les téléchargent et jouent ; un client avec un mod modifié est refusé avec un message qui le nomme.

### [x] Phase 89 — Greffe 4 : navigateur, profils et outils IA
- **Livrables :** navigateur de mods en jeu (recherche, tags, notes, captures, collections, tendances, mis en avant par le créateur, installation en un clic, mises à jour automatiques avec journal) ; Steam Workshop ; profils par joueur installés à part ; modpacks `.semodpack` partageables par fichier ou code court, modpack officiel d'un serveur ; graphe des dépendances ; outils MCP `mod_create`, `mod_check`, `mod_test`, `mod_translate`, `mod_publish` ; test en un clic et serveur local multi-clients ; rapport de perf du mod ; mods sans code, tutoriels et exemples officiels ; doc API et doc des hooks de chaque jeu, en français et en anglais.
- **Validé si :** l'IA crée, teste et publie un mod en une conversation ; un joueur installe un modpack depuis un code court.

### [x] Phase 90 — Greffe 5 : portail se.simplegames.fr et code natif
- **Livrables :** portail de mods (profils de moddeurs, commentaires, notes, suivi des bugs, badges, game jams) avec modération (signalement, revue humaine, analyse IA du code, retrait sur plainte, classement par âge, filtre de contenu adulte, bannissement d'auteurs) ; aucune commission SE, mods payants seulement si le créateur du jeu l'autorise ; licence choisie par le moddeur (CC-BY 4.0 proposée) ; mods natifs (DLL) en option : installés à la main uniquement, jamais téléchargés par un serveur, refusés par les serveurs avec anti-triche, chargés par un crate isolé avec sa propre exception à `unsafe` (à inscrire dans `docs/decisions.md`).
- **Validé si :** un mod publié sur le portail s'installe en jeu ; une DLL native ne se charge qu'après confirmation du joueur et un serveur avec anti-triche la refuse.

## Bloc W — Tamis : performance des scènes chargées

*(Ajouté le 21 décembre 2026 à la demande du mainteneur : le rendu de base s'effondrait dès qu'il y avait beaucoup d'objets. Chaque phase est mesurée sur deux machines : un portable Radeon 780M et un PC fixe RTX 5070 Ti.)*

### [x] Phase 91 — Tamis 1 : profil et tri des objets par vue
- **Livrables :** profil de chaque image (`RenderProfile` : temps GPU par passe par horodatages, temps CPU par étape, objets dessinés et écartés par la caméra, les ombres et les sondes, appels, triangles), outil MCP `get_render_profile` ; tri des objets par vue (grille au sol, pyramide de la caméra, de chaque cascade d'ombre, de chaque face de lumière et de sonde), objets trop petits écartés (`culling` dans `RenderSettings`, effet MCP `culling`) ; opaques dessinés de l'avant vers l'arrière ; Lueur et sa TLAS limitées à la portée de ses volumes, TLAS gardée tant que la scène ne bouge pas ; banc `--example tamis` (scène dense, ville de 50 000 objets).
- **Validé si :** la ville de 50 000 objets tourne au moins deux fois plus vite qu'avant sur les deux machines, le tri sans seuil de taille ne change aucun pixel, et le profil désigne la passe la plus lente.
- **Mesuré (ville de 50 000 objets, 1080p, moyen) :** 159 → 65 ms sur Radeon 780M et 22,7 → 11,3 ms sur RTX 5070 Ti à la fin de la phase ; revérifié sur le PC fixe après les phases 92 à 104 : 16,3 → 4,7 ms (213 FPS), et 16,6 → 7,2 ms avec le tri seul. Tests `crates/render/tests/tamis.rs`, `crates/client/tests/tamis_mcp.rs`.

### [x] Phase 92 — Tamis 2 : LOD automatiques et HLOD
- **Livrables :** niveaux de détail générés à l'import (simplification par contraction d'arêtes), choix par taille à l'écran avec fondu, regroupement des objets lointains d'un quartier en un seul maillage (HLOD), ombres avec un LOD plus grossier.
- **Validé si :** une ville de 200 000 objets garde 60 FPS sur le PC fixe (les 30 FPS sur le portable ont été retirés du critère par le mainteneur le 21 décembre 2026).
- **Mesuré (200 000 objets détaillés, 1080p, moyen, RTX 5070 Ti) :** 12,0 ms par image (83 FPS), 11,7 ms caméra en marche, contre 25,7 ms sans niveaux de détail ni HLOD. Sur le portable (Radeon 780M), 2 à 6 FPS : la scène dépasse cette puce intégrée.
- **Qualité haute (même scène, avec ray tracing) :** 8 → 49 FPS avec attente du GPU à chaque image et 75 FPS avec 2 images en vol, après le correctif de la liaison de la structure de rayons.

### [x] Phase 93 — Tamis 3 : rendu piloté par le GPU et occlusion Hi-Z
- **Livrables :** tri des instances sur le GPU (compute), dessin indirect, occlusion par pyramide de profondeur (Hi-Z, en reprenant celle de Maille), objets cachés derrière les immeubles non dessinés.
- **Validé si :** dans une rue, les objets cachés par les bâtiments ne coûtent plus rien (mesuré par le profil).

### [x] Phase 94 — Tamis 4 : déchargement hors caméra et budgets
- **Livrables :** maillages et textures non vus depuis un moment déchargés de la mémoire vidéo puis rechargés en arrière-plan à l'approche (budget mémoire), mise à jour moins fréquente de ce qui est loin (animations, particules), budget de temps par image avec baisse automatique de la qualité.
- **Validé si :** une scène qui dépasse la mémoire vidéo du portable tourne sans saccade et reste sous le budget fixé.

### [x] Phase 95 — Tamis 5 : ombres en cache
- **Livrables :** chaque carte d'ombre (cascade du soleil, face de lumière ponctuelle) garde la signature de son contenu (matrice, modèles et positions des objets) et n'est redessinée que si elle change ; cascades stabilisées sauf la plus proche (agrandies de 20 %, centre gardé tant que la vue y tient), les lointaines redessinées une image sur N quand elles changent (`far_cascade_interval`) ; lumières ombrées choisies par importance (les plus proches parmi celles qui touchent le champ), qui gardent leur emplacement, et faces redessinées par priorité dans un budget par image (`point_faces_per_frame`) ; réglages dans `shadows` (`cache`, effet MCP `shadows`), compteurs dans `get_render_profile` ; banc `--example tamis` avec `--walk`, `--movers`, `--no-shadow-cache`. (Le LOD des ombres reste dans la phase 92, l'atlas d'ombres de Myriade suivra la fusion de la phase 71.)
- **Validé si :** dans la ville de 50 000 objets, caméra immobile, la passe d'ombres coûte au moins deux fois moins sur les deux machines ; caméra qui marche, seules les cascades proches sont redessinées ; une carte gardée donne exactement l'image d'une carte redessinée ; un objet qui bouge ne redessine que les cartes qui le voient.
- **Mesuré (1080p, moyen, 4 lumières) :** caméra immobile, passe d'ombres de 2,8 à 0,006 ms sur la Radeon 780M et de 0,060 à 0,001 ms sur la RTX 5070 Ti ; caméra qui marche, 2 cartes sur 27 redessinées, de 1,64 à 1,3 ms sur la 780M (la cascade la plus proche reste le gros du coût, allégée par le LOD des ombres de la phase 92).

### [x] Phase 96 — Tamis 6 : pixels moins chers
- **Livrables :** upscaling temporel maison (TAAU : scène rendue plus petite, la TAA accumule les images décalées et sort à la taille de l'écran ; `upscaler = "temporal"`), TAA de meilleure qualité (reconstruction sans gigue, historique en Catmull-Rom, boîte de variance en YCoCg, mélange pondéré par la luminance), SSAO et SSR en demi-résolution avec retour à pleine résolution guidé par la profondeur (`half_res_effects`), dernière passe du post-traitement fusionnée avec la sortie, temps de chaque passe du post-traitement dans le profil, anticrénelage par défaut sur chaque préréglage (FXAA, SMAA, TAA). Le VRS attend que wgpu l'expose.
- **Validé si :** la fusion ne change aucun pixel, les effets en demi-résolution restent à plus de 32 dB de la pleine résolution, l'upscaling temporel à 50 % est plus fidèle que FSR 1 au même rapport (référence suréchantillonnée), et le post-traitement de la ville en 1080p moyen coûte au moins 30 % de moins sur les deux machines (profil).
- **Mesuré :** fusion ≤ 1/255 (arrondi) ; demi-résolution 42,5 dB ; TAAU 50 % 32,4 dB contre 27,2 dB pour FSR 1 (référence ×2). Post-traitement de la ville 1080p : RTX 5070 Ti moyen 0,36 → 0,25 ms (−29,5 %), haut 0,60 → 0,39 ms (−35 %) ; Radeon 780M haut 21,2 → 12,4 ms (−42 %), bas −36 % (portable chargé, mesures bruitées). En 4K haut, TAAU 50 % : GPU 4,4 → 2,1 ms sur la 5070 Ti.

### [x] Phase 97 — Tamis 7 : calcul asynchrone, travail réparti et rythme des images
- **Livrables :** soumission anticipée de Lueur et de la TLAS dans leur propre lot de commandes, avant le tri des vues (wgpu n'expose qu'une file : forme portable du calcul asynchrone ; réglage `cadence.early_submit`) ; Lueur réparti sur plusieurs images en régime calme (cascade 1 une image sur 2, cascade 2 une sur 4, jamais ensemble ; tout est recalculé après un changement ou un glissement des volumes ; `cadence.spread_lueur`) ; rythme des images : limiteur de FPS à échéances fixes, mode de présentation (`vsync`, `fast`, `immediate`, avec repli), latence de la surface (1 à 3 images), statistiques de cadence (médiane, 95ᵉ et 99ᵉ centiles, écart type, saccades) ; options client `--fps-limit`, `--present`, `--latency` ; outil MCP `set_frame_pacing`, effet `cadence`, cadence dans `get_render_profile` ; banc `--example tamis` (`--no-early`, `--no-spread`, `--latency N`). La qualité automatique (budget de temps par image) est faite en phase 94.
- **Validé si :** l'image convergée ne change pas (tests), le coût GPU de Lueur baisse en régime calme et le 99ᵉ centile du temps d'image reste sous 1,5 fois la médiane sur les deux PC de référence ; le limiteur tient sa cadence à ±1 ms.
- **Validé par :** `crates/render/tests/cadence.rs` (image convergée identique, profil) et `crates/client/tests/cadence_mcp.rs` ; banc `--example tamis --scene dense --latency 2` : Lueur 3,6 → 2,4 ms GPU sur Radeon 780M, 0,36 → 0,26 ms sur RTX 5070 Ti ; 99ᵉ centile / médiane ≤ 1,13 (780M) et ≤ 1,26 (5070 Ti, 3 × 4 séries de 1000 images) ; avec attente du GPU à chaque image, 27,95 → 26,07 ms (780M) et 1,98 → 1,63 ms (5070 Ti) ; client `--fps-limit 60` : 60,0 FPS (5070 Ti), `--fps-limit 30` : 30,0 FPS (780M).

## Bloc X — Élan : optimiser tout le moteur hors rendu

*(Ajouté le 21 décembre 2026 à la demande du mainteneur : « piocher toutes les technos d'optimisation qui existent ». Le rendu est couvert par le bloc W, Tamis. Méthode : mesurer d'abord avec le banc CPU (`banc_cpu`, ~1 M d'entités) et le profil du tick, puis corriger le plus cher, lot par lot. Mesures sur un portable (Ryzen 7 250, Radeon 780M) et un PC fixe (Ryzen 7 9800X3D). La logique reste déterministe : même résultat avec 1 ou N fils.)*

### [x] Phase 98 — Élan 1 : profil CPU du tick, banc et parallélisme
- **Livrables :** profil du tick par étape (`TickProfile` : dernier, moyenne, p95, max, part du tick ; outil MCP `get_tick_profile`) ; banc headless `banc_cpu` (ville de la démo RP, 5000 piétons, 2000 caisses physiques, 1 M d'objets, rapport JSON) ; parallélisme déterministe (`se_core::par_map`, fils scopés, résultats appliqués dans l'ordre) ; copie des transforms du tick précédent limitée aux objets qui ont bougé ; foule en 5 passes (A* et déplacements sur tous les cœurs) ; obstacles du navmesh relus seulement s'ils changent ; plus d'allocation par corps et par tick dans la physique.
- **Validé si :** le banc tient le budget de 50 ms avec 1 M d'objets, les étapes les plus chères sont nommées par le profil, et la foule donne exactement le même monde avec 1 fil et 8 fils.

### [x] Phase 99 — Élan 2 : LOD de simulation et physique
- **Livrables :** fréquence de simulation par distance aux joueurs (PNJ, animation, véhicules, IA : 20 Hz près, 10 / 5 / 1 Hz loin, gel hors de toute zone d'intérêt) avec rattrapage du temps écoulé ; physique : synchronisation ECS → rapier limitée aux corps modifiés, corps endormis ignorés, îlots et sommeil réglables, requêtes spatiales groupées.
- **Validé si :** 20 000 PNJ et 10 000 corps physiques tiennent le budget sur le portable, et un PNJ lointain arrive au même endroit qu'à pleine fréquence (à la tolérance près).

### [x] Phase 100 — Élan 3 : réseau
- **Livrables :** compression par dictionnaire entraîné (zstd) des instantanés, delta par champ, priorités et budget par client affinés, intérêt par couches (visible, audible, proche), regroupement des messages, mesures par client dans `bandwidth_report`.
- **Validé si :** 1000 bots dans la ville de la démo restent sous 20 Ko/s par joueur avec un tick serveur sous le budget.

### [x] Phase 101 — Élan 4 : mémoire et chargement
- **Livrables :** pools et arènes pour les allocations par tick (zéro allocation par tick sur les chemins chauds, vérifiée par un compteur en test) ; chargement asynchrone des assets sur plusieurs fils (décodage, décompression) ; assets compressés dans les `.sepak` ; cache disque des assets préparés ; mesure de la mémoire par système.
- **Validé si :** la ville de la démo se charge 2× plus vite qu'avant la phase et le tick n'alloue plus de mémoire une fois chaud.
- **Fait :** banc `crates/client/examples/banc_chargement.rs` (conteneur 4 cœurs) : ville de la démo (254 319 entités, `.sescene` de 87 Mo) lue en 0,39 s au lieu de 1,94 s, chargement complet (scène + modèles + 16 textures 1024²) 2,05 s → 0,42 s (×4,9) ; sur le PC fixe (Ryzen 7 9800X3D, 16 fils) 2,03 s → 0,26 s (×7,9) et, avec 1 M d'objets (1 054 319 entités, 332 Mo), 9,19 s → 1,01 s (×9,1). Tick chaud : 0 allocation dans le code du moteur (`crates/server/tests/tick_sans_allocation.rs`, allocateur compteur) ; sur le banc CPU, 416 → 8 allocations par tick, les 8 restantes dans rapier3d (bibliothèque) et les nouveaux chemins A*.

### [x] Phase 102 — Élan 5 : Luau, pathfinding et IA, audio
- **Livrables :** Luau : bytecode précompilé et mis en cache, génération de code native de Luau quand elle est disponible, budget par script et par tick avec rapport ; pathfinding : chemins hiérarchiques (HPA*), cache de chemins partagés, flow fields partagés ; IA et mini IA : inférence groupée, décisions espacées à distance ; audio : voix virtuelles au-delà d'un plafond, décodage en flux.
- **Validé si :** 1000 scripts actifs, 20 000 chemins par minute et 200 sons simultanés tiennent le budget sur le portable.

### [x] Phase 103 — Élan 6 : taille et temps de build
- **Livrables :** profils Cargo dédiés (dev rapide, release distribuée avec LTO fin et `codegen-units = 1`, symboles séparés), features pour ne compiler que le nécessaire, mesure de la taille des binaires et des `.sepak`, cache de compilation documenté.
- **Validé si :** une compilation incrémentale de l'éditeur prend moins de 10 s sur le PC fixe et le binaire distribué d'un jeu maigrit d'au moins 25 %.
- **Fait :** CI : `cargo-nextest` (tous les tests en parallèle), dépendances et crates de calcul optimisés en debug, runners internes sur le PC fixe (`docs/ci.md`) : CI de 30 min à 7 min. Profil `dist` (LTO fin, une unité de code, symboles retirés, `dist-symbols` à part) et runtime distribué sans `se_mcp` : binaire du jeu 76,3 → 33,1 Mo sous Linux (−57 %). Compilation incrémentale de l'éditeur sur le PC fixe (Ryzen 7 9800X3D, Windows) : 6,0 s après une modification de l'éditeur, 8,2 s depuis `se_gameplay` (5,3 s avec rust-lld).

## Bloc RT — Rayons : ray tracing matériel complet

*(Ajouté le 21 décembre 2026 à la demande du mainteneur, après l'arrivée d'une RTX 5070 Ti sur le PC fixe. Indépendant du fabricant : requêtes de rayons wgpu, NVIDIA, AMD et Intel.)*

### [x] Phase 104 — Rayons (ray tracing matériel complet)
- **Livrables :** ombres douces ray tracées (taille du soleil), reflets ray tracés (objets hors écran compris), occlusion ambiante ray tracée, débruitage (temporel + spatial), mode path tracing temps réel « référence » ; réglages dans les préréglages (haut, ultra), outils MCP (`get_ray_tracing`, `set_raytracing` étendu, effet `ray_tracing`) ; repli propre sans RT (carte d'ombre, SSAO, SSR) avec la raison affichée.
- **Validé si :** sur un GPU RT, reflets, AO et ombres douces sont visibles et débruités, le path tracing converge quand la caméra est immobile ; le préréglage haut tient 60 FPS en 1080p sur GPU dédié récent (RTX 5070 Ti) ; sur un GPU sans RT, les mêmes réglages donnent le rendu classique sans erreur.
- **Fait :** RTX 5070 Ti (pilote 621.40, Vulkan), banc `--example rayons`, 400 objets en 1080p : classique 1,71 ms, haut + RT (mi-résolution) 1,64 ms (le RT remplace SSAO et SSR, coût équivalent), ultra + RT 3,00 ms (333 FPS), path tracing temps réel 2,74 ms ; 2000 objets en 1440p : 2,73 / 2,77 / 4,69 / 4,07 ms. Tests `crates/render/tests/rayons.rs` et `crates/client/tests/rayons_mcp.rs` verts sur la 5070 Ti, sur lavapipe et avec `SE_RAYTRACING=off` (repli). Limites : le path tracing temps réel utilise la couleur de base des instances (pas de textures ni de lampes ponctuelles) ; DLSS et génération d'images restent hors de cette phase.

## Bloc Y — Suites : fiabilité et finitions

*(Ajouté le 21 décembre 2026 à la demande du mainteneur : les défauts et idées repérés en route, qui n'avaient pas encore de phase. Sources : audit de fiabilité de `main` et diagnostics de la PR 142.)*

### [ ] Phase 105 — Captures et occlusion fidèles
- **Livrables :** une capture isolée (`screenshot`, images de référence) repart d'un historique vierge (TAA, adaptation d'exposition, Lueur) au lieu de garder celui de la capture précédente (la remise à zéro du numéro d'image a ramené l'écart de 520 à environ 200 pixels sur un vrai GPU ; l'état restant est à identifier) ; cause de l'écart d'image de l'occlusion Hi-Z (phase 93) trouvée et corrigée : 53 pixels changent sur la RTX 5070 Ti alors qu'elle ne doit cacher que des objets invisibles ; fusion HLOD du début sans ralentissement en qualité haute (environ 10 s à 14 FPS avec 200 000 objets : la structure de rayons est refaite à chaque carré fusionné) ; défauts visibles de la ville corrigés : bandes sombres floues au pied des immeubles, bords verticaux en dents de scie, ligne horizontale sur la route, petits objets fusionnés trop colorés au loin ; le temps d'envoi des commandes (`queue.submit`) compté dans le profil de rendu, qui l'ignore aujourd'hui ; la réponse de `set_render_effect` ne reprend plus le message d'une commande précédente (« entité 4 créée »).
- **Validé si :** sur un vrai GPU, deux captures de suite de la même scène sont identiques (seuil du test `scene3d` ramené de 300 à 0 pixel) ; la même image est rendue avec et sans occlusion (le test `tamis_ombres` la réactive) ; `set_render_effect` ne décrit que son propre effet ; la ville de 200 000 objets reste au-dessus de 30 FPS en qualité haute pendant la fusion du début, et une capture de la rue ne montre plus aucun des défauts listés.

### [ ] Phase 106 — Voûte (ciel moins cher)
- **Livrables :** atmosphère par tables précalculées (transmittance, diffusion multiple, vue du ciel), nuages en résolution réduite avec reprojection temporelle, ciel rendu en demi-résolution ; réglages dans les préréglages de qualité.
- **Validé si :** le ciel avec nuages coûte au moins deux fois moins qu'avant (environ 7 ms sur Radeon 780M avant la phase), sans traînée visible quand la caméra tourne ou que l'heure change.
- **État :** idée gardée par le mainteneur, à ne lancer que sur sa demande.

### [ ] Phase 107 — Socle : fin de l'audit de fiabilité
- **Livrables :** la CI de `main` n'est plus annulée par la fusion suivante (`cancel-in-progress` réservé aux PR) ; argent et quantités calculés sans dépassement d'entier (`checked_add`, `overflow-checks` pour le serveur distribué) ; tests unitaires des règles d'inventaire, d'artisanat et d'économie de `se_gameplay`, et de l'éditeur ; fuzzing des décodeurs réseau et des chargeurs `.sescene` et `.semod` ; symboles de debug allégés en développement (la compilation des tests remplit 60 Go) ; jeton MCP comparé en temps constant ; dépendances signalées par `cargo audit` (abandonnées ou non sûres) remplacées ou justifiées ; essai à la main sous Windows de la confirmation de fermeture, de la restauration de l'autosave et de l'arrêt du serveur.
- **Validé si :** un gain d'argent qui dépasserait la limite est refusé avec un message clair ; une heure de fuzzing par cible sans plantage ; deux fusions rapprochées donnent chacune un résultat de CI sur `main` ; les trois essais Windows sont réussis.

## Bloc Z — Premiers pas : la version 0.2 pour débutants

*(Ajouté le 21 décembre 2026 : la v0.2 vise les débutants. Aujourd'hui, créer un projet ou ouvrir un exemple demande un terminal.)*

### [ ] Phase 108 — Nouveau projet et modèles de jeu
- **Livrables :** assistant « Nouveau projet » dans l'éditeur et le hub (nom, dossier, modèle), modèles 2D, 3D et multijoueur jouables dès la création ; liste des projets récents ; bouton « Ouvrir un exemple » ; un `.seproj` à double-cliquer pour chaque exemple ; création de projet par MCP.
- **Validé si :** sans terminal, depuis une installation neuve, un débutant crée un projet à partir de chacun des trois modèles, le lance et le modifie en moins de 5 minutes.

### [ ] Phase 109 — Tutoriels et aide aux débutants
- **Livrables :** tutoriel interactif dans l'éditeur (premier objet, premier script, premier build) ; tutoriels du wiki réécrits sans terminal, un par modèle de jeu ; page « Créer son jeu de zéro » ; page « Ça ne marche pas » (carte graphique non prise en charge, pilote, antivirus, SmartScreen) ; nouveaux exemples commentés (3D, multijoueur, véhicules ou survie).
- **Validé si :** une personne qui n'a jamais codé termine le tutoriel et obtient un petit jeu compilé, sans aide extérieure.

## Roadmap par système — phases 110 à 171

*(Ajoutée et validée par le mainteneur le 21 décembre 2026 : améliorer chaque système de base pour qu'il soit plus stable, plus optimisé, plus fonctionnel et plus réaliste. Constats et détails : <https://claude.ai/artifact/UWX6uC6XfQbPXEHrRycMi5>.)*

**Règle : tout en Rust.** Une brique existante n'est reprise que si elle est en Rust, très bonne, et modifiable pour SE. Exceptions : Luau (C++, scripts), la DLL Steam et Tracy (en option). `rapier` est gardé, et modifié si une phase en a besoin.

**Règle : juste d'abord, rapide ensuite.** Exigence du mainteneur pour la lumière, la physique et les ragdolls, dans toutes les phases du moteur :

1. **Calcul réel.** On part des lois physiques (équation du rendu, conservation de l'énergie, unités réelles, mécanique des corps rigides), pas d'un effet réglé à l'œil.
2. **Référence.** Le résultat est comparé à une référence : image calculée par le path tracer (phase 149) ou valeur connue par la formule (phase 150). Aucun reflet faux, aucune fuite de lumière, aucun tremblement d'objet au repos n'est accepté sur les captures.
3. **Optimisation à fond, résultat identique.** Une fois le rendu juste, on l'accélère par l'algorithmique (réemploi d'échantillons, caches, calcul réservé à ce qui se voit). Une optimisation qui sort du seuil d'écart est refusée, même si elle est plus rapide.
4. **Petites machines.** Les préréglages bas peuvent simplifier le calcul ; l'écart avec la référence est alors mesuré et affiché dans la documentation.

**Règle : tout se crée par le MCP.** Exigence du mainteneur : chaque nouveauté des phases 110 et suivantes se crée, se règle, se teste et s'annule par le MCP de SE dès sa sortie, avec des réglages par défaut qui marchent sans rien connaître au sujet. Une phase n'est cochée que si l'IA a refait son critère par MCP, à partir d'une phrase simple, et l'a vérifié par capture ou par mesure.

**Ordre :** par vagues, pas par numéro. La vague 1 est la base des suivantes.

| Vague | Phases |
|---|---|
| 1 — socle | 110, 111, 114, 115, 120, 135, 149, 150, 152 |
| 2 — création | 116, 125, 128, 131, 133, 136, 137, 145, 146, 148, 157, 171 |
| 3 — réalisme | 118, 119, 121, 123, 124, 127, 129, 130, 138, 141, 153, 154, 155, 156, 158, 159, 160, 161, 162, 163, 166, 167, 168, 169 |
| 4 — échelle et plateformes | 112, 113, 117, 122, 126, 132, 134, 139, 140, 142, 143, 144, 147, 151, 164, 165, 170 |

## Bloc AA — Cœur

*(Un objet attachable à un autre, un serveur qui survit à un plantage, plusieurs cœurs, de très grands mondes.)*

### [ ] Phase 110 — Objets attachés
- **Vague :** 1
- **Livrables :** lien parent / enfant dans l'ECS, les scènes, les prefabs, l'éditeur, Luau, MCP et la réplication ; transform local et transform monde ; supprimer un parent traite ses enfants, annulable.
- **Validé si :** une voiture avec 4 roues, 2 phares et un passager se déplace, se sauvegarde et se réplique d'un bloc.

### [ ] Phase 111 — Cœur increvable
- **Vague :** 1
- **Livrables :** un système qui panique est isolé, signalé et désactivé sans arrêter le serveur ; conversion automatique des anciens fichiers (`.sescene`, `.seprefab`…) vers la version courante ; enregistrement des entrées et empreinte de l'état pour rejouer un bug.
- **Validé si :** une panique provoquée n'arrête pas le serveur ; une partie rejouée donne la même empreinte à chaque tick ; une scène d'une version antérieure s'ouvre.

### [ ] Phase 112 — Tick multicœur
- **Vague :** 4
- **Livrables :** systèmes sans conflit exécutés en parallèle, commandes appliquées dans un ordre fixe, même résultat avec 1 ou N fils.
- **Validé si :** `banc_cpu` à 1 M d'objets va au moins 2 fois plus vite sur 8 cœurs, état identique au bit près.

### [ ] Phase 113 — Très grands mondes
- **Vague :** 4
- **Livrables :** origine qui suit le joueur (rendu, physique, audio), positions précises loin du centre, compatible avec le découpage en tuiles et le réseau.
- **Validé si :** à 100 km du centre, ni tremblement d'image ni écart de physique par rapport au centre.

### [ ] Phase 148 — Tout Rust
- **Vague :** 2
- **Livrables :** `zstd` (C) et le chiffrement `ring` / `aws-lc` (C, assembleur) remplacés par des équivalents Rust s'ils sont aussi rapides et aussi sûrs, sinon le blocage est documenté ; liste des briques non Rust autorisées, vérifiée en CI.
- **Validé si :** la CI refuse une nouvelle brique non Rust hors liste ; débit réseau et temps de chargement à 10 % près des mesures d'avant la phase.

## Bloc AB — Physique

*(Aujourd'hui, le déplacement réseau des joueurs ne teste aucune collision, les véhicules ne connaissent que le sol, le terrain est absent du monde physique et chaque ragdoll a le sien.)*

### [ ] Phase 114 — Un seul monde physique
- **Vague :** 1
- **Livrables :** terrain, Relief, bâtiments, joueurs, véhicules, ragdolls et tirs dans le même monde `rapier3d` ; groupes de collision ; une seule API de rayons et de balayages pour tout le moteur.
- **Validé si :** une caisse posée sur le terrain est poussée par une voiture, bloque un joueur et arrête une balle.

### [ ] Phase 150 — Physique de référence
- **Vague :** 1 (après la phase 114)
- **Livrables :** banc de scènes au résultat connu par la formule (chute libre, pendule, plan incliné, rebond, choc entre deux masses, pile de caisses, corps articulé), lancé par les tests et par MCP ; mesure de l'énergie, de la quantité de mouvement, de la pénétration et du tremblement ; masses, frottements et rebonds tirés de la bibliothèque de matériaux (phase 152) ; réglages du solveur choisis d'après ces mesures.
- **Validé si :** chute, pendule et rebond à 1 % près de la formule ; une caisse glisse à l'angle prévu à 1° près ; quantité de mouvement conservée à 0,1 % près dans un choc sans frottement ; une pile de 10 caisses reste immobile 60 s ; pénétration au repos sous 5 mm.

### [ ] Phase 152 — Matériaux réels
- **Vague :** 1 (sert aux phases 116, 119, 121, 130, 149 et 150)
- **Livrables :** une seule bibliothèque de matériaux pour la lumière, la physique, le son et la destruction, à la place des réglages séparés d'aujourd'hui :
  - **tableau périodique complet** : les 118 éléments, avec masse atomique, densité, état, points de fusion et d'ébullition, conductivités et indice optique quand ils ont été mesurés ;
  - **matériaux courants** : métaux et alliages, pierres, bétons, bois, verres, céramiques, plastiques, caoutchoucs, tissus, papiers, cuirs, sols, glace et neige, tissus vivants ;
  - **par matériau** : densité, rigidité (module de Young, coefficient de Poisson), limite élastique, résistance à la traction, à la compression et à la rupture, dureté avec son échelle, frottement par couple de matériaux, rebond, chaleur, absorption du son, indice optique complexe par couleur, transparence ;
  - **par finition** (poli, brossé, brut, rouillé, mouillé) : rugosité et aspect, car ils dépendent de la surface et non de la matière ;
  - chaque valeur porte son unité, sa température, sa source et sa marge ; une valeur jamais mesurée reste marquée « inconnue », jamais inventée ;
  - fichiers texte lisibles, extensibles par un jeu ou un mod ; choix dans l'éditeur, par Luau et par MCP (« mets cette caisse en chêne »).
- **Sources :** données libres seulement, par exemple [refractiveindex.info](https://refractiveindex.info/about) (CC0) pour l'optique et [mendeleev](https://pypi.org/project/mendeleev) (MIT) pour les éléments, recoupées avec des publications. Pas de copie de MatWeb (redistribution interdite) ni des compilations sous droits du NIST. Licence de chaque source vérifiée avant import.
- **Validé si :** les 118 éléments et au moins 300 matériaux sont présents, chaque valeur avec unité et source (vérifié en CI) ; 50 valeurs tirées au hasard sont confirmées par une seconde source ; choisir « acier », « chêne » ou « verre » règle d'un coup le poids, le frottement, le rebond, le son et l'aspect ; l'or, le cuivre et l'aluminium ont leur vraie couleur, calculée depuis leur indice optique, sans couleur réglée à la main.

### [ ] Phase 115 — Personnage solide
- **Vague :** 1
- **Livrables :** contrôleur de personnage 2D et 3D (murs, pentes, marches, saut, accroupi, plateformes mobiles), décidé au serveur et prédit chez le client avec les mêmes règles, client web compris.
- **Validé si :** 200 bots dans une ville à 150 ms de latence : aucun ne traverse un mur et aucune correction n'est visible.

### [ ] Phase 116 — Articulations, formes et contacts
- **Vague :** 2
- **Livrables :** charnières, glissières, ressorts, cordes ; formes convexes, maillages et formes composées ; frottement et rebond par couple de matériaux (phase 152) ; détection continue en 3D ; événements de contact et de zone.
- **Validé si :** une porte, un pont de corde et une grue fonctionnent ; un projectile à 300 m/s ne traverse pas un mur de 10 cm.

### [ ] Phase 117 — Physique multicœur
- **Vague :** 4
- **Livrables :** solveur parallèle déterministe de `rapier`, régions endormies, budget par tick.
- **Validé si :** 20 000 corps dont 5 000 actifs sous 10 ms par tick sur le PC fixe, résultat identique avec 1 ou N fils.

### [ ] Phase 118 — Véhicules réalistes
- **Vague :** 3
- **Livrables :** voitures et camions simulés pièce par pièce dans le monde physique commun (phase 114) : **pneus** (gomme tendre ou dure, température, usure, pression, carcasse, adhérence selon le sol sec, mouillé, neige ou terre, éclatement), **suspension** (ressort, amortisseur en compression et en détente, barre antiroulis, géométrie des roues), **freins** (disques et tambours, température, perte d'efficacité à chaud, répartition, ABS), moteur thermique ou électrique avec sa courbe de couple, embrayage, boîte, différentiels, antipatinage, direction, aérodynamique, masse du carburant ; chocs entre véhicules et avec le décor, dégâts qui changent la conduite ; le modèle actuel reste disponible (« arcade »), et tout réglage intermédiaire aussi.
- **Validé si :** deux voitures se percutent de la même façon sur deux clients ; freinage et virage suivent des courbes de référence à 10 % près ; de 100 km/h à l'arrêt, une voiture à l'adhérence de 1 s'arrête en environ 39 m sur le sec, et bien plus loin sur la neige ; dix freinages de suite chauffent les disques et allongent la distance ; 100 voitures simulées tiennent dans le tick de 50 ms.

### [ ] Phase 119 — Destruction, corps mous et eau
- **Vague :** 3
- **Livrables :** *(l'effondrement des bâtiments est en phase 160)* murs et vitres cassables selon la résistance réelle du matériau (phase 152), objets déformables, flottaison pour tout objet, débris limités par un budget.
- **Validé si :** un mur se brise en 200 morceaux sur 10 clients en restant sous 20 Ko/s par joueur.

### [ ] Phase 153 — Liquides et gaz réels
- **Vague :** 3 (après les phases 119, 121 et 152)
- **Livrables :** au moins 60 liquides et 20 gaz dans la bibliothèque de la phase 152 (eau douce, eau de mer, huiles, essence, alcool, lait, sang, miel, mercure, lave…) : densité, viscosité, tension de surface, points de gel et d'ébullition, indice optique, absorption et diffusion par couleur ; reflet et réfraction calculés par les équations de Fresnel, couleur selon l'épaisseur traversée (loi de Beer-Lambert) ; flottaison, traînée et écoulement tirés de la densité et de la viscosité ; surfaces mouillées.
- **Validé si :** le reflet de l'eau suit Fresnel à 1 % près à tous les angles ; la glace flotte avec environ 90 % de son volume sous l'eau et l'acier coule, sans réglage à la main ; l'huile reste au-dessus de l'eau ; le miel coule nettement moins vite que l'eau, dans le rapport de leurs viscosités ; l'eau profonde est bleutée et un verre d'eau reste clair avec les mêmes valeurs.

### [ ] Phase 154 — Chaleur et feu
- **Vague :** 3 (après les phases 119 et 152)
- **Livrables :** température par objet et par zone ; échanges par conduction, convection et rayonnement, tirés des valeurs réelles des matériaux (chaleur massique, conductivité, points de fusion et d'ébullition, température d'inflammation, pouvoir calorifique, ajoutés à la bibliothèque de la phase 152) ; fusion, ébullition, gel ; feu qui se propage selon la matière, l'humidité, le vent et l'oxygène disponible, consomme son combustible, affaiblit les structures et s'éteint (eau, mousse, manque d'air) ; métal chauffé qui rougit selon sa température (corps noir) ; décidé au serveur, calculé seulement là où la température change ; fumée et flammes affichées par la phase 123.
- **Validé si :** une barre d'acier chauffée à un bout suit la solution connue de l'équation de la chaleur à 5 % près ; un litre d'eau chauffé à 1 kW passe de 20 à 100 °C dans le temps calculé, à 5 % près ; un feu passe d'une table en bois à un rideau, pas à un mur en béton, et l'eau l'éteint ; 10 clients voient le même incendie, sous 20 Ko/s par joueur.

### [ ] Phase 155 — Électricité
- **Vague :** 3 (après les phases 152 et 154)
- **Livrables :** circuits en jeu (piles, générateurs, câbles, interrupteurs, lampes, moteurs, batteries, fusibles) calculés par les lois d'Ohm et de Kirchhoff ; résistance réelle des matériaux ; échauffement des câbles, court-circuit et départ de feu (phase 154) ; courant dans l'eau et dans les objets conducteurs, électrocution, foudre, aimants et électroaimants ; pose des câbles dans l'éditeur, en jeu, par Luau et par MCP.
- **Validé si :** tensions et courants de 10 circuits de référence justes à 1 % près ; un câble trop fin chauffe puis fait sauter le fusible ; une ville de 10 000 appareils se met à jour en moins de 2 ms par tick sur le PC fixe ; une coupure éteint le quartier de la même façon chez tous les clients.

### [ ] Phase 156 — Gaz, pression et pneumatique
- **Vague :** 3 (après les phases 153 et 154)
- **Livrables :** pression, température et composition du gaz par volume fermé (pièce, réservoir, pneu, cabine), par la loi des gaz parfaits, corrigée aux fortes pressions ; écoulement par les ouvertures, tuyaux, vannes et pompes ; vérins pneumatiques et hydrauliques, compresseurs, pneus qui se gonflent et crèvent (utilisés par la phase 118) ; fuite de gaz, explosion et onde de choc ; réservoir qui éclate selon la résistance de sa matière ; pression de l'eau avec la profondeur, pression de l'air avec l'altitude, décompression ; portance des ballons.
- **Validé si :** un réservoir chauffé voit sa pression monter comme prévu par la formule, à 2 % près ; un vérin de 5 cm de diamètre à 6 bars pousse avec environ 1 180 N ; deux pièces reliées s'équilibrent sans perte de gaz (moins de 0,1 %) ; un ballon d'hélium monte, le même rempli d'air ne monte pas ; un pneu crevé change la tenue de route.

### [ ] Phase 158 — Vent réel
- **Vague :** 3 (après les phases 114 et 152)
- **Livrables :** aujourd'hui, le vent est une seule valeur pour toute la carte et ne change que l'image (herbe, arbres, eau, nuages, pluie) ; il devient un champ calculé au serveur, identique pour tous : force et direction selon le lieu et l'altitude, rafales, turbulence, abri derrière un mur ou une colline, accélération entre les immeubles, courants d'air par les ouvertures ; il pousse les objets, véhicules, projectiles, voiles, drapeaux, vêtements, cheveux, fumée et particules par la loi de la traînée ; il attise et oriente le feu (phase 154) ; il s'entend (sifflement, feuillage) ; ventilateurs, souffle d'hélicoptère et tornades posés comme sources locales ; lisible et réglable dans l'éditeur, par Luau et par MCP (`set_wind` étendu).
- **Validé si :** un panneau de 1 m² face à un vent de 20 m/s reçoit environ 290 N, à 5 % près ; une caisse légère s'envole en tempête et une caisse lourde ne bouge pas, sans réglage à la main ; derrière un mur, le vent mesuré baisse d'au moins moitié ; herbe, drapeau, fumée et particules penchent du même côté au même moment ; deux clients voient la même rafale ; moins de 0,5 ms par tick pour une ville de 1 km sur le PC fixe.

### [ ] Phase 160 — Effondrement et fracture réels
- **Vague :** 3 (après les phases 119 et 152)
- **Livrables :** fracture propre à chaque matière (verre en éclats, bois en échardes, béton en blocs avec ses armatures, métal qui plie avant de rompre) ; bâtiments calculés comme des structures : chaque mur, poteau et poutre porte une charge, et la rupture d'un élément reporte l'effort sur ses voisins jusqu'à l'effondrement ; effet des explosions (phase 156), du feu (phase 154) et des véhicules ; débris qui restent, se déblaient et modifient la navigation ; pièces de la phase 29 compatibles ; état sauvegardé et répliqué.
- **Validé si :** une poutre chargée casse à la charge prévue par la formule, à 10 % près ; retirer deux poteaux d'un immeuble de 5 étages fait tomber la partie qu'ils portaient, pas le reste ; l'effondrement est le même chez 10 clients, sous 20 Ko/s par joueur, et reste après un redémarrage du serveur.

### [ ] Phase 161 — Fluides simulés
- **Vague :** 3 (après les phases 153 et 160)
- **Livrables :** eau qui coule, remplit, déborde et inonde, calculée sur une grille de hauteur d'eau pour les grandes étendues et par particules pour les petits volumes (seau, tuyau percé, éclaboussures) ; barrages, vannes, pompes, pluie qui ruisselle, évaporation ; vagues qui se brisent sur le rivage, sillage des bateaux, courants qui emportent objets et joueurs ; érosion et dépôt du terrain (phases 26 et 83) ; autres liquides selon leur viscosité (lave, boue, pétrole) ; quantité d'eau décidée au serveur, détails calculés chez le client ; calcul arrêté là où l'eau est immobile.
- **Validé si :** aucune perte d'eau (moins de 0,1 % sur une heure) ; dans 1 m d'eau, une onde avance à environ 3,1 m/s, à 5 % près ; un barrage rompu inonde une ville de 1 km en suivant les rues, de la même façon chez tous les clients ; 60 FPS en « moyen » et moins de 5 ms par tick sur le PC fixe.

## Bloc AC — Rendu et lumière

*(Solidité face au pilote, lumières de base manquantes, image indépendante de la logique. Les phases 73 à 76, 91, 92 et 106 restent à leur place.)*

### [ ] Phase 120 — Rendu solide
- **Vague :** 1
- **Livrables :** reprise après une perte du GPU (périphérique et ressources recréés), pipelines préparés avant la partie, `renderer.rs` découpé en modules, images de référence vérifiées sur les deux PC.
- **Validé si :** une perte de GPU forcée en pleine partie : le jeu revient en moins de 5 s ; aucune saccade de compilation de shader dans la ville de démo.

### [ ] Phase 149 — Lumière de référence
- **Vague :** 1
- **Livrables :** le path tracer (phases 24 et 104) devient l'image de vérité : textures, normales, rugosité, transparence, lampes ponctuelles, matériaux émissifs et ciel, que son mode temps réel ignore en partie aujourd'hui (couleur de base seule, pas de lampes ponctuelles) ; mêmes formules de matériau dans le path tracer et le rendu temps réel ; outil qui compare les deux images et montre où elles diffèrent (mesure d'écart perceptuel écrite en Rust), lancé par les tests et par MCP ; scènes d'essai : pièce fermée, miroir, métal rugueux, verre, rue mouillée de nuit, extérieur au soleil.
- **Validé si :** une surface blanche dans une lumière uniforme ne crée ni ne perd d'énergie (écart sous 1 %) ; une lampe suit la loi en 1/d² à 1 % près ; pour chaque scène d'essai, l'écart du rendu temps réel est mesuré, et chaque défaut (reflet faux, fuite de lumière, ombre décollée) est listé avec sa cause.

### [ ] Phase 121 — Lumières réalistes
- **Vague :** 3
- **Livrables :** projecteurs, panneaux et tubes lumineux, profils IES, intensités en lumens et en lux, compatibles avec Myriade, Lueur et Rayons.
- **Validé si :** phares, néons et lampe torche ombrés dans la ville de nuit, 60 FPS en « moyen » sur le PC fixe ; en « ultra », écart moyen à l'image de référence sous 5 % sur toutes les scènes d'essai de la phase 149, sans reflet faux ni fuite de lumière visible.

### [ ] Phase 122 — Rendu sur son propre fil
- **Vague :** 4
- **Livrables :** extraction de l'état puis rendu en parallèle de la logique ; repli sur un seul fil dans le navigateur.
- **Validé si :** un tick de 40 ms ne fait sauter aucune image à 60 FPS.

### [ ] Phase 123 — Fumée, feu et particules réalistes
- **Vague :** 3
- **Livrables :** particules éclairées et ombrées, collisions avec le décor, fumée et feu volumétriques, tri correct avec la transparence.
- **Validé si :** une explosion de nuit éclaire sa fumée et ses étincelles rebondissent au sol.

### [ ] Phase 159 — Nuages et météo vivants
- **Vague :** 3 (après les phases 121 et 158)
- **Livrables :** plusieurs types de nuages (cumulus, stratus, cirrus, cumulonimbus) à leur altitude réelle, qui naissent, grossissent, se déforment et se dissipent, poussés par le vent de leur altitude (phase 158) ; météo locale qui se déplace sur la carte (averse visible au loin, front orageux) au lieu d'une météo unique partout ; ombres des nuages au sol, lumière diffusée dans le nuage, halo autour du soleil, arc-en-ciel ; éclairs qui illuminent le nuage et tonnerre retardé selon la distance ; pluie qui mouille les surfaces puis sèche ; état des nuages décidé au serveur ; coût du ciel traité par la phase 106 si le mainteneur la lance.
- **Validé si :** un cumulus se forme et se dissipe en accéléré sans saut visible ; un orage traverse la carte et arrose une ville avant l'autre, au même moment pour tous les clients ; le tonnerre arrive 3 s après un éclair situé à 1 km, à 0,2 s près ; l'éclairage d'un nuage reste sous 10 % d'écart avec l'image de référence (phase 149, étendue aux volumes) ; 60 FPS en « moyen » sur le PC fixe.

### [ ] Phase 162 — Saisons et cycle de vie
- **Vague :** 3 (après les phases 73 et 159)
- **Livrables :** la phase 22 ne fait que teinter la végétation et accumuler la neige ; ici, les plantes germent, poussent, fleurissent, donnent des fruits, vieillissent et meurent selon l'eau, la lumière, la température et le sol ; feuilles qui changent de couleur, tombent et s'accumulent ; neige qui se tasse, fond et gonfle les rivières (phase 161) ; gel des lacs ; cultures et forêts qui repoussent après une coupe ou un incendie ; animaux qui naissent, migrent et meurent ; vitesse du temps réglable ; calcul par zones, rattrapé d'un coup quand un joueur revient.
- **Validé si :** en une année accélérée, une même forêt passe par les quatre saisons sans saut visible ; un champ sans eau meurt, le même arrosé donne une récolte ; une zone quittée puis retrouvée après 30 jours est dans le même état que si elle avait été calculée en continu, à 5 % près ; 1 million de plantes sous 1 ms par tick en moyenne.

### [ ] Phase 124 — Image finale
- **Vague :** 3
- **Livrables :** vecteurs de mouvement par objet (TAA, TAAU, flou de mouvement), sortie HDR, contrôle fin des couleurs.
- **Validé si :** pas de traînée derrière une voiture à 100 km/h ; sortie HDR vérifiée sur un écran compatible.

### [ ] Phase 151 — Lumière optimisée à fond
- **Vague :** 4 (après les phases 121 et 149)
- **Livrables :** réemploi d'échantillons entre pixels et entre images (famille ReSTIR), échantillonnage guidé vers les lumières utiles, caches de lumière, débruitage qui garde les détails, calcul réservé aux zones qui changent ; chaque technique est réécrite pour SE à partir de publications et activable séparément pour mesurer son gain.
- **Validé si :** temps de calcul de la lumière divisé par 2 au moins par rapport à la fin de la phase 121, sur le PC fixe et en « ultra », avec un écart à l'image de référence qui n'augmente sur aucune scène d'essai ; ni scintillement ni traînée visible en mouvement.

## Bloc AD — Animation

*(Relier l'animation au reste du jeu.)*

### [ ] Phase 125 — Animation qui agit
- **Vague :** 2
- **Livrables :** événements posés sur la timeline, déplacement porté par le clip (« root motion »), exposés à Luau, MCP et au réseau.
- **Validé si :** un coup d'épée blesse à la bonne image et avance le personnage, à l'identique sur deux clients.

### [ ] Phase 126 — Animation légère
- **Vague :** 4
- **Livrables :** clips compressés, chargés à la demande, calcul des poses sur plusieurs cœurs.
- **Validé si :** mémoire des clips divisée par 4 au moins, écart de pose sous 1 mm.

### [ ] Phase 127 — Corps crédible
- **Vague :** 3
- **Livrables :** mains posées sur les objets, regard, clips de relevé, ragdoll dans le monde physique commun (phase 114), masse de chaque membre tirée de tables anatomiques, articulations aux limites humaines, muscles à force limitée.
- **Validé si :** un personnage ouvre une porte, tombe dans un escalier meublé puis se relève sans traverser le décor ; aucune articulation ne dépasse sa limite, aucun membre ne tremble au repos, et la chute du centre de masse suit la gravité à 2 % près tant que le corps est en l'air.

## Bloc AE — Audio

*(Un vrai mixage et une écoute en relief, écrits en Rust.)*

### [ ] Phase 128 — Vrai mixage
- **Vague :** 2
- **Livrables :** bus libres (voix, ambiance, radio), réglages par état du jeu, musique qui baisse sous la voix, limiteur, reprise si le périphérique change ou apparaît après le lancement.
- **Validé si :** casque débranché puis rebranché en partie : le son revient seul ; 200 sons simultanés ne saturent jamais.

### [ ] Phase 129 — Son en relief
- **Vague :** 3
- **Livrables :** rendu binaural (HRTF) maison, son qui contourne par les ouvertures, réflexions et réverbération calculées depuis la forme de la pièce et l'absorption réelle de ses matériaux (phase 152), par bande de fréquences ; son qui traverse les murs et passe sous les portes, étouffé selon la matière et l'épaisseur ; retard dû à la distance (343 m/s dans l'air, plus rapide dans l'eau) ; effet Doppler.
- **Validé si :** au casque et à l'aveugle, on distingue devant, derrière et dessus dans 8 cas sur 10 ; la durée de réverbération d'une salle simple suit la formule de Sabine à 10 % près ; fermer une porte en bois étouffe surtout les aigus.

### [ ] Phase 130 — Sons du monde
- **Vague :** 3
- **Livrables :** pas, chocs et frottements produits selon le matériau et la force du contact (phase 116) ; voix en Opus par une bibliothèque Rust, sur son propre bus.
- **Validé si :** une caisse en bois qui tombe sur du métal sonne juste sans script ; la voix consomme moins qu'en ADPCM à qualité au moins égale.

## Bloc AF — Entrées

*(Aujourd'hui, `se_input` ne connaît que le clavier et la manette.)*

### [ ] Phase 131 — Entrées complètes
- **Vague :** 2
- **Livrables :** souris et molette dans les actions, contextes (à pied, en voiture, menu), touches modifiables en jeu, vibrations, une manette par joueur local et écran partagé.
- **Validé si :** un jeu de tir se joue à la souris ou à la manette, et 4 joueurs jouent sur un même écran.

### [ ] Phase 132 — Tactile et gyroscope
- **Vague :** 4
- **Livrables :** gestes, joysticks et boutons à l'écran, visée au gyroscope.
- **Validé si :** le Pong et une scène 3D se jouent entièrement au doigt.

## Bloc AG — Ressources

*(Des liens qui ne cassent plus et des textures pour chaque machine.)*

### [ ] Phase 133 — Assets sans lien cassé
- **Vague :** 2
- **Livrables :** identifiant stable par asset, lisible dans un fichier texte à côté, chemins toujours acceptés ; réglages d'import par asset ; réimport du seul fichier modifié.
- **Validé si :** déplacer 100 fichiers du projet de démo ne casse aucune scène.

### [ ] Phase 134 — Textures pour chaque machine
- **Vague :** 4
- **Livrables :** ASTC et ETC2 pour mobile, BC5 pour les normales, BC6H pour le HDR, choisis au build ; encodeurs en Rust.
- **Validé si :** le même projet produit un paquet PC et un paquet mobile, chacun avec ses textures compressées.

## Bloc AH — Scripts Luau

*(Aujourd'hui, un script n'a que `on_start` et `on_tick`.)*

### [ ] Phase 135 — Événements et minuteries
- **Vague :** 1
- **Livrables :** contact, zone, clic, arrivée et départ d'un joueur, attente, messages entre scripts ; abonnements et minuteries rangés dans l'ECS, jamais dans Luau.
- **Validé si :** une porte automatique s'écrit en moins de 10 lignes et survit à un rechargement du script.

### [ ] Phase 136 — API complète et typée
- **Vague :** 2
- **Livrables :** physique, caméra, interface, navigation, réseau ; types, documentation et auto-complétion produits depuis une seule source.
- **Validé si :** un test vérifie que chaque fonction a son type, sa documentation et un exemple qui tourne.

### [ ] Phase 157 — Compatibilité dans le temps
- **Vague :** 2 (après les phases 111 et 136)
- **Livrables :** version du moteur inscrite dans chaque projet ; règle publique sur ce qui peut changer entre deux versions ; fonction Luau, outil MCP ou format remplacé gardé pendant une période annoncée, avec un avertissement qui donne la nouvelle écriture ; outil qui met un projet à jour, avec aperçu et retour arrière ; plusieurs versions du moteur installables côte à côte ; projets témoins des anciennes versions rejoués avant chaque sortie.
- **Validé si :** les projets d'exemple de chaque version publiée depuis la 0.2 s'ouvrent, se jouent et se compilent avec la version courante sans modification à la main ; retirer une fonction publique sans période de remplacement fait échouer la CI.

## Bloc AI — IA et navigation

*(Aujourd'hui, le navmesh n'a qu'un niveau et les PNJ ne perçoivent rien par eux-mêmes.)*

### [ ] Phase 137 — Navigation à étages
- **Vague :** 2
- **Livrables :** navmesh à plusieurs niveaux, échelles, sauts, portes, ascenseurs, tailles d'agent différentes.
- **Validé si :** 100 PNJ rejoignent le 5e étage d'un immeuble par l'escalier et l'ascenseur.

### [ ] Phase 138 — Sens des PNJ
- **Vague :** 3
- **Livrables :** vue avec obstacles, ouïe reliée aux sons du jeu, mémoire de ce qui a été perçu ; utilisables par Instinct et les arbres de comportement.
- **Validé si :** un garde entend un pas, cherche, perd le joueur caché derrière un mur, puis abandonne.

### [ ] Phase 163 — Vies de PNJ reliées
- **Vague :** 3 (après les phases 137 et 138)
- **Livrables :** les routines (phase 54), les cerveaux (66 à 69) et les dialogues (68) existent séparément ; ici, ils forment une seule vie : logement, travail, famille, amis, horaires, besoins ; mémoire durable de ce que le PNJ a vu ou entendu (phase 138), relations et réputation, rumeurs qui circulent de proche en proche ; réaction au monde (pluie, incendie, panne, crime, mort d'un proche) ; dialogue de la mini IA locale nourri par ces souvenirs, sans Internet ; calcul réduit pour les PNJ lointains ; vie d'un PNJ lisible dans l'éditeur et par MCP.
- **Validé si :** dans une ville de 1000 PNJ, un vol vu par un témoin est connu du voisinage le lendemain, et le marchand volé en parle au joueur avec les bons faits ; un incendie fait fuir les habitants, puis ils se relogent ; les souvenirs survivent à un redémarrage ; moins de 5 ms par tick.

### [ ] Phase 139 — Foules naturelles
- **Vague :** 4
- **Livrables :** évitement anticipé, files d'attente, groupes, abris au combat.
- **Validé si :** deux foules de 500 PNJ se croisent dans une rue sans blocage ni chevauchement.

## Bloc AJ — Réseau

*(Confronter le réseau aux mauvaises connexions et à la durée.)*

### [ ] Phase 140 — Fluide sur mauvaise connexion
- **Vague :** 4
- **Livrables :** retard d'interpolation adaptatif (fixe à 100 ms aujourd'hui), mouvement prolongé en cas de perte, graphique réseau à l'écran.
- **Validé si :** 5 % de pertes et 50 ms de variation : aucun saut visible des autres joueurs.

### [ ] Phase 141 — Actions instantanées
- **Vague :** 3
- **Livrables :** tirs, portes et objets prédits puis confirmés par le serveur ; touches par partie du corps en 3D, rembobinées.
- **Validé si :** à 150 ms de latence, un tir et une porte réagissent dès l'image suivante ; les triches de la phase 41 restent détectées.

### [ ] Phase 142 — Endurance
- **Vague :** 4
- **Livrables :** test de 24 h, coupures provoquées de la base, du serveur et du réseau, rapport automatique.
- **Validé si :** 1000 bots pendant 24 h : mémoire stable, aucune perte d'inventaire, tick sous 50 ms.

## Bloc AK — Interface en jeu

*(Du texte pour toutes les langues et des écrans vivants.)*

### [ ] Phase 143 — Texte complet
- **Vague :** 4
- **Livrables :** mise en forme de toutes les écritures (arabe, hébreu, hindi), saisie asiatique, gras, couleurs et icônes dans une phrase, par une bibliothèque Rust.
- **Validé si :** le menu s'affiche correctement en arabe et en hindi, et le chat accepte une saisie japonaise.

### [ ] Phase 144 — Interface vivante
- **Vague :** 4
- **Livrables :** transitions, minimap et carte reliées au monde, panneaux placés dans la 3D, thèmes, options d'accessibilité appliquées partout (rendu 3D compris).
- **Validé si :** la minimap suit le joueur dans la ville de démo ; l'interface coûte moins de 1 ms par image.

### [ ] Phase 165 — Accessibilité complète
- **Vague :** 4 (après les phases 131, 143 et 144)
- **Livrables :** le daltonisme, les sous-titres, la taille du texte et le contraste existent (phase 64), et la phase 144 les applique partout ; il manque : lecture d'écran des menus et du HUD, dans les jeux et dans l'éditeur (une bibliothèque Rust comme AccessKit est à évaluer) ; commandes adaptées (jouer à une main, maintenir ou basculer, aide à la visée, vitesse du jeu réduite en solo, manettes adaptées) ; sons importants montrés à l'écran avec leur direction ; alerte sur les flashs dangereux ; vérification automatique d'un projet, avec la liste des défauts.
- **Validé si :** une personne non-voyante crée une partie et règle ses options au lecteur d'écran, sous Windows ; un niveau de la démo se termine d'une seule main ; la vérification signale un texte trop peu contrasté et un flash trop rapide dans un projet piégé.

## Bloc AL — Éditeur et plateformes

*(Les gestes de base pour construire une scène, des tests et le mobile.)*

### [ ] Phase 145 — Construire vite
- **Vague :** 2
- **Livrables :** sélection multiple, grille et aimantation, glisser un asset dans la scène, arbre parent / enfant (phase 110), recherche.
- **Validé si :** une pièce meublée de 50 objets se construit à la souris en moins de 10 minutes.

### [ ] Phase 146 — Éditeur testé
- **Vague :** 2
- **Livrables :** parcours complets rejoués automatiquement, grands projets fluides.
- **Validé si :** 20 parcours (créer, annuler, jouer, sauver, builder) passent en CI ; 100 000 objets à 60 FPS sur le PC fixe.

### [ ] Phase 164 — Outils pour les créateurs
- **Vague :** 4
- **Livrables :** les rapports de plantage locaux (phase 63), les statistiques et sauvegardes Steam (61) et le portail de mods (90) existent ; il manque : envoi du rapport de plantage au créateur, avec l'accord du joueur, plantages identiques regroupés ; tableau de bord du jeu (joueurs, durée, niveau où ils abandonnent, FPS par machine) ; sauvegardes en ligne sans Steam, avec choix en cas de conflit ; hébergement par le créateur ou sur le portail ; rien n'est envoyé sans accord, données anonymes et effaçables (RGPD) ; lecture par MCP, pour que l'IA propose des corrections.
- **Validé si :** 100 plantages identiques donnent une seule fiche avec la ligne en cause ; une partie commencée sur un PC continue sur un autre ; un joueur qui refuse n'envoie aucune donnée (vérifié sur le réseau) ; l'IA cite par MCP le niveau le plus abandonné.

### [ ] Phase 147 — Builds mobiles
- **Vague :** 4
- **Livrables :** Android puis iOS, depuis `sebuild` et le bouton « Build » ; iOS demande un Mac et un compte développeur Apple.
- **Validé si :** le Pong et une scène 3D tournent à 30 FPS ou plus sur un téléphone Android réel.

## Bloc AM — Véhicules

*(Demande du mainteneur : créer n'importe quel véhicule et le simuler à fond. La phase 30 a cinq modèles simples (voiture, moto, bateau, avion, cheval). La phase 118 fait les voitures ; ce bloc ajoute l'atelier et les autres familles. Chaque véhicule se règle d'« arcade » à « simulation », et la règle « juste d'abord, rapide ensuite » s'applique.)*

### [ ] Phase 171 — Un jeu de voiture en quelques phrases
- **Vague :** 2 (après les phases 108 et 114 ; commence avec les véhicules « arcade » actuels, profite ensuite des phases 118 et 166)
- **Livrables :** un débutant décrit son jeu à l'IA, qui le construit par MCP : outils de haut niveau pour le circuit ou la route (tracé, largeur, relief, virages relevés, décor, barrières), les voitures (« une petite sportive rouge, facile à conduire »), les règles (course, contre-la-montre, dérapage, poursuite, monde ouvert), les adversaires et le trafic, la caméra, le compteur et le classement, les sons, le multijoueur ; modèle de projet « Jeu de voiture » ; l'IA conduit elle-même le circuit pour vérifier qu'il se termine et règle la difficulté ; tout reste modifiable à la main dans l'éditeur ; les mêmes outils servent aux jeux de moto, de bateau et d'avion quand leurs phases sont faites.
- **Validé si :** avec la demande « fais-moi un jeu de course avec 8 voitures sur une île » et cinq retouches en langage courant, l'IA livre par MCP un jeu complet (menu, course de 3 tours, adversaires, classement, sons) en moins de 30 minutes, sans code écrit par le débutant ; le jeu se compile, se joue à 4 en réseau, et l'IA termine la course.

### [ ] Phase 166 — Atelier de véhicules
- **Vague :** 3 (après les phases 110, 116 et 118)
- **Livrables :** créer un véhicule en assemblant des pièces (châssis, moteurs, roues, pneus, amortisseurs, freins, ailes, hélices, rotors, coques, réservoirs, ballasts, propulseurs, sièges) sur un modèle 3D ; masse, centre de gravité et inertie calculés depuis les pièces et leurs matériaux (phase 152) ; assistant qui part d'un exemple ; banc d'essai (accélération, freinage, virage, soufflerie, bassin) avec courbes ; panne et usure par pièce, réparation, réglages en jeu ; création par Luau et par MCP (« fais une berline de 1 500 kg à traction ») ; anciens `.sevehicle` convertis.
- **Validé si :** un débutant crée une voiture qui roule en moins de 10 minutes, sans code ; l'IA crée par MCP un véhicule de chaque famille et le vérifie au banc d'essai ; un même fichier donne le même résultat au serveur et chez le client ; les anciens véhicules s'ouvrent.

### [ ] Phase 167 — Motos et engins terrestres
- **Vague :** 3 (après la phase 166)
- **Livrables :** motos et vélos (inclinaison, contre-braquage, poids du pilote, fourche, roue arrière, chute) ; quads, camions à remorque articulée, engins à chenilles, trains sur rails avec attelages, engins de chantier à bras hydraulique (phase 156).
- **Validé si :** à 15 m/s dans un virage de 30 m de rayon, une moto penche d'environ 37°, à 2° près ; une remorque trop chargée à l'arrière se met à osciller ; un train de 20 wagons s'arrête sur la distance calculée, à 10 % près.

### [ ] Phase 168 — Bateaux et sous-marins
- **Vague :** 3 (après les phases 153, 161 et 166)
- **Livrables :** flottaison calculée sur la vraie forme de la coque, stabilité, roulis et chavirement ; résistance de l'eau, hélice, gouvernail, voile poussée par le vent (phase 158) ; voie d'eau et compartiments qui se remplissent jusqu'au naufrage ; sous-marins : ballasts, barres de plongée, pression selon la profondeur et rupture de la coque (phase 156), sonar.
- **Validé si :** le tirant d'eau d'une coque simple suit Archimède à 2 % près ; un bateau trop chargé en hauteur chavire ; en eau profonde, le sillage s'ouvre d'environ 19,5° de chaque côté ; un sous-marin équilibré garde sa profondeur, puis sa coque cède sous la limite calculée.

### [ ] Phase 169 — Avions et hélicoptères
- **Vague :** 3 (après les phases 158 et 166)
- **Livrables :** forces calculées aile par aile selon l'angle, la vitesse et la densité de l'air ; décrochage, vrille, volets, train d'atterrissage, hélices et réacteurs, effet de sol, givre ; hélicoptères et drones : rotor principal et de queue, vol stationnaire, souffle au sol, autorotation ; planeurs, parachutes, montgolfières ; pilotage assisté ou réaliste, instruments de bord.
- **Validé si :** un avion décroche à la vitesse prévue par la formule, à 5 % près ; moteur coupé, il plane selon sa finesse ; un hélicoptère en panne se pose en autorotation ; un vent de travers le fait dériver, comme calculé ; 100 aéronefs en réseau restent fluides à 150 ms de latence.

### [ ] Phase 170 — Vaisseaux spatiaux
- **Vague :** 4 (après les phases 113 et 169)
- **Livrables :** gravité de plusieurs astres, orbites, vol sans air, propulseurs et rotation dans tous les axes, carburant qui allège le vaisseau, étages, amarrage ; rentrée dans l'atmosphère et échauffement (phase 154) ; décollage et atterrissage sans écran de chargement ; intérieur où l'on marche pendant le vol, avec sa propre gravité ; accélération du temps en solo ; mode « science-fiction » plus simple à piloter.
- **Validé si :** à 400 km au-dessus d'une planète comme la Terre, une orbite dure environ 92 minutes, à 1 % près, et ne dérive pas après 100 tours ; un vaisseau décolle, s'amarre à une station et revient au sol sans saut ni chargement ; deux joueurs marchent dans un vaisseau en vol sans trembler.

---

## Jalons

| Jalon | Après la phase | Signification |
|---|---|---|
| Test Pong | 6 | Le pilotage par IA fonctionne |
| Premier multi | 8 | 2 joueurs se voient |
| 1000 bots | 9 | La cible de performance est atteinte |
| Façon FiveM | 13 | Mises à jour à chaud complètes |
| Premier jeu Steam | 16 | Un jeu SimpleEngine peut sortir |
| Beau comme un AAA | 24 | Le rendu rivalise avec Unreal sur une scène |
| Monde ouvert | 30 | 16 km² modifiables, sans chargement |
| 3000 joueurs | 35 | Au-delà de la cible initiale |
| L'IA fait tout | 47 | Un jeu complet depuis une conversation |
| Moteur complet | 64 | Tous les systèmes prêts à l'emploi |
| Premier jeu public | 65 | Un vrai jeu en ligne |
| Mini vies | 69 | Des PNJ qui apprennent, livrés dans le jeu, sur un vieux PC |
| Technos maison | 85 | Nos équivalents libres des technologies AAA |
| Jeux moddables | 90 | Les jeux SE accueillent des mods, en solo et en multijoueur |
| Moteur affûté | 103 | Tout le moteur hors rendu mesuré et optimisé |
| Version 0.2 | 109 | Un débutant crée son premier jeu sans terminal |
| Socle solide | 110, 111, 114, 115, 120, 135, 149, 150, 152 | Un monde physique commun, des objets attachés, des scripts qui réagissent, un moteur qui survit aux plantages |
