# Décisions techniques — SimpleEngine

Toutes les décisions ci-dessous sont **validées**. Ne pas les modifier sans l'accord du mainteneur.
Version détaillée (options écartées, avantages/inconvénients) : guide « Moteur de jeu IA – Choix techniques à faire ».

## Identité

| Sujet | Décision |
|---|---|
| Nom | SimpleEngine, par SimpleGames |
| Extensions | Préfixe `.se` |
| Licence | Logiciel libre, modèle Blender (2026-12-20) : GNU GPL v3 ou ultérieure (`LICENSE`) + exception « Jeux libres » 1.0 (`EXCEPTION-JEUX.md`). Jeux et contenus créés : à leurs auteurs, vendables sans redevance, Steam/consoles autorisés ; modifications du moteur distribuées : publiées sous la même licence. Forks permis mais attribution « Basé sur SimpleEngine » obligatoire et nom/logo réservés (`TRADEMARK.md`). Thomas garde le droit de relicencier (voir `CONTRIBUTING.md`) |
| Vision | Objectif premier (2026-12-21) : **permettre à tout le monde de créer un jeu vidéo**. L'IA prend en charge la technique ; le moteur est optimisé pour les sujets pointus (multijoueur massif, mobile, 2D et 3D, rendu, réseau…) afin qu'un débutant réalise un jeu ambitieux qui demanderait sinon des semaines de développement |
| Cible | 1000 joueurs par serveur |
| Genres | Tous genres ; optimisations poussées pour le rythme lent en ligne : MMO, survie, RP, Life, type Sims |
| Plateforme | Windows (client), cible Steam ; serveur Windows + Linux |
| Distribution du moteur | Installeur maison **SimpleEngine Setup** (Rust, made by SimpleGames, écrans Braise + Atelier + Hub retenus le 2026-12-20, accueil animé au lancement depuis le 2026-12-24) ; releases GitHub par tag `vX.Y.Z` avec installeur, version portable, zip des sources et `SHA256SUMS.txt` |
| Dépôt | `main` protégée, fusion par pull request uniquement, seuls le mainteneur et son assistant IA fusionnent, via le contournement administrateur ; les autres PR exigent son approbation (2026-12-20) |
| Signature de code | Aucune pour l'instant (2026-12-20) : certificat jugé trop cher (100 à 300 € par an). L'avertissement SmartScreen est documenté (README, wiki) et chaque release publie `SHA256SUMS.txt` |

## Moteur

| Sujet | Décision | Raison |
|---|---|---|
| Langage | Rust | Perf, fiabilité, binaire natif |
| ECS | `bevy_ecs` seul | Systèmes et requêtes prêts, composants sérialisables pour le MCP |
| Boucle | Pas fixe (20 Hz serveur), rendu libre interpolé | Déterminisme, tests IA (`step(n)`) |
| Rendu | `wgpu` + `winit` | Standard Rust, multi-API |
| Dimension | 2D d'abord, 3D ensuite | Périmètre maîtrisé |
| Style 2D | HD et pixel art, filtrage par projet ou par asset | Mélange possible |
| Résolution | Résolution virtuelle + upscale, mode hybride plus tard | Simple, gère 16:9 et 16:10 |
| Repère | Y vers le haut, 1 unité = 1 m | |
| Assets | PNG, OGG, .glb | Formats ouverts, export Blender natif |

## Scripting

| Sujet | Décision | Raison |
|---|---|---|
| Langage | Luau via `mlua` | Syntaxe Lua connue, typage optionnel, sandbox intégrée, très connu des IA |
| Règle | L'état vit dans l'ECS, jamais dans Luau | Hot reload sans perte |
| Événements (phase 135) | Fonctions nommées (`on_enter`, `timer.after(2, "close")`), jamais de fonction Luau gardée ; pas de `wait()` qui suspend un script | Une fonction ou une coroutine en attente serait perdue au rechargement et ne se sauvegarde pas |
| Zones | Composant `Zone` testé sur la position des entités, sans rapier | Les joueurs réseau n'ont pas de corps physique ; marche en 2D, en 3D et sans physique |
| Ordre d'un tick de scripts | `on_start`, événements et messages, minuteries, `on_tick` ; un message est reçu au tick suivant | Déterministe, aucune boucle infinie de messages |

## Éditeur et IA

| Sujet | Décision |
|---|---|
| Éditeur | `egui` + `egui_dock` (Viewport, Console, Journal IA, Hiérarchie, Inspecteur, Assets) |
| Pixel art | Éditeur intégré + outils MCP (dessin, palette, calques, animation, import Aseprite) |
| MCP | `rmcp`, HTTP `127.0.0.1` (défaut) + stdio, token, permissions par client |
| IA locale | Via client MCP externe (LM Studio, Simple Code) — pas de chat intégré |
| Commandes | Éditeur, MCP et scripts passent par le même système `Command` (undo/redo, journal) |

## Multijoueur

| Sujet | Décision |
|---|---|
| Modèle | Serveur autoritaire headless + clients |
| Transport | `renet2` (UDP) |
| Réplication | Composants marqués, maison |
| Tick | 20 Hz (10 Hz entités lointaines) |
| AOI | Grille, cellules ~50 m |
| Bande passante | Delta + quantification + priorité par distance, < 20 Ko/s par joueur |
| Prédiction | Déplacement du joueur local uniquement ; interpolation pour les autres |
| Persistance | PostgreSQL (`sqlx`), par lots + à la déconnexion |
| Objectif MVP | 200 bots stables, puis 1000 |

## Contenu et mises à jour

| Sujet | Décision |
|---|---|
| Organisation | Ressources façon FiveM (`server/`, `client/`, `shared/`, `assets/`, manifeste `.seres`) |
| Niveau 1 | Scripts rechargés à chaud, aucune déconnexion |
| Niveau 2 | Streaming d'assets par hash et manifeste, purge du cache, chargement par zone |
| Niveau 3 | Annonce, sauvegarde, écran de mise à jour, reconnexion auto, `respawn_mode` |
| Exe client | Mis à jour par Steam ; version de protocole vérifiée au handshake |

## Autres briques

| Sujet | Décision |
|---|---|
| Input | Système d'actions (`input.toml`), `winit` + `gilrs` |
| Audio | `kira`, console de mixage à bus libres (phase 128) |
| Physique 2D | AABB maison, puis `rapier2d` côté serveur |
| UI en jeu | Maison + `taffy` (egui réservé à l'éditeur) |
| Texte de l'UI en jeu | `ab_glyph` (rastérisation, police variable), mise en forme par Parley depuis la phase 143 + police Manrope (OFL, celle du thème Forge). Ajouté en phase 7 : `taffy` ne dessine pas le texte |
| Résolution de l'UI | Virtuelle (720 de haut), mise à l'échelle de l'écran ; texte rastérisé à la taille réelle |
| Sortie audio absente | Le mixage avance en silence et la sortie est reprise dès qu'un périphérique apparaît (phase 128) |
| Localisation | Clés + JSON par langue, import/export CSV |
| Sauvegardes | Serveur : PostgreSQL. Client : réglages locaux en JSON versionné |
| Build | Runtime release + `.sepak` (zip), bouton « Build » dans l'éditeur |
| Steam | `steamworks` dans `crates/platform`, derrière une feature |

## Extensions de fichiers

| Extension | Contenu | Format |
|---|---|---|
| `.seproj` | Projet de jeu | TOML |
| `.sescene` | Scène / carte | JSON |
| `.seprefab` | Modèle d'entité | JSON |
| `.seres` | Manifeste de ressource | TOML |
| `.sepak` | Archive d'assets | Zip |
| `.semanifest` | Hash des assets (streaming) | JSON |
| `.seserver` | Config serveur | TOML |
| `.sesprite` | Sprite pixel art éditable | JSON |
| `.seanim` | Animations de spritesheet | JSON |
| `.sepalette` | Palette | JSON |

## Conventions du workspace (phase 0)

| Sujet | Décision | Raison |
|---|---|---|
| Édition Rust | 2024, `resolver = "3"`, toolchain `stable` | Dernière édition stable |
| Noms de paquets | `se_<nom>` pour les bibliothèques, nom court pour les binaires | `core` entre en conflit avec le crate `core` de Rust |
| Lints | `clippy::unwrap_used` et `expect_used` en `deny`, `unsafe_code` en `deny` | Applique la règle d'or n° 8 automatiquement (`#[allow]` local si un jour `unsafe` est indispensable, ex. FFI) |
| CI | Locale (`scripts/ci.sh`, `scripts/ci.ps1`) | Phase 0 ; GitHub Actions possible plus tard |

## Rendu (phase 1)

| Sujet | Décision | Raison |
|---|---|---|
| Versions | `wgpu` 31, `winit` 0.30 (0.31 encore en bêta), `glam` 0.34, `image` 0.25 (PNG seul) | Dernières versions stables |
| Dépendances ajoutées hors liste | `bytemuck` (envoi des sommets au GPU sans `unsafe`), `pollster` (attendre l'init wgpu sans `tokio`, réservé au réseau) | Minuscules, standard de l'écosystème wgpu |
| Caméra | `Camera2d` : hauteur visible fixe en mètres (`view_height`) ; la largeur suit le ratio de la fenêtre | Pas de déformation au redimensionnement ; la résolution virtuelle + upscale viendra avec la mise à l'échelle pixel parfaite |
| Pivot des sprites | Centre du sprite | Convention la plus simple pour rotation/physique plus tard |
| Couleurs | Textures et surface en sRGB | Les PNG s'affichent avec leurs vraies couleurs |
| Filtrage | Défaut du projet (`nearest` par défaut) + surcharge par sprite (`Sprite::filter`) ; deux samplers créés une fois, choisis à chaque dessin | Bascule instantanée sans recharger les textures |
| Backends GPU | Windows : Vulkan + DX12 uniquement ; autres OS : tous. `WGPU_BACKEND` force un choix | Le pilote OpenGL d'AMD, chargé même inutilisé, plantait la démo à la fermeture (5 sur 30 lancements, 0 sur 50 sans OpenGL) |
| Vsync | Activée par défaut (`AutoVsync`), coupable (`set_vsync`) | 60 FPS stables sur écran 60 Hz |
| Tests GPU | Rendu hors écran réel (`OffscreenRenderer`), ignoré sans GPU sauf `SE_REQUIRE_GPU=1` | Vérifie le rendu sans fenêtre, réutilisable pour `screenshot` (phase 5) |

## ECS, scènes et boucle (phase 2)

| Sujet | Décision | Raison |
|---|---|---|
| Versions | `bevy_ecs` 0.20 (sans fonctions par défaut, `std` seul), `serde` 1, `serde_json` 1 ; MSRV du workspace relevée de 1.85 à 1.95, puis alignée sur **1.100** (2026-12-20) | Exigence de `bevy_ecs` 0.20, puis demande du mainteneur : tout le monde sur la dernière version de Rust ; `rust-toolchain.toml` épingle `1.100` pour que la CI et les contributeurs voient les mêmes lints |
| Exécution des systèmes | Un seul fil (`SingleThreadedExecutor`, feature `multi_threaded` désactivée), ordre d'ajout | Logique déterministe (règle d'or n° 4) ; le parallélisme pourra revenir plus tard sur des systèmes isolés |
| Crates | `se_ecs` = composants + registre (sans GPU) ; `se_core` = `Engine`, pas fixe, scènes, headless ; binaire `client` créé dès la phase 2 comme runtime du jeu | Le serveur headless n'embarque pas wgpu ; le client recevra le réseau en phase 8 |
| Composants de base | `Transform` 2D (`translation` Vec2, `rotation` en radians anti-horaire, `scale`), `Sprite` (`image` relatif au dossier `assets/`, `size` en mètres, `color`, `filter` optionnel), `Name` | 2D d'abord ; la rotation est appliquée au rendu (ajout de `rotation` à `se_render::Sprite`) |
| Registre | Nom texte ↔ type (`ComponentRegistry`) ; seuls les composants enregistrés sont sauvegardés | Mêmes noms pour les scènes et les futurs outils MCP ; l'état interne (`PreviousTransform`, `SceneOrder`) n'est jamais écrit |
| Format `.sescene` | `{"version": 1, "entities": [{"components": {"Nom": …}}]}`, indenté 2 espaces, tableaux simples sur une ligne, composants triés, champs dans l'ordre du code | Lisible et diff-able ; la place `components` laisse de la marge pour un futur `id` / `prefab` |
| Déterminisme du fichier | `serde_json` avec `arbitrary_precision` (f32 écrits au plus court : `0.6` et non `0.6000000238418579`) et `preserve_order` | Sauvegarde → rechargement → sauvegarde identique octet pour octet |
| Ordre des entités | Composant interne `SceneOrder` posé au chargement ; sauvegarde dans l'ordre du fichier puis des créations | Ne dépend pas de la réutilisation des index d'entités de `bevy_ecs` |
| Chargement | Tout ou rien : une entité invalide annule le chargement, la scène actuelle reste intacte ; l'erreur donne le numéro et le nom de l'entité | Erreurs lisibles par une IA (règle d'or n° 7) |
| Pas fixe | `FixedClock` : 20 Hz par défaut (1 à 1000 Hz), rattrapage plafonné à 5 ticks par image (le retard au-delà est abandonné) | Pas de « spirale de la mort » si une image est lente |
| Interpolation | Snapshot du `Transform` dans `PreviousTransform` avant chaque tick ; rendu = mélange avec `alpha` ; rotation par le plus court chemin | Rendu fluide à n'importe quel FPS avec une logique à 20 Hz |
| Headless | `run_headless` : échéances absolues (`début + n × pas`) en temps réel, ou `--fast` sans attente ; pas de gestion de Ctrl+C pour l'instant | Pas de dérive ; arrêt propre par `--ticks N` (Ctrl+C viendra avec le serveur, phase 8) |

## Commandes (phase 3)

| Sujet | Décision | Raison |
|---|---|---|
| Identifiants | `EntityId(u64)` stable, attribué par `IdAllocator` (jamais réutilisé) ; `assign_ids` en donne aux entités chargées d'une scène ; non sauvegardé dans `.sescene` pour l'instant | Les `Entity` de `bevy_ecs` changent quand une entité supprimée est restaurée par undo |
| Annulation | Chaque `Command::apply` renvoie sa commande inverse (pas de copie du monde) ; la suppression mémorise composants + place dans la scène | Léger en mémoire, l'ordre de sauvegarde est conservé après undo |
| Atomicité | Une commande échouée ne modifie rien ; `Batch` est tout ou rien | Erreurs sûres pour l'IA |
| Historique | 1000 pas d'undo, journal de 10 000 entrées (y compris les échecs), sources `Editor` / `Mcp {client, tool}` / `Script {file}` / `Engine` | Journal IA de l'éditeur et `get_logs` |
| Dépendances | `se_command` dépend de `se_core` (pour `SceneOrder`) et `se_ecs`, sans GPU | Utilisable par le serveur headless |

## Scripts Luau (phase 4)

| Sujet | Décision | Raison |
|---|---|---|
| Versions | `mlua` 0.12 (features `luau`, `send`), `notify` 9 | Luau compilé depuis les sources (C++), pas de dépendance système |
| Sandbox | `Lua::sandbox(true)` + bibliothèques `math`, `string`, `table`, `utf8`, `bit32` seulement ; pas de `require`, `loadstring`, `io`, `os` | Aucun accès fichiers, réseau ou OS |
| Environnement | Un environnement par script (`__index` → API → globales), **gelé après le chargement** : écrire une globale pendant `on_tick` est une erreur avec un rappel « l'état doit vivre dans l'ECS » | Applique la règle d'or n° 1 ; recharger un script ne perd rien |
| Attache | Composant `Script { path }` ; `on_tick(self, dt)` appelé chaque tick, entités triées par `EntityId` | Déterministe |
| API | `entity.get/set/remove/create/delete/exists`, `world.query(...)`, `world.tick()`, `log.info/warn/error` ; composants en tables (tableaux JSON = séquences Luau, indice 1) | Mêmes noms et formats que les scènes et le MCP |
| Commandes | Les écritures des scripts passent par `Command::apply` mais **pas par l'historique undo** | Le jeu en cours n'est pas annulable (l'éditeur restaurera la scène à l'arrêt, phase 6) ; évite 20 entrées par seconde |
| Fonctions de l'API | Créées pour chaque tick via `Lua::scope` (emprunt du monde sans `unsafe`) | Respecte `unsafe_code = deny` |
| Hôte | `ScriptHost` stocké comme ressource non-Send, exécuté par le système exclusif `run_scripts` dans la logique à pas fixe | Fonctionne en headless comme en fenêtre |
| Rechargement | `notify` sur le dossier ; rechargé seulement si le texte change ; en cas d'erreur l'ancienne version reste active | Pas de coupure en cours d'édition |
| Erreurs | Fichier + ligne extraits du message Luau, une même erreur d'exécution n'est notée qu'une fois | Console lisible, `get_logs` (phase 5) |
| Boucle infinie | Interruption Luau après 250 ms par appel, 2 s au chargement et dans `on_start` (`set_budget`) | Un script ne gèle pas le serveur |
| JSON ↔ Luau | Conversion manuelle | `serde_json` utilise `arbitrary_precision`, incompatible avec le serde de `mlua` |

## MCP (phase 5)

| Sujet | Décision | Raison |
|---|---|---|
| Versions | `rmcp` 3.16 (`server`, `transport-io`, `transport-streamable-http-server`), `tokio` 1, `axum` 0.8 (sans fonctionnalités par défaut), `tokio-util` 0.7, `base64` 0.22, `toml` 1 | `axum` sert le service tower de `rmcp` (comme ses exemples) et porte le contrôle du jeton ; `base64` encode les captures |
| Fils | Serveur dans son propre fil (`tokio`, 2 workers) ; chaque appel devient une `McpRequest` traitée par le fil du moteur entre deux images (`McpRuntime::pump`) ; délai de 30 s | Le monde ECS n'est jamais partagé entre fils ; `tokio` reste confiné au réseau |
| Sécurité | Écoute **toujours** sur `127.0.0.1` ; jeton `Authorization: Bearer` obligatoire (401 sinon) ; jeton de 256 bits généré à la création de `.simpleengine/mcp.toml` (ignoré par git) | Règles CLAUDE.md §8 |
| Permissions | `read`, `scenes`, `scripts`, `run` par client ; refus explicite (« permission « scenes » requise… ; le client « x » a : read ») | |
| Confirmations | `delete_entity`, `save_scene` (écrasement) et `write_script` (écrasement) exigent `confirm: true`, sinon une erreur explique comment confirmer | Un client MCP n'a pas de boîte de dialogue |
| Annulation | Toute modification passe par `CommandHistory` avec la source `Mcp { client, tool }` ; `load_scene` = un lot (`Batch`) annulable d'un coup ; outils `undo`/`redo` ajoutés | Ctrl+Z dans le moteur annule l'IA |
| Journal IA | `McpLog` : client, outil, paramètres (sources de script abrégées), résultat, pour **chaque** appel, lecture comprise | Panneau Journal IA (phase 6) |
| Captures | Rendu hors écran avec un contexte GPU dédié (`Capturer`), PNG en base64 ; cadre toute la scène par défaut | Indépendant de la fenêtre et du mode headless |
| Chemins | Relatifs au dossier `assets` (scènes) ou des scripts, sans `..` ni racine, extension vérifiée | Pas d'accès hors du projet |
| stdio | `client --mcp-stdio <client>` : permissions de ce client de la configuration ; les messages du moteur passent sur stderr | stdout est réservé au protocole |

## Éditeur (phase 6)

| Sujet | Décision | Raison |
|---|---|---|
| Versions | `egui` / `egui-wgpu` (sans fonctionnalités par défaut) / `egui-winit` 0.38, `egui_dock` 0.23 ; **`wgpu` ramené de 31 à 30** | `egui-wgpu` 0.38 dépend de `wgpu` 30 ; deux versions de `wgpu` dans le même binaire sont incompatibles |
| Thème | « Forge Doux » choisi par le mainteneur : fond #18191c, panneaux #232428, accent #f08a3c, rayons 10/6 px ; polices Manrope (UI) et JetBrains Mono (valeurs), licence OFL, embarquées | Maquettes validées |
| Viewport | Scène rendue par `SpriteRenderer` dans une texture sRGB, lue par egui via une vue `Rgba8Unorm` | Pas de double conversion gamma (surface egui non sRGB) |
| Lecture | Play prend un instantané de la scène (IDs compris) ; Stop le restaure ; Step = pause + N ticks ; un `run` MCP passe aussi l'éditeur en lecture | Les écritures des scripts ne sont pas annulables (phase 4) |
| Inspecteur | Transform en champs numériques avec aperçu en direct, une seule commande annulable au relâchement ; autres composants en JSON (« Appliquer ») | Undo propre, pas une entrée par pixel glissé |
| Clavier en jeu | Ressource `PressedKeys` (noms en minuscules) + `input.key_down(nom)` en Luau ; dans l'éditeur, le clavier va au jeu seulement en lecture avec la souris sur le viewport | Minimum pour le Test Pong ; complété en phase 7 par les actions (voir ligne suivante) |
| Entrées, audio, traductions en Luau (phase 7) | `input.pressed/just_pressed/value/axis(action)` lus dans la ressource `ScriptActions` (fronts gardés jusqu'au tick suivant) ; `audio.*` dépose des demandes dans `ScriptAudio`, jouées par la fenêtre ; `i18n.t` lit `ScriptI18n`. Fichiers : `assets/input.toml`, `assets/i18n/<langue>.json`, relus automatiquement | L'état reste dans l'ECS ; les scripts ne touchent ni au matériel ni aux fichiers |
| Composant `Data` | Objet JSON libre, enregistré avec `Script` | L'état de gameplay d'un script (vitesse, score) vit dans l'ECS, pas dans des variables Luau |
| Sprite `@white` | Image intégrée (carré blanc 4×4) | Une IA peut faire des formes colorées sans fichier PNG |
| MCP | L'éditeur lance le même serveur que le client (`.simpleengine/mcp.toml` du projet) ; Paramètres > IA modifie ce fichier et redémarre le serveur | Une seule configuration, une seule surface d'outils |

## Physique (phase 15)

| Sujet | Décision | Raison |
|---|---|---|
| Crate | `se_physics` (`crates/physics`), sans GPU : AABB maison (`Aabb`, `move_and_slide`) + `rapier2d` | Le serveur headless l'embarque sans wgpu ; l'AABB suffit pour les déplacements simples sur carte en tuiles |
| Version | `rapier2d` 0.36 avec `enhanced-determinism` (pas de SIMD ni de parallélisme) | Même résultat bit pour bit sur toutes les plateformes ; 500 objets = 0,44 ms par tick en release, largement sous le budget de 50 ms |
| État | L'état vit dans l'ECS (`Transform` + `RigidBody.velocity`/`angular_velocity`) ; le monde `rapier2d` (ressource `Physics`) est un cache reconstruit au besoin | Règle d'or n° 1 : recharger une scène ou un script ne perd rien ; scripts, commandes et MCP modifient la physique en modifiant les composants |
| Synchronisation | Chaque tick : ECS → rapier (création, reconstruction si réglages/forme/échelle changent, téléportation si `Transform` modifié, vitesse si modifiée), un pas de `FixedStep`, rapier → ECS | Une seule source de vérité, pas d'API physique séparée à apprendre pour l'IA |
| Ordre | Système `physics_step` ajouté après les scripts ; corps créés/supprimés dans l'ordre des `EntityId` (puis index ECS) | Les déplacements des scripts sont vus dans le même tick ; l'ordre d'insertion dans rapier conditionne le déterminisme |
| Types de corps | `dynamic`, `fixed`, `kinematic` (piloté par son `Transform`, pousse les corps dynamiques) ; `Collider` sans `RigidBody` = obstacle immobile | Couvre murs, sols, plateformes et PNJ déplacés par script |
| Formes | `{"box": {"half_extents": [x, y]}}` ou `{"circle": {"radius": r}}`, multipliées par l'échelle du `Transform` | Enum « externe » : la forme interne `"type"` de serde est incompatible avec `arbitrary_precision` des scènes |
| Erreurs | Collider invalide ou `RigidBody` sans `Collider` : entité ignorée, raison lisible dans `Physics::warnings()` | Pas de panique de rapier sur des données venant de l'IA |
| Serveur | `install_physics(&mut engine, PhysicsConfig)` ; le client l'installe aussi (jeu solo = serveur local). Le binaire `server` (phase 8) appellera la même fonction | Calcul côté serveur, le client réseau se contentera d'afficher les `Transform` répliqués |
| Gravité | `PhysicsConfig.gravity`, défaut `(0, -9,81)` ; `Vec2::ZERO` pour une vue de dessus | Genres visés variés (plateforme, vue de dessus) |

## Rendu 3D (phase 17)

| Sujet | Décision | Raison |
|---|---|---|
| Version wgpu | `wgpu` 30 (au lieu de 31) | `egui-wgpu` 0.38 (éditeur, phase 6) dépend de wgpu 30 ; un seul wgpu dans le workspace |
| Dépendance ajoutée | `gltf` 1.4, sans fonctionnalités par défaut (`utils`, `names`) | Déjà prévu par CLAUDE.md ; les textures PNG passent par notre crate `image` |
| Format | `.glb` uniquement, textures PNG embarquées ; les erreurs disent quoi régler dans l'export Blender | Un seul fichier par modèle, streaming simple (phase 12) |
| Repère | Main droite, Y vers le haut, 1 unité = 1 m, comme glTF : aucune conversion | L'export Blender (« +Y Up ») tombe juste |
| Composants | `Transform3d` (rotation en **degrés**, Euler Y puis X puis Z), `Model3d`, `Camera3d`, `DirectionalLight` ; distincts des composants 2D | Plus simple à écrire pour une IA qu'un quaternion ; la 2D reste intacte |
| Bascule 2D / 3D | Une scène qui contient un `Model3d` ou une `Camera3d` s'affiche en 3D | Aucun réglage à faire |
| Éclairage | PBR metallic-roughness (GGX, Smith, Schlick), ambiante hémisphérique + reflet approximatif, tone mapping ACES, sortie sRGB | Correspond au Principled BSDF de Blender, sans carte d'environnement |
| Ombres | Une carte 2048² pour le soleil, ajustée à la sphère englobante de la scène, PCF 3×3 | « Ombres basiques » de la roadmap ; cascades plus tard si besoin |
| Faces | Pas d'élimination des faces arrière, normale retournée côté arrière | Les plans à une face exportés de Blender restent visibles |
| Regroupement | Instances triées par modèle, un appel de dessin par (modèle, maillage) | Prépare les 200 bots de la phase 18 |
| MCP | `screenshot` accepte `eye` / `look_at` en 3D (point de vue libre sans modifier la scène) | L'IA vérifie son travail sous plusieurs angles |
| Scène de test | `tools/blender/village.py` (Blender 4.2+ ou module `bpy`) génère `assets/models/village.glb` et `tonneau.glb` | Vraie chaîne Blender → moteur, reproductible |

## 3D multijoueur (phase 18)

- Animations squelettiques glTF lues avec le modèle (`Skeleton`), skinning sur GPU : matrices d'os de toutes les instances dans un seul tampon de stockage, décalage par instance ; pipelines statique et skinné séparés.
- Composant `Animator` (clip, temps, vitesse, boucle) : l'état d'animation vit dans l'ECS, avancé à pas fixe par `advance_animators`, interpolé au rendu.
- Physique 3D : `rapier3d` 0.36 (`enhanced-determinism`), mêmes principes que la 2D (ordre stable par `EntityId`, avertissements lisibles). Composants `RigidBody3d` / `Collider3d` (boîte, sphère, capsule).
- Outil MCP `inspect_model` : l'IA connaît les clips, os et dimensions d'un `.glb` sans GPU avant de l'utiliser.
- Réseau 3D : le jeu se joue dans le **plan au sol (X, −Z)**. AOI, delta, quantification et prédiction réutilisent tels quels le code 2D de la phase 9 ; les instantanés de dimension 3 ajoutent la hauteur (i16, f32 pour le joueur local) et un octet de drapeaux. La rotation transmise est le lacet (les avatars regardent où ils marchent, règle partagée serveur / client : `apply_input_facing`).
- Animation des avatars : le serveur n'envoie pas `Animator` (son temps change à chaque tick) mais un drapeau « en mouvement » (avec 200 ms d'hystérésis) ; chaque client choisit `walk_clip` / `idle_clip` (reçus dans `welcome`) et avance le temps lui-même. Mesuré : 20,9 Ko/s par client en renvoyant l'`Animator` en JSON, 16,1 Ko/s avec le drapeau (200 bots visibles).
- Champs locaux (`LOCAL_FIELDS`) : un composant répliqué peut avoir des champs calculés par le client (`Animator.time`) qui ne voyagent jamais et sont gardés côté client.
- Avatars 3D côté serveur : capsule `rapier3d` cinématique (déplacée par les entrées, pousse les objets dynamiques). La caméra 3D reste locale à chaque client (elle suit son joueur).
- Validation : 200 bots 3D + 2 vrais clients, tick moyen 5,2 ms (max 6,8 ms) à 20 Hz en release, mesuré par `server_metrics`.

## Foules (phase 33)

| Sujet | Décision | Raison |
|---|---|---|
| Dépendances | Aucune nouvelle (`toml` ajouté à `se_ecs`, déjà dans le workspace) | — |
| Animation sur GPU | Au chargement, chaque clip est échantillonné à 30 images/s (`BAKE_FPS`) dans une texture d'os (`BakedAnimation`) ; le vertex shader lit et mélange deux images. Par personnage, le CPU ne calcule que distance, test de champ et indices d'image. Compteur `Skeleton::cpu_pose_samples` (doit rester à 0) | 1000 poses CPU par image = goulot sur iGPU ; pré-calcul indépendant du nombre de personnages |
| Chemin classique conservé | Une instance avec `ModelInstance::joints` (mélanges, IK, ragdoll des phases 31-32) ou un modèle sans squelette reste sur le chemin classique | Le chemin foule ne sait jouer que des clips pré-calculés |
| LOD | 3 maillages + imposteur ; distances exprimées pour 1,8 m vu à 50° puis converties en taille à l'écran ; hystérésis relative (10 %) ; fondu tramé maillage ↔ imposteur ; `x_lod0.glb` → `x_lod1.glb`, `x_lod2.glb` s'ils existent, sinon simplification au chargement (`ModelData::simplified`) | Zoom et résolution changent le niveau correctement ; pas de clignotement |
| Animation moins fréquente au loin | `anim_rates` (Hz) par niveau, temps quantifié avec un décalage par personnage (`quantize_time`) | Les lointains ne bougent pas tous en même temps |
| Imposteurs | Atlas 8 angles × 8 images par clip (cases 48×96) rendu par le moteur lui-même au chargement (même shader), billboards orientés vers la caméra | Pas d'outil externe ; toujours fidèle au modèle |
| Équipements | `ModelData::merge_parts` : pièces `.glb` riggées sur le même squelette (os reliés par nom) fusionnées en un maillage par niveau ; matériaux dans un tableau de textures | Un appel de dessin par niveau quel que soit l'équipement |
| Appels de dessin | Un appel instancié par (modèle, niveau) + passes d'ombre des maillages : 1000 personnages = 7 appels (test) | Le CPU et le pilote ne grossissent pas avec la foule |
| Amis | Composant `CrowdPriority` (ami / groupe) : LOD 0 et animation pleine fréquence à toute distance visible, hors `detailed_budget` (100 par défaut) ; au-delà du budget, rétrogradation au LOD 1 des plus lointains | « Priorité aux amis » ; coût borné |
| Réglages | `assets/crowd.toml` (version 1), relu à chaud ; outils MCP `crowd_settings_get` / `crowd_settings_set` (`Command::WriteFile`, annulable) | Tout en texte, pilotable par l'IA |
| MCP | `crowd_stats`, `crowd_spawn_test` (lot de `CreateEntity`, annulable d'un bloc), `crowd_set_friends` ; module `crates/mcp/src/crowd.rs`, 2 lignes dans `tools.rs` / `dispatch.rs` | Un outil = une action ; branchement minimal pour limiter les conflits entre phases |
| Mesure | Exemple `crowd --bench N` : temps moyen CPU (jusqu'à la soumission) et CPU+GPU (`GpuContext::wait_idle` après chaque image, vsync coupé), écrit `crowd_bench.json` ; en fenêtre, l'acquisition de la surface compte dans le temps CPU | Le critère « 60 FPS sur GPU moyen » ne se mesure pas sur lavapipe : le bench est lancé sur le PC Windows AMD |
| Mesuré (lavapipe, CPU 4 cœurs) | 1000 personnages : préparation du chemin foule ≈ 0,2-1 ms, image complète CPU ≈ 1,6 ms, rendu logiciel ≈ 84 ms ; 0 pose CPU, 7 appels de dessin | Le CPU n'est pas le goulot ; reste à confirmer le GPU réel |

## Réseau client / serveur (phase 8)

| Sujet | Décision | Raison |
|---|---|---|
| Versions | `renet2` 1.0, `renet2_netcode` 1.0 (feature `native_transport` seule) | Choix validé (renet2) ; UDP natif, pas de WebTransport/WebSocket pour l'instant |
| Fil | Réseau sur le fil du moteur (sockets non bloquantes), **sans `tokio`** | Le monde ECS n'est jamais partagé ; `renet2` est synchrone |
| Canaux | 0 = non fiable (instantanés, entrées), 1 = fiable ordonné (handshake, apparitions, mises à jour, disparitions) | Les positions se remplacent chaque tick, le reste ne doit pas se perdre |
| Formats | Messages fiables en **JSON** (énumérations « externally tagged » : `{"hello": {…}}`), instantanés/entrées en **binaire** maison (`codec`) | JSON lisible et identique aux scènes ; `arbitrary_precision` de `serde_json` casse les énumérations à étiquette interne ; pas de nouvelle dépendance de sérialisation |
| Version de protocole | `NETCODE_PROTOCOL_ID` **fixe**, `PROTOCOL_VERSION` dans `hello` ; refus « Ton jeu n'est plus à jour (protocole X, serveur Y). Mets à jour via Steam. » (ou « serveur pas encore à jour ») puis coupure 500 ms après | Un identifiant `netcode` différent ferait ignorer les paquets en silence, sans message clair |
| Authentification | `netcode` en mode `Unsecure` ; jeton de session de 128 bits (hex) donné au `welcome`, renvoyé dans `hello` pour reprendre sa partie | Pas encore de service d'authentification (Steam plus tard) ; le jeton sert à la reconnexion (phase 10) |
| Adresses publiques | Boucle locale + IP du réseau local ajoutées seules ; `public_addresses` dans `.seserver` pour une IP publique | `netcode` refuse un client qui vise une adresse non déclarée |
| Réplication | Marqueur `Replicated` + `ReplicationRegistry` (défaut `Name`, `Sprite`, `Transform`) ; `NetId` jamais réutilisé ; `Transform` par instantanés, autres composants en JSON à l'apparition puis s'ils changent | Règle CLAUDE.md §9 (« registre équivalent ») ; mêmes noms et JSON que les scènes |
| Entrées | Une entrée numérotée par tick client (20 Hz), les 8 dernières renvoyées à chaque paquet ; serveur : une par tick, deux si plus de 8 en attente | Résiste aux pertes ; le rattrapage tardif évite que la gigue accélère le joueur vu par les autres |
| Prédiction | `apply_input` partagé ; à chaque instantané : position serveur + rejeu des entrées non confirmées ; l'écart est résorbé à l'affichage (exponentielle, 12/s) | Prédiction exacte en pratique (0 correction dans les tests) |
| Interpolation | Autres entités affichées 100 ms (2 ticks) dans le passé, horloge serveur lissée, pas d'extrapolation (remplacé en phase 140 : retard adapté, mouvement prolongé) | Fluide avec gigue et pertes ; mieux vaut un arrêt qu'un retour en arrière |
| Connexion | Relance automatique si `netcode` reste « en connexion » 2 s (5 tentatives) | Si la première confirmation du serveur est perdue, `renetcode2` reste bloqué (le serveur n'envoie plus de *keep-alive* tant qu'il envoie autre chose) |
| Latence simulée | `LaggySocket` côté client : latence dans chaque sens, gigue, pertes | Test de validation « 100 ms » sans outil externe ; `client --latency-ms 100` |
| Client | Mode `client --connect` séparé (`net_game`) avec monde miroir jamais « tické » | Le client ne décide rien ; le mode solo reste intact |
| `.seserver` | TOML `version = 1` : `name`, `bind`, `port`, `slots`, `tick_rate`, `scene`, `player_sprite`, `player_speed`, `spawn`, `public_addresses` (+ `aoi_cell_size`, `bot_area` en phase 9, `respawn_mode` en phase 10) | Champs optionnels ajoutés sans changer de version |

## Montée en charge (phase 9)

| Sujet | Décision | Raison |
|---|---|---|
| AOI | Grille de `aoi_cell_size` = 50 m (`.seserver`) ; une entité entre dans la vue à 3×3 cellules autour du joueur et en sort au-delà de 5×5 ; calcul incrémental (seules les entités qui changent de cellule ou qui bougent sont réexaminées) | Hystérésis : pas d'apparitions / disparitions en boucle en bord de cellule ; CLAUDE.md §9 |
| Quantification | Position i16 au pas de 1/128 m autour de l'origine de la cellule du joueur (±256 m), angle sur u8, `net_id` en varint ; le joueur local reste en f32 | ~6 o par entité au lieu de 16 ; la prédiction du joueur local doit rester exacte |
| Delta | État quantifié absolu, envoyé seulement s'il change, **deux fois** (redondance contre les pertes), et rafraîchi tous les 40 ticks | Pas de chaîne d'accusés de réception ; une perte ne laisse jamais d'état faux plus de 2 s |
| Priorité et budget | Tri par distance avec `select_nth_unstable_by`, budget de 700 o par instantané ; ce qui ne rentre pas part au tick suivant | < 20 Ko/s par client même dans une foule |
| Tick lointain | Entités hors de la cellule du joueur envoyées un tick sur deux (10 Hz) | CLAUDE.md §9 |
| Composants | Comparaison JSON des composants répliqués (hors `Transform`) un tick sur 4 | C'était le coût principal à 1000 entités |
| Interpolation | Avec le delta, une entité immobile ne reçoit plus d'échantillon : quand elle repart, l'interpolation repart de la position **affichée** (et, après un long silence, du dernier instantané reçu sans elle) | Sans ça, saut visible (vitesse ×2) au redémarrage d'un mouvement |
| Bots | Bots côté serveur (`Bot`), marche aléatoire déterministe dans `bot_area`, chacun reçoit sa propre réplication (instantanés encodés, non envoyés) | Mesure honnête du coût serveur pour 1000 « joueurs » |
| `dimension` | Champ dans l'en-tête des instantanés : 2 aujourd'hui, 3 réservé au réseau 3D (phase 18) | Extension sans nouvelle version de format |
| MCP serveur | `server --mcp` : outils du moteur + `list_players`, `server_metrics` (lecture), `spawn_bots`, `kick_bots` (run, 2000 bots max par appel) ; port MCP par défaut = port de la config + 1 | L'IA pilote et mesure la charge elle-même ; les outils bots ne passent pas par `Command` (ce sont des actions d'exécution, pas des modifications de scène) mais sont journalisés |
| Limite connue | Foule dense (1000 bots tous visibles par chacun) : ~40 ms par tick en release ; cas réel (≈ 65 entités visibles) : ~4 ms | Un plafond d'entités visibles par client est à envisager si un jeu concentre autant de monde |
| Protocole | `PROTOCOL_VERSION` = 4 (1 = phase 8, 2 = phase 11, 3 = phase 13, 4 = phase 9) | Les instantanés changent de format |

## Build et Steam (phase 16)

| Sujet | Décision | Raison |
|---|---|---|
| Dépendances | `zip` 9 (sans fonctionnalités par défaut, `deflate-flate2-zlib-rs`) pour `.sepak` ; `steamworks` 0.13 (optionnel, feature `steam` de `se_platform` et `client`) | `.sepak` = zip (CLAUDE.md §5) ; zlib-rs = Rust pur ; `steamworks` est dans la stack prévue |
| Crates | `se_build` (projet, archive, dossier de distribution, binaire `sebuild`) et `se_platform` (Steam) | `se_assets` (phase 12) gère le streaming réseau ; `se_build` gère le build et le montage local du `.sepak` |
| Runtime distribué | `client --no-default-features` : le serveur MCP ne peut pas démarrer (`--mcp` refusé ; feature `mcp` par défaut en développement), pas d'éditeur ; sous Windows, pas de console (`windows_subsystem`), erreurs dans `last_error.txt` | Le joueur ne doit pas pouvoir piloter le jeu par MCP |
| Lancement | Sans argument, l'exe cherche `data.sepak` à côté de lui, l'extrait une fois dans `<données joueur>/cache/data/<empreinte>` puis réutilise ce cache ; les anciennes versions sont purgées | Garde tout le code existant basé sur des fichiers ; extraction ~instantanée (assets déjà compressés stockés tels quels) |
| `.sepak` | `project.seproj` + `assets/…`, ordre trié, dates fixes, fichiers cachés exclus (`.simpleengine/` contient le jeton MCP) ; empreinte FNV-1a 64 bits | Build reproductible ; aucun secret distribué |
| Windows sans Rust | Cible MSVC avec `+crt-static` (dans `target/dist` pour ne pas invalider le cache de dev) ; `check-dist.ps1` refuse tout `vcruntime`/`msvcp`/`ucrtbase` et lance l'exe | Pas de « Visual C++ Redistributable » à installer |
| Steam | App ID **480** (Spacewar) pour tous les tests : SimpleEngine est un moteur, pas un jeu. `require_steam` (relance via Steam) désactivé par défaut. Steam absent → mode local, jamais de plantage | Tests possibles sans compte Steamworks |
| Steam Cloud | `settings.toml` (filtre, vsync) écrit en local **et** dans Steam Cloud ; lu depuis Steam Cloud d'abord | Réglages suivis d'un PC à l'autre |
| Envoi | `steam/app_build_<app>.vdf`, `depot_build_<dépôt>.vdf` (exclut `*.pdb`, `steam_appid.txt`) et `upload.ps1` (`steamcmd +run_app_build`) ; jamais de mise en ligne automatique | Mettre en ligne reste une action humaine |
| IA | Outils MCP `build_game` (build en arrière-plan, `confirm` pour remplacer un build) et `build_status` ; bouton « Build » de l'éditeur : même chemin (`se_mcp::start_build`), fin annoncée dans la console | Le build release dure plusieurs minutes : pas de blocage du moteur ni du délai MCP de 30 s |

## Persistance et reconnexion (phase 10)

| Sujet | Décision | Raison |
|---|---|---|
| Versions | `sqlx` 0.9 (sans fonctionnalités par défaut : `runtime-tokio`, `postgres`) | Pas de macros vérifiées à la compilation : `cargo build` n'exige pas de base ni de `DATABASE_URL` |
| Fils | `PostgresStore` possède un runtime `tokio` mono-fil privé (`block_on`) ; `BatchSaver::connect_postgres` le crée **dans** le fil `se-persist` | `tokio` reste confiné hors de la boucle du moteur (comme le réseau et le MCP) |
| Écriture | Positions des joueurs en jeu confiées chaque seconde (`queue`, non bloquant), regroupées par jeton, lot toutes les 5 s ; `save_now` au départ d'un joueur ; `flush` à l'arrêt et avant une mise à jour (phase 13) | Un tick ne bloque jamais sur la base ; un `kill -9` perd au plus 5 s de déplacement |
| Requête de lot | Un seul `INSERT … SELECT FROM UNNEST(tableaux) ON CONFLICT (token) DO UPDATE` ; doublons du lot retirés avant | Une requête quelle que soit la taille du lot |
| Échec | Le lot reste en attente et est retenté ; état visible dans `server_metrics.persistence` (MCP) | Une coupure de base ne perd pas les positions ; l'IA voit le problème |
| Schéma | Table `se_schema_version` (v1) + `players(token PK, name, x REAL, y REAL, data JSONB, updated_at BIGINT ms)` ; `data` garde l'indice de couleur | Versionné comme les fichiers ; `data` accueille les composants persistés sans migration |
| Lecture | À la reconnexion, un jeton inconnu en mémoire est cherché dans la base pendant le handshake (`SessionLoader`, bloquant ~1 ms) ; erreur de base = nouveau joueur au point d'apparition | Simple ; la position est connue avant le `welcome` (pas de saut de prédiction) |
| `respawn_mode` | `.seserver` : `"last_position"` (défaut) ou `"spawn"` ; s'applique à toute session reprise | Demandé par CLAUDE.md §6 |
| Reconnexion client | Avec le jeton, toutes les 1 s pendant 120 s ; déclenchée par la coupure `netcode`, par 3 s sans instantané (serveur tué) ou par le message `restarting` ; à la nouvelle session, entités, horloge et monde miroir sont remis à zéro | Le délai de `netcode` (15 s) est trop long ; un serveur relancé réattribue les `NetId` |
| Sans base | Sessions en mémoire (reprise tant que le serveur tourne) ; `MemoryStore` pour les tests | Développement sans PostgreSQL |
| Configuration | URL dans `--database` ou `SE_DATABASE_URL` ; mot de passe masqué dans tous les messages (`redact_url`) | Pas de secret dans les fichiers versionnés ni les journaux |
| Tests | Tests PostgreSQL ignorés sans `SE_TEST_DATABASE_URL`, obligatoires avec `SE_REQUIRE_DB=1` ; `scripts/dev-postgres.sh` lance une base jetable | Même logique que les tests GPU (`SE_REQUIRE_GPU`) |

## Pipeline HDR et post-traitement (phase 19)

| Sujet | Décision | Raison |
|---|---|---|
| Tampons | Scène en `Rgba16Float` + tampon normales monde / rugosité (`Rgba16Float`) à la résolution interne (`render_scale`) ; profondeur relue telle quelle (copie `R32Float` seulement avec MSAA) | HDR réel pour bloom / exposition ; SSAO et SSR sans G-buffer complet |
| Passes | Passes plein écran en fragment (pas de compute) partageant une seule disposition de groupe (`common.wgsl`) | Marche avec les limites `downlevel_defaults` (iGPU AMD, Vulkan / DX12) ; code court |
| Ordre | SSAO → éclairage écran (AO, SSR) → TAA → profondeur de champ → flou de mouvement → exposition auto → bloom → composition (tone mapping, étalonnage, LUT, vignette, grain, aberration) → FXAA / SMAA → mise à l'échelle | Effets physiques en HDR, effets « pellicule » après le tone mapping |
| SMAA | Version simplifiée : contours par luminance, recherche de longueur (16 px), poids triangulaires, mélange ; sans les textures de surface précalculées du SMAA officiel | Pas de grosses tables binaires dans le dépôt ; qualité proche pour un coût similaire |
| Exposition auto | Moyenne log de la luminance sur une grille 16×16, adaptation exponentielle, valeur dans une texture 1×1 ; luminance visée 0,45 | Sans compute ni lecture CPU ; une scène de jour garde son aspect |
| Réglages | Composant ECS `RenderSettings` = préréglage (`auto`/`low`/`medium`/`high`/`ultra`) + surcharges optionnelles champ par champ ; valeurs des préréglages dans `se_render::PostSettings::preset` | Sauvé avec la scène, annulable par `Command`, l'IA ne change que ce qu'elle veut |
| Détection | `auto` : iGPU et rendu logiciel → `low`, GPU dédié → `high`, autres → `medium` (type d'adaptateur wgpu) | Simple et sûr ; le joueur / l'IA peut forcer un préréglage |
| Captures | Une capture MCP est une image isolée (`continuous: false`) : exposition calculée sur l'image, pas d'historique TAA ni de flou de mouvement | Captures reproductibles, `undo` redonne exactement la même image |
| LUT | PNG en bande de N tuiles N×N (ex. 256×16), relatif aux assets, mélange réglable | Format standard des outils d'étalonnage |

## Ombres et éclairage global (phase 20)

| Sujet | Décision | Raison |
|---|---|---|
| Soleil | Ombres en cascades (1 à 4, tableau de profondeur), découpage logarithmique / linéaire, projection calée sur le texel (pas de scintillement) ; filtre PCF (disque de Poisson 16 points, tourné par pixel) ou PCSS (recherche des bloqueurs puis pénombre) | Qualité réglable d'un préréglage à l'autre, sans compute |
| Lumières ponctuelles | 8 au plus par image, les 4 premières avec `shadows` ont une cubemap d'ombre (6 couches d'un tableau de profondeur) | Budget fixe, un seul uniforme |
| Passes | Un tampon d'emplacements à décalage dynamique (256 o) : une vue par passe (caméra, faces des sondes) et une matrice par passe d'ombre | Un seul groupe de liaison pour toutes les passes |
| GI | « DDGI » simplifié : grille de sondes ajustée à la scène (256 au plus), chaque sonde capture la scène en 6 faces 16×16, projetée en harmoniques sphériques L1 (texture 256×3), quelques sondes par image avec hystérésis ; sans tracé de rayons | Marche sur iGPU (Vulkan / DX12) sans RT ni compute ; lumière rebondie qui suit le soleil |
| Reflets | Une sonde de réflexion (cubemap HDR + mips filtrés en boîte), une face mise à jour par image ; captures sans la sonde elle-même | Métaux et verre crédibles à faible coût |
| Ombres de contact | Pas de rayon court dans le tampon de profondeur, dans la passe d'éclairage écran du post-traitement | Détails fins que les cascades ratent |
| Ombres de contact : lumière retirée (phase 105) | Seulement la part du soleil dans la couleur du pixel, rangée dans la longueur de la normale ; avec les ombres par rayons, seulement si la scène a des objets animés | Une ombre ne retire que la lumière qu'elle cache ; les rayons voient déjà le contact des objets fixes |
| Cycle jour / nuit | Pas de composant propre : l'heure est celle d'`Environment` (phase 22, outil MCP `set_time_of_day`) ; soleil, ambiante et fond viennent de `Sky::light()` / `fog_color()` ; les sondes voient la couleur du ciel physique | Une seule source de vérité pour l'heure, synchronisée par le serveur |
| Déterminisme | Une capture MCP (image isolée) remet les sondes à zéro et les recalcule toutes | `undo` redonne exactement la même image |

## Créateur de personnage (phase 32)

| Sujet | Décision | Raison |
|---|---|---|
| Crates | `se_character` (données, sans GPU : catalogue, `Character`, `LipSync`, `Cloth`) et `se_cloth` (solveur CPU + WGSL) ; le dessin est dans `client` (`character_view`, `cloth_view`, `creator`) | Le serveur et le MCP manipulent les personnages sans tirer `wgpu` ; le tissu reste purement client |
| Dépendances | Aucune nouvelle dépendance externe ; `client` utilise `taffy` (déjà dans le workspace) pour la mise en page du créateur | — |
| Pièces modulaires | Un `.glb` par pièce, tous sur la même armature (mêmes os dans le même ordre, vérifié) ; une **palette d'os calculée une fois** depuis le squelette du corps, partagée par toutes les pièces (`ModelInstance::joints`) | Coût d'animation indépendant du nombre de pièces |
| `.secharacter` | JSON versionné = valeur du composant `Character` (pièces par emplacement, couleurs `#rrggbb`, morphs 0..1, proportions 0,8..1,25) ; validé contre `characters/catalog.json` | Tout en texte ; l'IA et le créateur écrivent le même format |
| Vêtements et carrure | Champ `fit` des corps dans le catalogue : poids de `corpulence` ajouté aux autres pièces (mince −0,45, costaud +0,62) | Vêtements taillés pour le corps moyen ; sans Blender dans le conteneur, les pièces n'ont pas pu être régénérées par carrure (de légers débords de peau restent sur les côtés du torse du corps costaud) |
| Blend shapes | Deltas par maillage dans un tampon de stockage, poids par instance (`Frame3d::morph_weights`), 64 au plus par modèle, appliqués dans le shader de sommets avant le skinning | Une instance par personnage, aucun maillage recopié sur CPU |
| Lip sync | Visèmes par règles graphème → phonème françaises (digrammes, e muet, h muet) ou enveloppe RMS d'un son (`se_audio::sound_envelope`) ; composant `LipSync` dans l'ECS, temps avancé à pas fixe | Pas de dépendance de synthèse vocale ; état dans l'ECS |
| Aperçu MCP | `character_preview` utilise une fonction fournie par l'application qui a un GPU (`CharacterPreviewer`, ressource non-`Send`) | `se_mcp` reste sans GPU ; sur le serveur, l'outil répond une erreur lisible |
| Tissu | Composant `Cloth` (données) ; `ClothSystem` côté client charge le vêtement une 2e fois sans skinning et le calcul WGSL écrit directement dans son tampon de sommets ; épingles = sommets du haut skinnés, corps = 9 capsules sur les os | Purement visuel, jamais répliqué (budget réseau, serveur autoritaire) |
| WGSL tissu | Au plus 4 tampons de stockage par étape (limite par défaut de `wgpu`) : entiers, flottants (bits) et poids du réseau réunis dans un seul tampon en lecture ; pas d'atomiques flottantes (rassemblement par listes d'adjacence) | iGPU AMD de Thomas, lavapipe |
| Cible partagée | Plusieurs worktrees dans une même `CARGO_TARGET_DIR` produisent des artefacts de même empreinte ; en cas d'erreur « introuvable » incohérente, `cargo clean -p <paquet>` | Constaté pendant la phase 32 |

## Animation avancée (phase 31)

| Sujet | Décision | Raison |
|---|---|---|
| Crate | `se_anim` (CPU pur, aucune dépendance nouvelle) ; `skeleton.rs` déplacé de `se_render`, ré-exporté par `se_render` (API inchangée) | Serveur, MCP et tests évaluent les poses sans GPU |
| Rendu | Entité avec composant d'animation avancée → palette d'os calculée sur le CPU (`se_anim::entity_palette`) et passée par `ModelInstance::joints` / `Frame3d::joint_palette` ; sinon l'`Animator` reste échantillonné par le GPU | Mélanges, IK et ragdoll impossibles dans le shader ; aucun coût pour les 200 bots simples |
| État | Tout dans des composants sérialisables (`AnimGraph`, `Emote`, `FootIk`, `Ragdoll`, `Interaction`) avancés à pas fixe par `anim_step` (après physique et scripts), entités dans l'ordre des `EntityId` | Règle d'or n° 1 et 4 : rechargement sans perte, déterminisme |
| Graphe | `.seanimgraph` JSON versionné (`version` = 1) : paramètres float/bool/trigger, états (clip, blend 1D, blend 2D « gradient band »), transitions testées dans l'ordre du fichier (`from` `"*"` possible, conditions, `exit_time`, fondu) ; enfants d'un blend synchronisés en phase ; relu à chaud (date du fichier) | Simple, lisible par une IA ; synchronisation de phase = pas de pieds qui se croisent |
| IK des pieds | Trait `GroundQuery` ; dans le moteur, ressource `GroundProvider` = `se_physics::ground_height_3d` (rayon vertical contre les `Collider3d` boîtes/sphères, capsules ignorées, sans `rapier3d`) ; pied en appui = cheville animée basse et qui ne va pas vers l'avant → verrou monde jusqu'au décollage ; bassin abaissé juste assez pour que chaque jambe atteigne (descente immédiate, remontée lissée) ; IK analytique à deux os | Lecture seule, utilisable pendant le rendu ; aucun glissement par construction |
| Clips du personnage | `tools/blender/personnage.py` calcule les poses (positions d'articulations → matrices d'os) ; cheville d'appui qui recule exactement à la vitesse annoncée (marche 1,1 m/s, course 2,3 m/s) ; os ajoutés `avant-bras/main/pied.G/D`, aucun os renommé ; le personnage regarde −Z (glTF) | Corps qui avance à cette vitesse = pieds immobiles |
| Ragdoll | Verlet sur les nœuds du squelette (parent, grand-parent, frères = contraintes de distance), 12 itérations, sol par `GroundQuery`, `f32` en ordre fixe | Déterministe, sans dépendance, suffisant pour un MMO à rythme lent |
| Retargeting | Table `mixamorig:*` → noms du moteur, préfixes retirés ; demi-tour (Mixamo regarde +Z) et côtés vérifiés par la géométrie ; **direction** de chaque os copiée de la source (indépendant des poses de repos et des axes locaux ; torsion non transférée), racine et extrémités en rotation relative au repos ; bassin mis à l'échelle (rapport des hauteurs) ; clip utilisé sous le nom `source.glb#clip` | Mixamo est en T-pose, le moteur bras le long du corps |
| Import Mixamo | `tools/blender/mixamo_to_glb.py` (module `bpy`) : FBX → `.glb`, actions renommées ; `--demo` génère un squelette de test au format Mixamo | Pas de compte Mixamo nécessaire pour les tests |
| Interactions | Décidées par le serveur (composant `Interaction` sur les deux, ID stable du partenaire) : placement face à face, tick de départ commun, durée ; répliqué (temps = champ local) ; chaque client calcule le temps d'après `NetClient::display_tick` (même horloge pour tous les personnages affichés) ; IK de la main côté +X vers le point de prise | Synchronisé à < 1 tick sans message dédié |
| Réplication | Composants répliqués ajoutés par le serveur : `AnimGraph`, `Emote`, `Interaction`, `Ragdoll` ; champs locaux (`LOCAL_FIELDS`) : phase/état/fondu des graphes, temps des émotes et interactions, points du ragdoll ; **retrait d'un composant** envoyé comme `null` dans `Update` (version de protocole inchangée : un ancien client ignore le `null`) | Pas de renvoi à chaque tick ; fin d'interaction visible chez les clients |
| MCP | Module `crates/mcp/src/anim.rs` (2 lignes dans `tools.rs`/`dispatch.rs`) : `anim_graph_create`, `anim_graph_set` (`Command::WriteFile`, confirmation avant écrasement), `anim_inspect`, `anim_set_param`, `anim_play_emote`, `anim_ragdoll`, `anim_foot_ik`, `anim_start_interaction`, `anim_retarget` ; `list_players` donne `entity_id` | Un outil = une action ; tout annulable |
| Luau | `anim.set_param`, `anim.trigger`, `anim.play_emote`, `anim.ragdoll`, `anim.start_interaction` : raccourcis vers `Command::SetComponent` (aucune dépendance de `se_script` vers `se_anim`) | L'état reste dans l'ECS |

## Sharding et zones multi-serveurs (phase 34) — 2026-12-19

| Sujet | Décision | Raison |
|---|---|---|
| Dépendances | Aucune nouvelle. `image` (déjà dans le workspace) ajouté en dépendance de développement du paquet `server` pour la capture `examples/shard_map.rs` ; `glam` passe en dépendance normale de `server` | Pas de bibliothèque externe pour le sharding |
| Crate | `se_shard` : carte `.secluster`, `ShardNode`, lien entre shards ; `se_net` ne gagne que l'export / import d'un joueur (`server/handoff.rs`), les couches (`layer.rs`) et le message `Transfer` | Modifications de `server.rs` / `client.rs` petites et localisées |
| Carte | `.secluster` (TOML, `version = 1`) : rectangles sans chevauchement, `handoff_margin` (hystérésis, 4 m) < `ghost_margin` (fantômes, 60 m), réglages des instances | Chaque point du monde a un seul propriétaire ; pas d'allers-retours sur la frontière |
| Propriété | Un joueur / bot appartient à un seul shard ; transfert quand il dépasse sa zone de plus de `handoff_margin`. L'état complet part (cerveau du bot, entrées non appliquées, dernier numéro d'entrée, couleur, couche) | Le nouveau shard reprend la suite exacte : aucun saut, aucune entrée perdue ni appliquée deux fois |
| Identifiants | Plage de `NetId` par shard (`(i + 1) × 2^20`, instances à partir de la plage 64) ; un `NetId` est conservé d'un shard à l'autre | Le monde miroir du client reste valable après un transfert |
| Fantômes | Entités à moins de `ghost_margin` d'une zone voisine répliquées chez elle (composant `Ghost`, position / rotation / couche chaque tick, composants à l'apparition) ; disparition après 3 listes sans elles ; une entité transférée devient fantôme chez l'ancien propriétaire | Les joueurs voient au-delà de la frontière ; l'entité transférée ne disparaît jamais de leur écran |
| Client | Message `Transfer { addr, session_token }` (protocole 10) : nouvelle connexion `netcode` avec le jeton, état `Connected` conservé, monde miroir et prédiction gardés, ticks recalés, entrées non confirmées renvoyées 3 ticks, entités non annoncées par le nouveau shard retirées après 1 s | Transfert invisible : pas d'écran de chargement ni de saut |
| Lien | `MemoryHub` (JSON, un fil par shard dans un processus : `server --cluster F.secluster`) ; trait `ShardLink` pour un futur lien réseau entre machines | Suffisant pour valider 3000 bots sur 3 serveurs ; le lien inter-machines viendra avec le déploiement |
| Couches | Composant `Layer(u32)` (0 = monde commun) ; l'AOI filtre par couche ; outil `set_layer` | Intérieurs, phases de quête, instances légères sans changer de serveur |
| Instances | `create_instance` lance un serveur dédié (port choisi par le système, scène optionnelle) sur son fil ; `close_instance` renvoie les occupants vers `return_to` ; une instance vide depuis `idle_close_secs` se ferme seule | Donjons à la demande pilotables par l'IA |
| Validation | `LockstepCluster` : zones en pas synchronisés sur un fil (mesure de chaque zone séparée) ; en release, 3 × 1000 bots dans 3 bandes de 600 × 1500 m (densité du test de charge de la phase 9) | Vérifie « chaque bot dans exactement un shard à chaque tick », sans dépendre de l'ordonnancement des fils |

## Bande passante et combat (phase 35) — 2026-12-19

| Sujet | Décision | Raison |
|---|---|---|
| Dépendance | `zstd` 0.14 (sans fonctionnalités par défaut) dans `se_net` | Compression rapide avec dictionnaire (petits messages JSON) ; compilait la libzstd C avec `cc` ; codec en Rust depuis la phase 148 |
| Instantanés | Nouveau format bit à bit (type 4) : écarts d'id en codes gamma, coordonnées sur la largeur minimale de l'instantané (même pas 1/128 m qu'en phase 9), rotation nulle = 1 bit ; `PROTOCOL_VERSION` = 5 | 4,5 o par entité au lieu de 6,9 ; le bit-packing gagne plus que zstd sur des données déjà denses |
| zstd | Lots de messages fiables d'un tick (apparitions, mises à jour, disparitions) compressés avec un dictionnaire intégré ; instantanés compressés seulement si gain ≥ 5 % (sinon pause de 20 ticks pour ce client) | Le JSON se compresse bien ; les instantanés compacts presque pas : on n'y gaspille pas de CPU |
| Rotations 3D | Quaternions « smallest three » (2 + 3 × 10 bits) prêts dans `bitpack` | Utilisés quand la réplication 3D arrivera ; la 2D garde un angle sur 8 bits |
| Budget | `client_budget_bytes_per_sec` dans le `.seserver` (défaut 8000, 2000 à 1 000 000), seau à jetons avec 2 ticks d'avance ; outil `set_bandwidth_budget` | 8 Ko/s laisse de la marge sous le critère de 10 Ko/s ; réglable par l'IA |
| Priorité | Priorité accumulée par entité = importance (joueur 4, PNJ 2, décor immobile 1, ou composant `NetImportance`) × proximité × (1 + erreur de position) ; remise à 0 à l'envoi | Les entités importantes, proches et qui ont bougé passent d'abord ; les lointaines finissent toujours par passer |
| Apparitions | Étalées sous le budget, les plus proches d'abord (3/4 du budget quand > 100 attendent) | Un joueur qui arrive dans une foule de 1000 la découvre en ≈ 8 s sans dépasser son budget |
| Comparaison | `NetServer::set_legacy_replication(true)` garde la réplication de la phase 9 | Mesure avant / après dans le test et pour l'IA |
| Combat | Crate `se_combat` : historique ≈ 1 s des positions (entités `NetId` + `Health`), rembobinage au tick affiché par le tireur (`render_tick` envoyé avec `fire`), plafond 300 ms ; validation serveur : tireur vivant, cadence (ticks), munitions, portée, tick ni futur ni trop ancien, ligne de vue (`Collider` immobiles), cible vivante | Combat juste jusqu'à ≈ 150 ms de RTT + 100 ms d'interpolation, sans laisser un tricheur tirer dans le passé lointain |
| État | `Health` et `Weapon` sont des composants ECS (enregistrés, `Health` répliqué) ; `CombatEvent` envoyé au tireur et aux joueurs qui voient la cible ou le tireur | Le client ne décide jamais d'une touche (CLAUDE.md §2.3) |
| Coût CPU | Dans la foule extrême du test (1000 × 1000 entités vues par tick), le tick moyen passe d'environ 55 à 75 ms sur la machine de CI partagée ; avec des bots répartis (test de la phase 9), il reste sous 25 ms | À optimiser plus tard si une foule aussi dense devient un cas réel |

## Voix et chat (phase 36) — 2026-12-19

| Sujet | Décision | Raison |
|---|---|---|
| Dépendances | **Aucune nouvelle** : `se_chat` (serde, toml, thiserror, glam) et `se_voice` (idem ; `image` + `ab_glyph` en dev pour la capture) | Tout est déjà dans le workspace |
| Codec (remplacé par Opus, phase 130) | IMA ADPCM 4 bits maison, 8 kHz mono, trames de 20 ms indépendantes (en-tête = état du prédicteur) : 80 o d'audio, 92 o par trame descendante ≈ 4,6 Ko/s par voix. Trait `VoiceCodec` pour brancher Opus plus tard | Opus ≈ 2× plus compact mais bibliothèque C (cmake, liaison par plateforme) ; ADPCM = Rust pur, déterministe, une perte ne corrompt pas la suite |
| Transport | Voix sur le canal non fiable de `renet2`, 1er octet `KIND_VOICE_UP` (6) / `KIND_VOICE_DOWN` (7) ; chat en JSON fiable : `ClientMessage::Chat` de la phase 41 (modération : sourdine, spam, toxicité) puis `se_chat` (commandes, canaux, portée), renvoyé par `ServerMessage::ChatMessage` avec le message `se_chat` opaque ; `PROTOCOL_VERSION` 12 | Une voix en retard ne vaut rien : pas de renvoi ; une seule entrée du chat, modérée avant d'être routée ; le réseau ne dépend pas du chat |
| Routage | Serveur : chaque trame repart vers les auditeurs dans le rayon (25 m, grille), avec un **gain calculé par le serveur** (courbe `inverse` par défaut, plein volume sous 1,5 m, 0 au rayon) ; radio = même fréquence, pleine voix sans limite de distance ; téléphone 1 à 1 ; canaux nommés (`/vc`) | Serveur autoritaire : un client ne peut pas s'entendre « de loin » ; le client n'a qu'à appliquer le gain |
| Débit | Au plus **4 voix par auditeur** et par tick (les plus fortes, radio/téléphone d'abord), voix sous 1 % non transmises → ≤ 18,4 Ko/s de voix par joueur même dans une foule | Objectif < 20 Ko/s par joueur (CLAUDE.md §9) |
| Mixage client | `VoiceMixer` (effet radio passe-bande + saturation, téléphone passe-haut, limiteur doux) → blocs PCM 8 kHz joués sur le bus **voix** (phase 128) via `AudioEngine::play_pcm` (kira `StaticSoundData`) | Pas de nouvelle API audio bas niveau ; réglable par le volume du bus |
| Chat | Canaux proximité (20 m), global, guilde, privé, système ; `/me`, `/do` = proximité avec bulle ; filtre de mots entiers (`chat_filter.json` v1, écrasement confirmé) ; seau à jetons 5 messages puis 1/s ; historique 500 | Rythme RP lent ; IA capable de modérer par MCP |
| Traduction IA | Chaque message destiné à un joueur d'une autre langue (`/lang`) crée une tâche ; l'IA la traite par MCP (`chat_pending_translations` → `chat_submit_translation`) ou un `Translator` branché dans le serveur | Aucune clé d'API ni appel réseau dans le moteur ; l'IA qui pilote le serveur fait la traduction |
| Bulles | Côté client, une bulle par entité (la plus récente), dessinée avec `se_ui` au-dessus de la position interpolée | egui réservé à l'éditeur |
| Bots | `voice_bots_talk` : sinus par bot, une trame par 20 ms | Test de charge de la voix sans micro |

## Comptes, liste de serveurs, file d'attente (phase 37, 2026-12-19)

| Sujet | Décision | Raison |
|---|---|---|
| Crate | `se_lobby` (+ binaire `semaster`) ; le branchement sur les connexions vit dans `crates/net/src/server/lobby.rs` | Logique testable seule ; modifications de `server.rs` minimes (3 autres phases y travaillent) |
| Dépendances | Aucune nouvelle dépendance obligatoire : `axum`, `tokio`, `ureq`, `steamworks`, `renet2_netcode` déjà présents. Feature optionnelle `https` de `se_lobby` = `ureq/rustls` (ajoute `rustls`, `ring`/`aws-lc-rs`, `webpki-roots` au `Cargo.lock`, compilés seulement si la feature est activée) | Discord et l'API Web Steam sont en HTTPS ; sans la feature, seuls les tests (faux HTTP) et le serveur maître local en `http://` marchent |
| Protocole | `PROTOCOL_VERSION` 4 → 5 : `hello` porte `account` et `password` (optionnels), message `queued { position, total, slots }` ajouté **en fin** de `ServerMessage`, refus `server_full`, `not_whitelisted`, `auth_failed`, `wrong_password` | Ancien client → « Mets à jour via Steam » comme avant |
| File d'attente | Places `netcode` = `slots + queue_size` (défaut 256) ; les connexions en file restent connectées et reçoivent leur position à chaque changement ; entrée à chaque tick dans l'ordre : comptes `priority` d'abord, puis numéro d'arrivée ; file pleine → refus `server_full` | Entrée strictement dans l'ordre, sans reconnexion ; validé par 1200 arrivées / 1000 places |
| Comptes | Identifiant `fournisseur:id` (`steam:…`, `discord:…`, `dev:…`) ; preuve vérifiée sur un fil dédié (`Authenticator`), jamais dans le tick ; un compte vérifié a la clé de session `account:<id>` (sauvegarde PostgreSQL par compte) ; même compte deux fois → refus | Le compte est lié au jeton de session ; un appel HTTP lent ne bloque pas les 20 Hz |
| Steam | App ID **480** pour tous les tests ; vérification par l'API Web (`SE_STEAM_WEB_API_KEY`) ou par le SDK (feature `steam`, `SteamworksProvider`) | Décision de la phase 16 |
| Discord | OAuth2 (code d'autorisation → jeton → `/users/@me`) via un `HttpClient` injectable ; testé avec un faux serveur | Pas de réseau ni de secret dans les tests |
| Serveur maître | HTTP axum (`/v1/heartbeat`, `/v1/unregister`, `/v1/servers?filtres`), entrée expirée après 30 s sans battement (défaut ; battement toutes les 10 s), adresse = IP source de la requête (une adresse annoncée doit avoir la même IP) | Simple, sans base ; un serveur ne peut pas en annoncer un autre. C'est un service public (bind `0.0.0.0` possible), distinct du MCP qui reste sur 127.0.0.1 |
| Favoris | `favorites.json` versionné dans `se_platform::user_data_dir(<jeu>)` | Côté joueur, même dossier que les réglages |
| Liste blanche | Fichier TOML versionné (`[lobby] whitelist`), modifié par MCP (`whitelist_add/remove`) ; refus clair avec le compte présenté | Pilotable par l'IA |
| Steam Datagram Relay | `SdrServerSocket` / `SdrClientSocket` (feature `steam`) = sockets `renet2_netcode` au-dessus de `ISteamNetworkingMessages`, pairs adressés par une IPv6 privée dérivée du SteamID ; `[lobby] transport = "udp" \| "steam_relay" \| "both"` ; compilé et vérifié par clippy, **non testé en réel** (il faut deux clients Steam connectés) | Même protocole `netcode` au-dessus des deux transports |

## Agents IA et autonomie (phase 45)

| Sujet | Décision | Raison |
|---|---|---|
| Crate | `se_agents` (`crates/agents`), aucune nouvelle dépendance (réutilise `rmcp`, `axum`, `ureq`, `sha2`, `tokio` du workspace) | |
| Modèles | Interface `LlmProvider` ; seul le faux fournisseur `ScriptedProvider` est livré. Aucun appel à une API payante sans l'accord du mainteneur | Le chat IA intégré reste hors périmètre (décision « client MCP externe ») |
| Rôles | 6 rôles (level design, script, art, QA, économie, traduction), chacun limité à une liste d'outils MCP ; QA ne modifie rien | Un agent ne sort pas de son métier |
| Exécution | Les agents appellent les mêmes outils que le serveur MCP (`se_mcp::handle_request`) : `Command`, undo, journal IA (client `agent:<nom>`) | Règle d'or 2 |
| Sessions | JSON versionné (`.simpleengine/sessions/*.json`) ; rejeu sans modèle, résultat par résultat | Gratuit et reproductible |
| Coût | `prices.toml` (prix par million de tokens et par modèle) ; modèle absent = 0 (local) ; `Budget` (tokens, coût) arrête l'agent | |
| Branches | Copies de scène dans `.simpleengine/branches/` ; fusion à trois voies par entité (clé `Name`) et composant ; conflit = rien n'est écrit | Pas de dépendance à Git pour les scènes |
| Mode nuit | `night.toml` ; un fil par agent, une branche `nuit-<agent>` ; fusion seulement si la vérification passe, puis revérification de `main` (retour arrière sinon) ; rapport du matin en Markdown | « Rien ne casse pendant la nuit » |
| MCP distant | Passerelle de flotte : jetons OAuth 2 `client_credentials` (secrets hachés SHA-256, durée limitée, portée = permissions, révocables). Elle écoute **uniquement sur 127.0.0.1** comme le serveur du moteur ; l'accès depuis une autre machine passe par un tunnel choisi par l'exploitant | `CLAUDE.md` interdit d'exposer le MCP hors localhost : à rediscuter avec Thomas si besoin |

## Génération de contenu (phase 46)

| Sujet | Décision | Raison |
|---|---|---|
| Crate | `se_gen` (`crates/gen`), dépendances déjà présentes (`image`, `serde`, `toml`) | |
| Fournisseurs | Traits `ModelProvider`, `TextureProvider`, `AudioProvider` ; seul le générateur intégré (local, gratuit, déterministe) est livré. Un service payant (texte → 3D, musique, voix) ne se branche qu'avec l'accord du mainteneur | Pas de clé API sans accord |
| Texte → 3D | Recettes de formes low poly reconnues par mots-clés (26 objets), variées par la graine ; un objet inconnu donne une erreur qui liste les objets connus | Résultat immédiat et reproductible |
| Image → 3D | Extrusion de la silhouette (alpha ou fond = pixel du coin), 48 px au plus, couleurs ramenées à la palette | |
| Pipeline | Soudure des sommets (normales gardées : arêtes vives), UV triplanaires (1 m = 1 tuile), LOD par grille chaînés (25 m, 60 m), squelette humanoïde 7 os, peau rigide | |
| Format | `.glb` écrit à la main (glTF 2.0, `skin` compris) ; LOD dans des fichiers `<nom>_lodN.glb` ; manifeste `generated.json` versionné | Lisible par Blender et par `se_render` |
| Style | `style.toml` : palette par rôle de matériau (bois, feuillage, pierre, toit…), rugosité, variation, budget de triangles, côtés des formes rondes, références (palette tirée par k-moyennes) ; note de cohérence (écart de couleur + budget) | « Style cohérent » mesurable |
| Audio | WAV PCM 16 bits 44,1 kHz (lu par `kira`) : bruitages synthétisés, musique selon l'humeur, voix « babillage » | Pas de dépendance de synthèse vocale |
| Blender (2026-12-20, demande du mainteneur) | `BlenderProvider` : l'IA écrit un script Python `bpy`, exécuté sans fenêtre (`blender --background` ou module `bpy`), export `.glb` relu par `read_glb` puis même chaîne (LOD, manifeste, note de style). Sans script : finition du modèle intégré. Outils MCP `blender_status`, `blender_model` (permission `scripts`, car Python sans bac à sable), `generate_model` `provider: "blender"`. Blender reste facultatif : tests sautés s'il manque. Dépendance `gltf` (déjà au workspace) ajoutée à `se_gen` | Blender est gratuit et libre ; marche en serveur/CI. Le MCP officiel de Blender (Blender Lab, Blender 5.1+) sert au travail interactif dans l'interface (voir `docs/blender.md`) |

## Un jeu en une conversation (phase 47)

| Sujet | Décision | Raison |
|---|---|---|
| Crate | `se_gamegen` (`crates/gamegen`), aucune nouvelle dépendance | |
| Lecture de la description | Mots-clés FR/EN déterministes (modèle, décor, métiers, nombre de joueurs) ; c'est l'IA connectée par MCP qui reformule ou enchaîne les outils. Aucun service payant | Pas de clé API sans accord |
| Source de vérité | `data/*.json` versionnés (spec, niveau, PNJ, quêtes, économie) ; la scène et `server/coeur.luau` en sont régénérés à chaque outil | Tout en texte, modifiable par l'IA |
| État du jeu | Argent, métier, quête, étape, paies dans le composant `Data` du joueur ; le script Luau ne garde que des tables de données constantes | Règle d'or n° 1 (état dans l'ECS) |
| Joueurs | Reconnus par leur sprite (`net/player_16.png`, fixé dans le `.seserver` généré) | `Player` n'est pas un composant exposé aux scripts |
| Gameplay RP | Embauche à 2 m d'un PNJ employeur, étapes de quête à 2–3 m, paie tous les `pay_interval_secs` ; tout est décidé par le serveur | Serveur autoritaire |
| Équilibrage | Salaires dans 75–135 % du médian, argent de départ ≈ 1 h de salaire, prix bornés, récompense = étapes × `quest_reward_per_step` (± 30 %) | Règles simples et explicables |
| Emplacement | Outils MCP : jeux dans `<racine du projet>/games/<nom>/` ; `create_game` et `generate_level` demandent `confirm` avant de remplacer | Confirmation avant écrasement |
| Modèles MMO, survie, life, ferme | Même socle (lieux, PNJ, métiers, quêtes, économie) avec des métiers par défaut propres ; leurs mécaniques propres (combat, faim, besoins, cultures) viennent avec les phases 48 à 54 | Une phase à la fois |

## Instinct : nom de marque des mini IA (bloc Q)

| Sujet | Décision | Raison |
|---|---|---|
| Nom | **Instinct** désigne la technologie de mini IA locales (cerveaux, apprentissage, dialogues maison) dans les docs, l'éditeur (panneau « Instinct ») et le MCP (groupe « Instinct » de `find_tools`) | Choix du mainteneur le 20 décembre 2026, dans l'esprit des noms Lueur et Semis |
| Code | Les identifiants restent en anglais : crate `se_brain`, outils `brain_*` et `talk_*`, fichiers `.sebrain` / `.setalk` | Règle du projet : le nom de marque ne change pas le code |

## Mini IA locales — cerveaux (phase 66)

| Sujet | Décision | Raison |
|---|---|---|
| Crate | `se_brain` (`crates/brain`), **aucune nouvelle dépendance** (réutilise `sha2`, `toml`, `serde`, `glam`, `bevy_ecs`) | Choix du mainteneur : tout le bloc Q en maison |
| Réseaux | MLP et GRU écrits en Rust pur ; poids `f32` (référence, entraînement) ou `i8` quantifiés par ligne (défaut) | Petits, rapides, sur tous les CPU |
| Calcul `i8` | Fichier en `i8`, calcul en `i16` (lignes complétées à 16) : l'instruction SSE2 `pmaddwd`, 2× plus rapide que `i8 × i8` sans SSE4 | Les vieux PC n'ont pas toujours SSE4 / AVX ; aucun `target-cpu` imposé |
| Déterminisme | `tanh` (Padé 7/6), sinus, partie entière et arrondi faits à la main (pas de `libm`), produits scalaires en ordre fixe, entiers exacts en `i8` ; décisions lues au début du tick et appliquées dans l'ordre des `EntityId` | Mêmes décisions sur toutes les machines et d'une exécution à l'autre ; plusieurs fils sans changer un bit |
| Fichiers | `.sebrain` TOML lisible + `.sebrain.bin` (seule exception binaire, comme `.sepak`) ; empreinte SHA-256 des poids dans le `.sebrain` ; forme des poids vérifiée contre l'architecture | Un fichier modifié à la main ou abîmé est refusé avec la marche à suivre |
| État | Mémoire GRU, dernière décision (`BrainOutput`), valeurs lues (`BrainVars`) dans l'ECS ; le réseau est partagé et sans état | Règle d'or 1 : rechargeable à tout moment |
| Sens | `target`, `nav_distance` (flow field `se_nav`), `rays` (navmesh, un échantillon par cellule), `nearby` (grille spatiale, cellule = plus petit rayon utilisé, 50 m au plus comme l'AOI), `var`, `clock`, `bias` | Ce qu'un PNJ de jeu lent a besoin de percevoir |
| Actions | `move_to` et `speed` pilotent le `NavAgent` (seulement s'ils changent) ; `choice`, `flag`, `value` sont lus en Luau (`brain.decide`) ou par d'autres systèmes | Le cerveau décide, la navigation exécute |
| Fréquence | `rate_hz` par cerveau (défaut 20), décalé par `EntityId` ; `lod` ralentit les PNJ loin de toute entité `BrainFocus` | Lisse la charge, coûte peu loin des joueurs |
| Performance | Critère tenu : 1000 PNJ × 4 871 paramètres = 1,85 ms par tick sur un cœur (conteneur de test) | Test `--release`, ignoré en mode debug |
| Outils MCP | 7 outils `brain_*` ; changer les sens ou les actions refait les poids, donc `confirm: true` | Confirmation avant écrasement |

## Ragdoll actif (phase 33 bis) — 2026-12-20, révisé le même jour

- **Corps rigides `rapier3d` par os, articulations anatomiques.** Première version (points Verlet + muscles) refusée par le mainteneur : les membres se tordaient comme sans os. Version actuelle : un solide par os (capsules, boîtes, volume qui touche le sol), articulations `rapier3d` limitées dans le repère de repos du personnage — genoux (0 à 145°) et coudes (0 à 145°) en charnière à un seul sens ; hanches, épaules, chevilles, poignets, colonne et cou en rotule avec amplitudes de flexion, d'écartement et de torsion humaines. Monde `rapier3d` privé par ragdoll (`enhanced-determinism`), sol = terrain échantillonné autour du corps depuis `GroundQuery` (le crate ne dépend pas de `se_physics`).
- **Muscles = moteurs d'articulation** réglés en accélération (ressorts amortis implicites, stables à 120 Hz internes) qui visent l'angle de l'animation ; tonus par état et par groupe (jambes, tronc, cou, bras) × `strength`.
- **Équilibre assisté pendant la titubation** : bassin ramené à hauteur et droit, élan freiné par les appuis, pieds qui font des pas sous le corps (sur les vitesses, pas de forces explicites raides).
- **Décision au serveur, pose répliquée.** Seul le serveur simule (`RagdollSims`, ressource non répliquée) ; le composant `ActiveRagdoll` porte position + rotation de chaque os, le client affiche la pose reçue mélangée à l'animation (`physics_weight`). Si la simulation est perdue (composant réécrit), elle renaît depuis les os.
- **Règle de chute lisible.** Chute si la vitesse horizontale dépasse 1,1 m/s × tonus, si le haut du corps penche plus que `fall_lean`, ou après 2 s de titubation ; un croc-en-jambe fait toujours tomber. En chute, les bras se tendent vers le sol dans le sens de la chute et la tête rentre.
- **Relevé = fondu de 1,2 s** de la pose au sol vers l'animation (pas encore de clip de relevé dédié).

## Mini IA locales — apprentissage (phase 67)

| Sujet | Décision | Raison |
|---|---|---|
| Méthode par défaut | Stratégies d'évolution : paires antithétiques, utilités par rang, Adam, épisodes répartis sur tous les cœurs ; le meilleur cerveau évalué est gardé | Simple, parallèle, insensible à l'échelle des récompenses, reproductible par graine |
| Autres méthodes | Imitation (démonstrations `.sedemo`), distillation d'un comportement coûteux, PPO léger (actions discrètes seulement) ; MLP seulement pour le gradient, GRU par ES | Rétropropagation maison, aucune dépendance |
| Terrains | Le vrai moteur headless (`Engine`, navmesh, mêmes sens et actions qu'en jeu), cartes générées par graine ; l'évaluation utilise d'autres graines (`EVAL_SEED_OFFSET`) ; trait `Environment` pour un terrain écrit pour un jeu | Ce qui est appris marche en jeu ; « jamais vues » est garanti |
| Flow fields des terrains | `flow_factor = 1` | La grille grossière est optimiste : un passage fermé y paraît ouvert |
| Cible d'étape | `Target::Step { var, of }` (ex. `{ var = "but", of = ["Puits", "Village"] }`) pour les sens | Le cerveau sait où est l'étape en cours ; apprendre seul à choisir entre deux directions selon une variable coûtait 10× plus de générations |
| Action `steer` | Déplacement direct (composant `BrainMotor`, système `brain_move`) : collisions contre le navmesh et les joueurs, glissement à ±30°, ±60°, ±90° | Évitement fin appris par le cerveau, sans bloquer dans les coins |
| Récompense | Fonction Luau pure `reward(before, after)` en sandbox, ou récompense par défaut (progrès, bonus par but, pénalité de collision) | Règle d'or 1 : aucun état dans Luau |
| Fichiers | `[training]` dans le `.sebrain` ; poids gelés par `brain_freeze` (`Command::WriteFile`, `confirm`) ; démonstrations `.sedemo` (JSON versionné) | Tout en texte, annulable |
| Dépendances | `mlua` ajouté à `se_brain` (déjà dans le workspace) ; `se_populate` et `image` en dépendances de développement (démo) | Aucune dépendance externe nouvelle |
| Personnalités | Un seul cerveau, traits en entrée (`var`), récompense qui dépend des traits ; gestes de haut niveau exécutés par le jeu | Variété sans script par cas ; validé par la démo piétons |

## Dialogues IA maison (phase 68)

| Sujet | Décision | Raison |
|---|---|---|
| Modèle | Petit transformeur décodeur écrit de zéro en Rust pur dans `se_brain::talk` (plongements appris, RMSNorm, attention causale multi-têtes, GELU, tête liée aux plongements) ; rétropropagation maison vérifiée par différences finies | Choix de Thomas : notre propre modèle, aucune dépendance ni modèle existant au départ |
| Taille | Modèle de base de ≈ 4,5 M de paramètres (dim 256, 6 blocs, contexte 256), poids `i8` par blocs de 64 (≈ 4,8 Mo) | Tient sur un vieux PC : < 200 Mo de RAM, des centaines de mots par seconde sur un cœur |
| Tokeniseur | BPE sur octets maison (2048 jetons), pré-découpage par mots, jetons spéciaux de structure (`<fiche>`, `<lore>`, `<quete>`, `<memoire>`, `<joueur>`, `<pnj>`, `<intention>`) | Tout texte s'encode, même un nom inventé ; structure explicite pour l'ancrage |
| Ancrage | Les faits du lore utiles à la question (mots partagés), la fiche du PNJ, ses quêtes et sa mémoire courte sont placés dans le contexte à chaque réponse, lus dans l'ECS (`TalkNpc`, `TalkMemory`, ressource `TalkLore`) | Le modèle recopie ce qui est vrai au lieu d'inventer ; le lore peut changer sans réentraîner |
| Intentions | Le modèle note seulement les intentions permises (`aucune`, `refuser`, `donner_quete <id>` des quêtes du PNJ, `vendre <objet>` de sa boutique) ; `validate_intent` côté serveur décide | Sortie toujours valide ; le serveur reste autoritaire |
| Jeu de données | Générateur maison sans modèle extérieur : mondes inventés (noms, lieux, faits, quêtes, boutiques), 9 catégories de questions ; 1 tournure sur 4 gardée pour l'évaluation ; l'IA du développeur ajoute ses propres échanges par MCP | Aucune API payante ; « jamais vu » garanti |
| Boucle d'itérations | Générer → entraîner (courtes itérations, taux décroissant) → évaluer (intention, ancrage, cohérence, français) → renforcer les catégories ratées → recommencer ; une version n'est publiée que si sa note dépasse la précédente (jusqu'à 4 essais) | Demande de Thomas (itérations internes, mode nuit possible) ; jamais de régression |
| Copie contrainte | Pendant la génération, un nom propre (majuscule hors début de phrase) ou un nombre doit être un mot du contexte d'ancrage, recopié lettre à lettre | Un petit modèle écorche parfois un nom (« Sombrebbois ») ou invente un lieu : impossible ainsi, aucune contradiction possible sur les noms et les prix |
| Base et affinage | Un modèle de base du moteur pré-entraîné une fois sur des mondes génériques (`assets/talk/base.setalk`), affiné par jeu sur sa fiche et son lore en quelques minutes | Chaque jeu part d'un modèle qui sait déjà parler et recopier |
| Repli | Dialogues écrits (phase 49) si les dialogues IA sont désactivés, le modèle absent ou la machine plus lente que `min_words_per_s` (15 par défaut, mesuré une fois) | Marche partout |
| Outils MCP | Préfixe `talk_` (`dialogue_` appartient déjà aux dialogues écrits de la phase 49) | Pas de conflit de noms |
| Format | `.setalk` (TOML : architecture, fiche, lore, historique des versions notées) + `.setalk.bin` (tokeniseur + poids), empreinte SHA-256 | Tout en texte sauf les poids, vérifiés |

## Mini vies livrées dans le jeu (phase 69)

| Sujet | Décision | Raison |
|---|---|---|
| Empaquetage | Le `.seproj` liste les ressources démarrées (`resources = ["mini-vie"]`) ; le build copie les ressources officielles absentes, leurs cerveaux et les modèles `talk/` du moteur dans le `.sepak`, et les garde malgré le tri des assets inutilisés ; le runtime démarre ces ressources depuis l'archive montée | Un jeu buildé emporte tout, sans Internet ; c'est le champ « ressources activées » prévu pour le `.seproj` |
| Racines | Cerveaux relatifs au dossier des ressources (`mini-vie/data/x.sebrain`, comme `data.load`), modèles de dialogue relatifs aux assets (`talk/base.setalk`) | Les cerveaux vivent avec leur ressource ; les modèles sont des assets du moteur partagés |
| Remplacement à chaud | `brain.reload({prefix})` et `talk.reload({prefix})` en Luau, appelés par le `on_start()` d'une ressource : `restart <ressource>` relit cerveaux et modèles. Les nouveaux fichiers arrivent par le manifeste d'assets (niveau 2) | Aucun mécanisme nouveau : la mise à jour à chaud des scripts (niveau 1) suffit, l'état reste dans l'ECS |
| Mini vies | Composants `Living` (besoins 0-100, rythme propre à chacun) et `LivingPlace` (besoins comblés) ; le cerveau lit `besoin_*` et `ici_*` et choisit un lieu (`move_to`) ; satisfaction concave (`1 − manque²`) | Un besoin délaissé coûte plus qu'un besoin à moitié comblé : un cerveau ne peut pas « oublier de manger » pour gagner des points |
| Apprentissage des routines | Hors ligne : imitation d'une règle écrite (« combler le plus urgent, rester jusqu'à être comblé ») puis stratégies d'évolution dans un village simplifié ; sans horloge en entrée | Sans départ par imitation l'évolution restait coincée (lieu lointain ignoré) ; avec une horloge, tout le village suivait le même horaire |
| Apprentissage en partie | Désactivé par défaut ; section `[brain_learning]` du `.seserver` ; ES « en miroir » sur la population (ids pairs θ+σε, impairs θ−σε), seulement les cerveaux listés, écart des poids au gelé ≤ `max_change`, pause si le budget CPU moyen est dépassé, retour automatique au gelé si la satisfaction baisse trois fenêtres de suite ; le `.sebrain` n'est jamais réécrit ; `brain_learning_reset` revient au gelé | Demande de la roadmap : borné, sûr, réversible en un clic. Seule la pause de budget dépend de la machine (comme la mesure de vitesse des dialogues) |
| Machine faible | ≤ 2 cœurs ou < 6 Go de mémoire (lue sans code natif : `/proc/meminfo`, `sysctl`) ; petit modèle si sa vitesse mesurée dépasse 2 × le minimum sur machine faible, sinon micro, sinon dialogues écrits (`TalkNpc.written`) | Le jeu tourne à côté des dialogues ; marche partout sans dépendance |
| Modèle micro | `assets/talk/micro.setalk` : 0,95 M de paramètres (dim 128, 4 blocs), ≈ 1 Mo, note générique 0,77 | Pour les petites machines ; même format et même ancrage que le petit modèle |

## Langues et accessibilité (phase 64)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Langues livrées | fr, en, es, de, it, pt-BR, ru, pl, ja, zh-CN ; référence des traductions = `en` | Les 10 marchés Steam principaux ; l'anglais sert de secours |
| Traduction | Faite par l'IA connectée en MCP (`list_missing_translations` → `set_translations`), aucune API de traduction payante | Pilotage par l'IA sans clé ni coût ; les arguments `{…}` et les pluriels sont vérifiés par le moteur |
| Pluriel | Suffixes de clé `.one/.few/.many/.other` (CLDR simplifié aux entiers), `{count}` formaté selon la langue | Lisible dans le JSON, sans format ICU à apprendre |
| Textes du moteur | `crates/i18n/locales/*.json`, intégrés au binaire (`include_str!`) ; un jeu les complète sans les écraser (`merge_missing`) | Toujours disponibles, même sans assets |
| Polices | Manrope (latin, cyrillique) + Noto Sans SC en secours, sous-ensemble GB2312 + JIS X 0208 + kana, graisse 600 figée (3,4 Mo, OFL) | La police complète fait 17,8 Mo ; le sous-ensemble couvre le japonais et le chinois courants |
| Daltonisme | Matrice 3×3 dans le shader des sprites (fond inclus) : identique à un post-traitement car le mélange alpha est linéaire ; correction (daltonisation) pour les joueurs, simulation (Machado 2009) pour les créateurs et `screenshot` + `color_vision` | Aucun passage de rendu en plus ; l'IA vérifie la lisibilité d'un jeu sur une capture |
| Dépendance ajoutée hors liste | `sys-locale` 0.3 (langue de l'interface Windows / macOS, sans `unsafe` dans notre code) | Windows n'expose pas la langue par variables d'environnement ; le workspace interdit `unsafe` |
| Limites | Filtre de couleur sur l'image 2D et l'UI (pas encore sur le rendu 3D) ; pas de lecteur d'écran ; pas d'écriture de droite à gauche (aucune langue livrée n'en a besoin) | Hors des 10 langues et du rendu 2D actuel |

## Phase 85 — Sillage (enregistrements de trajets)

| Sujet | Choix | Raison |
|---|---|---|
| Crate | `se_trail` (dépend de `se_vehicle`) | Les trajets pilotent surtout des véhicules ; PNJ, hélicoptères et caméras n'ont besoin que de `Transform3d` |
| Format | `.setrail` JSON, un échantillon par tick du pas fixe (`p`, `r`, `v`, `i`), une ligne par échantillon | Lisible et diffable ; relecture exacte sans rééchantillonnage |
| Relecture | Au serveur seulement ; les clients reçoivent les positions par la réplication habituelle | Serveur autoritaire : tous les clients voient la même poursuite, sans nouveau message réseau |
| Modes | `exact` (pose), `inputs` (état de départ + entrées dans la physique déterministe), `mixed` (suivi cinématique + écart latéral borné, côté opposé à l'obstacle, puis retour) | `inputs` garde les réactions physiques ; `mixed` sert aux poursuites qui doivent contourner ce que les joueurs mettent sur la route |
| Véhicule piloté | Marqueur `se_vehicle::ScriptedMotion` : le pas des véhicules ignore l'entité | Évite que la physique et le trajet se disputent la position |
| Ordre | Système Sillage avant `vehicle_step_system` | Les entrées rejouées servent au même tick : l'enregistrement et la relecture tombent juste au tick près |

## Greffe 1 : kit de mod et format .semod (phase 86)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Ouverture | Section `[mods]` du `.seproj`, `enabled = false` par défaut ; listes `components`, `prefabs`, `data`, `replaceable` (motifs `*`, `**`, dossier), `hooks`, `total_conversion = false` | Le créateur du jeu garde la main et voit exactement ce qu'il ouvre (plan Greffe validé le 2026-12-21) |
| Mod et ressource | Un mod est chargé au démarrage ; seule une ressource se recharge à chaud | Définition de Thomas (questionnaire mods, VIS-04) |
| Format | `.semod` = dossier ou zip déterministe : `mod.toml` (TOML, `version = 1`), `assets/`, `patches/`, puis `server/`, `client/`, `shared/` (phase 87) ; id `auteur.nom` | Même forme qu'une ressource, lisible |
| Signature | ed25519 sur `id`, `mod_version` et l'empreinte SHA-256 des fichiers ; clé `ed25519:<base64>` dans le manifeste ; non signé = accepté en solo (`LoadPolicy::allow_unsigned`) | Hash + signature d'auteur demandés ; le multijoueur exigera des mods vérifiés (phase 88) |
| Assets | Couches : le `.sepak` extrait reste intact, chaque mod se pose dans l'ordre des dépendances ; la vue finale est écrite une fois dans le cache (liens physiques vers la base) et réutilisée | Aucun changement dans le chargement des assets du moteur ; rien n'est réécrit dans le jeu |
| Remplacement | Un asset de base n'est remplacé que s'il est marqué remplaçable ; un fichier ajouté par un autre mod seulement si on en dépend ; sinon le mod est refusé (les autres continuent) | Règle du créateur, message clair |
| Patchs | `patches/<fichier>.patch` = JSON Merge Patch (RFC 7386) avec une extension : tableaux d'objets tous munis d'un `id` fusionnés par `id` (`_remove: true` retire) ; `patches/<fichier>.jsonpatch` = JSON Patch (RFC 6902) ; TOML converti par le même arbre JSON | Un patch ressemble au fichier qu'il modifie (débutants) ; JSON Patch pour insérer dans une liste sans `id` (entités d'une scène) |
| Composants | Dans une scène ou un prefab, les composants ajoutés ou modifiés doivent être dans `components` | La case « moddable » vaut aussi pour les composants |
| Conflits | Deux mods sans lien de dépendance qui modifient la même clé (pointeurs JSON qui se recouvrent) = erreur nommée, lancement bloqué (`--no-mods` pour jouer sans) | Plan validé : bloqué sauf patch de compatibilité (un mod qui dépend des deux) |
| Pipeline | Si des assets sont remplaçables, le build n'en fait ni atlas ni KTX2 et garde données et assets ouverts même inutilisés | Un mod remplace un fichier par son chemin d'origine |
| Kit de mod | `game/modkit/` : `modkit.toml`, `assets/` (seulement ce qui est ouvert), `schemas/components.json` (champs observés), `hooks.md`, `README.md` ; `editor --modkit` l'ouvre comme un projet | Le jeu est livré compilé ; l'éditeur ne voit que ce que le créateur a ouvert |
| Dépendances ajoutées hors liste | `ed25519-dalek` 2 (signature), `semver` 1 et `getrandom` 0.2 (déjà dans l'arbre) | Signature d'auteur sans `unsafe` dans notre code ; plages de versions standard |

## Greffe 2 : API Luau des mods et sécurité (phase 87)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Hôte | Un `ScriptHost` à part pour les mods (sandbox identique), scripts copiés sous `<id>/server|client|shared/` ; `shared/` chargé avant le côté | Les erreurs nomment le mod et le fichier ; un mod ne touche pas aux variables des scripts du jeu |
| Permissions | Accordées par le créateur (`[mods] permissions`) et demandées par le mod (`[permissions] requests`) ; une demande non accordée refuse le mod au chargement ; une table de l'API non demandée lève une erreur qui coupe le mod tout de suite. Tables : `entity`/`world` = `entities`, `ui`, `audio`, `input`, `render`, `net` = `net_events`, `db`, `hooks`, `exports` ; services de gameplay = `entities` | Le moddeur dit ce qu'il veut, le créateur ce qu'il permet, le joueur le voit avant d'installer |
| Couche d'API | `ScriptHost::set_env_overlay` : une table par script entre l'environnement et l'API (aucune copie de l'API) | Mécanisme générique, rien de spécifique aux mods dans `se_script` |
| Entre mods | `export(nom, fn)` à l'exécution du fichier, `exports["id"].nom()` ; bus `events.on("id:nom")` / `events.emit` limité à son propre id ; chaque appel d'un autre mod protégé (`pcall`) et attribué au mod appelé | Façon FiveM ; une panne chez un mod ne fait pas planter l'appelant |
| État | Registres de fonctions seulement côté Luau ; données des mods dans l'ECS, composant `Data`, clés `<id>:Nom` | Règle « l'état vit dans l'ECS », espace de noms par mod sans nouveau composant |
| Plantages | Toutes les erreurs d'exécution comptées (`take_tick_errors`, même répétées) ; 3 = désactivé ; témoin de lancement : un lancement interrompu donne un mode sans échec au suivant ; `bisect` coupe en deux en gardant les dépendances | Spécification de la phase ; la bissection retrouve un fautif en ⌈log₂ n⌉ + 1 lancements |
| Versions | `MOD_API_VERSION` = 1.0.0, `[compat] api` (semver) ; table `DEPRECATED` (`events.send` → `events.emit`, retrait prévu en 2.0.0) avec un avertissement par mod | Avertir avant tout retrait |
| Conversions totales | `total_conversion = true` dans `mod.toml` : passe outre les listes, refusé si `[mods] total_conversion = false` (défaut) | Choix validé : le créateur décide |

## Phase 84 — Immersion (VR), partie 1

| Sujet | Choix | Raison |
|---|---|---|
| Crate | `se_xr`, indépendant du rendu | Poses, stéréo, confort et réseau se testent sans casque ni GPU ; le runtime OpenXR viendra derrière l'interface `XrDevice` |
| Casque simulé | `SimulatedHeadset` (poses et manettes réglées par le code) | Tests, IA et essais sans matériel ; même chemin de code qu'un vrai casque |
| Manettes | Présentées à `se_input` comme une manette classique (sticks, A/B/X/Y, gâchettes, poignées) | Les actions d'`input.toml` marchent en VR sans nouveau type de liaison |
| Réseau | Nouveau message générique `ClientMessage::Extension { kind, payload }` (protocole 13, 4 Ko au plus), lu par le module concerné | Les poses VR et le « use » passent sans que `se_net` connaisse la VR ; le serveur valide tout (autorité) |
| Poses | Envoyées relatives à l'avatar, refusées au-delà de 2,5 m ou si non finies ; `XrRig` répliqué | Pas de téléportation par la tête ; les autres voient la tête et les mains |
| Saisie | Sur le front montant de la poignée, objet le plus proche à portée ; « use » PC = prendre, ou donner à une main VR serrée à moins d'1 m | Échange naturel entre joueurs VR et PC, décidé au serveur |
| OpenXR | Branché en partie 2, ci-dessous | |

## Phase 84 — Immersion (VR), partie 2 : OpenXR

| Sujet | Choix | Raison |
|---|---|---|
| Crate | `se_openxr`, à part de `se_xr` ; Windows et Linux, refus clair ailleurs | `se_xr` reste testable sans GPU, et tout le code lié à Vulkan tient dans un seul crate |
| API | OpenXR 1.0 avec `XR_KHR_vulkan_enable2` | Standard commun à SteamVR (Steam Frame, Index, Vive), Meta Quest Link, WMR et Monado ; aucun SDK de fabricant |
| Dépendances | `openxr` 0.22 (liaisons Rust de l'API de Khronos, MIT / Apache 2.0) et `ash` 0.38 (déjà tiré par wgpu) ; `libloading` (déjà là) | Il n'existe pas d'équivalent maison raisonnable à une API standard ; rien de plus dans les binaires que ces liaisons |
| GPU | Le runtime crée l'instance et le périphérique Vulkan avec les extensions que wgpu demande, puis wgpu les adopte (`wgpu-hal`) | On garde wgpu et tout le moteur 3D ; il dessine directement dans les images du casque, sans copie |
| `unsafe` | Limité aux modules `vulkan` et `runtime` de `se_openxr`, chaque bloc justifié | Interop avec une API C, permise par la règle des lints ; rien dans le reste du moteur |
| Chargement | Chargeur de Khronos s'il est présent, sinon négociation directe avec le runtime actif (registre Windows, fichiers XDG, `XR_RUNTIME_JSON`) | Le joueur n'a rien à installer et le jeu n'embarque pas de DLL |
| Rendu | Deux passages du même moteur 3D ; ombres et Lueur calculées pour une caméra commune, au milieu des yeux ; effets temporels, reflets d'écran et effets d'objectif coupés, MSAA à la place (`PostSettings::for_vr`) | Une image différente d'un œil à l'autre fatigue ; un historique partagé mélangerait les deux yeux. Le rendu en une passe (multiview) reste une optimisation à mesurer sur matériel |
| Manettes | Profils simple, Touch, Index, Vive, WMR | Le Steam Frame se présente par défaut comme des manettes Touch (documentation Steamworks) ; son profil propre attendra un essai sur matériel |
| Mode du client | Même boucle pour une scène locale et une partie en réseau (`vr::VrHost`) ; `vr = true` dans le `.seproj` démarre dans le casque, à l'écran si aucun ne répond | Un jeu VR reste jouable sans casque ; `--vr` seul exige le casque et dit quoi brancher |
| Mains des autres joueurs | Dessinées en plus de la scène, sans entité (`SceneModels::overlay`) | Rien à sauvegarder ni à répliquer de plus |
| Téléportation en ligne | Traitée par le serveur comme une marche rapide : arrêt aux murs (`NetServer::walk_towards`), arrivée sur le sol, 12 m au plus, rechargée à deux fois la vitesse de marche ; l'anti-triche en est prévenue (`CheatGuard::displace`) | Confort en VR sans offrir de vitesse ni de passe-muraille à un client modifié |
| Tests | Monado, runtime libre avec casque simulé, lancé par le test s'il est installé | Un vrai runtime OpenXR sans matériel ; la qualité ressentie, elle, demande un casque |

## Greffe 3 : mods en multijoueur (phase 88)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Distribution | Le serveur écrit `mods.json` (id, version, empreinte des fichiers, SHA-256 et taille de l'archive, côté, clé) et les archives `.semod` dans un dossier servi par le serveur d'assets de la phase 12, sur le port TCP de même numéro que le port UDP du jeu ; le client télécharge par hash (`/files/<sha256>`), miroirs et CDN d'abord | Réutilise le streaming d'assets (niveau 2) ; une adresse par contenu se met en cache partout |
| Vérification | Côté client : SHA-256 de l'archive, empreinte des fichiers et clé de l'auteur comparées à la liste ; côté serveur : `hello.mods` (id, version, empreinte) comparé au handshake par `ModPolicy` ; refus `Mods { detail }` qui nomme le mod | Le serveur reste autoritaire ; le joueur sait quel mod supprimer |
| Par défaut | `verified_only = true` : un serveur n'impose que des mods signés ; mods client optionnels refusés sauf liste blanche `auteur.mod@sha256:…` ; aucun en partie classée (`ranked`) | Choix validé : en multijoueur, seuls les mods vérifiés sont acceptés par défaut |
| Protocole | `PROTOCOL_VERSION` 14 → 15 (la phase 100 a pris 14) : `hello.mods` (omis s'il est vide), refus `mods` | Un ancien client reçoit « mets à jour » comme avant |
| Liste de serveurs | `ServerInfo` gagne `mods`, `mods_bytes`, `mods_url` ; étiquette « moddé » / « vanilla » | Le joueur voit la taille à télécharger avant de rejoindre |
| Mise à jour d'un mod | Annonce de niveau 3 (`announce_update` : sauvegarde, écran, reconnexion par jeton) | Choix validé : un mod n'est pas rechargé à chaud, seules les ressources le sont |
| Données | Composants des mods dans `Data` sous `<id>:Nom` (persistés avec le reste en PostgreSQL) ; `cleanup_mod_data` au retrait, `migrate_mod_data` pour renommer une clé | Espace de noms sans schéma de base à part |
| Kill switch | `ServerModsHost::kill` : le mod est refusé aux nouveaux clients et ses scripts serveur s'arrêtent | Couper une faille sans redémarrer |

## Greffe 4 : dépôt, profils, modpacks et outils IA (phase 89)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Dépôt | Dossier lisible : `depot.json` (fiches, versions, journal, notes, téléchargements, mis en avant, collections, modpacks) + `objets/<sha256>.semod` adressés par contenu | Même modèle que le streaming d'assets ; le portail de la phase 90 servira ce contenu en HTTP sans changer le client |
| Publication | Mod signé obligatoire ; nouvelles versions signées par la même clé et de version semver plus grande | Personne ne peut publier une « mise à jour » du mod d'un autre |
| Clé de l'auteur | Créée par `mod_publish` dans `<projet>/.simpleengine/cle_mods.txt`, jamais dans le mod ni le dépôt | La signature reste chez l'auteur |
| Profils | `profils/<nom>/mods/` dans les données du joueur, profil actif dans `actif.txt` | Plusieurs jeux de mods sans mélanger les versions |
| Modpacks | `.semodpack` TOML, mods épinglés par version **et** empreinte ; code court de 8 caractères Crockford tiré du SHA-256 du contenu (40 bits) ; saisie tolérante (tirets, minuscules, O/I/L) | Se dicte à l'oral ; un code ne peut pas désigner un autre contenu |
| Outils IA | `mod_create`, `mod_check`, `mod_test` (scripts serveur sans fenêtre, ms par pas), `mod_translate` (deux temps, l'IA connectée traduit comme en phase 64), `mod_publish` | Une conversation suffit, sans service payant |
| Écritures MCP | Les outils de mods écrivent les fichiers du mod directement, comme `mod_set_moddable` (phase 86) | Ce sont des fichiers hors scène ; l'historique Git du projet sert d'annulation |
| Navigateur en jeu (ajouté après la phase 90) | Écran `mods.browser` généré en Rust à chaque changement (pas de fichier `.seui` : la liste dépend des données), actions de boutons `mods.*` ; source = `--depot` ou `--portal` ; installer ou désinstaller prend effet au lancement suivant | Les mods se chargent au démarrage (décision Greffe 1) ; même UI maison que le reste du jeu, pilotable par l'IA |
| Steam Workshop (ajouté après la phase 90) | `se_platform::workshop` : publication (`create_item` + `submit`) et abonnements (`subscribed_items` + `item_install_info`) ; seuls les mods **signés** et non natifs s'installent ; un Workshop local (dossier) remplace Steam quand il est absent, ce qui teste tout sans client Steam ; App 480 pour les essais | Le Workshop ne fait que transporter les fichiers, la confiance vient de la signature ; un objet téléchargé pendant le jeu compte au lancement suivant |

## Greffe 5 : portail et code natif (phase 90)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Portail | Crate `se_portal` (axum, comme le serveur maître) posé sur un dépôt `ModRegistry` + `portail.json` lisible ; binaire `se_portal` derrière un proxy HTTPS (dédié OVH de Thomas, à voir avec la piste du site) | Même format que les dépôts locaux : le client installe pareil depuis un dossier ou depuis le portail |
| Publication | Moddeur inscrit (jeton, seul son SHA-256 est gardé) ; archive signée ; un id appartient à son premier auteur ; analyse automatique puis **revue humaine** avant toute mise en ligne, y compris pour chaque nouvelle version | Rien n'apparaît sans qu'un humain l'ait vu |
| Analyse « IA » | Règles déterministes et expliquées : exécutable hors `[native]` = refus ; code natif, `getfenv`/`setfenv`/`loadstring`/`debug.`/`os.`/`io.`, lignes obscurcies = avertissements pour la revue | Explicable au moddeur, sans service payant ; un modèle pourra s'y ajouter plus tard |
| Modération | Signalements distincts : au 3e (`report_threshold`), le mod repart en revue (retrait sur plainte) ; actions approve, remove, ban_author (tous ses mods retirés, publication refusée), feature | Réaction rapide sans attendre un modérateur |
| Âge et adulte | Âge 3, 7, 12, 16 ou 18 ; contenu adulte = 18 et caché tant que `adult=1` n'est pas demandé ; filtre `max_age` | Classement simple, filtre par défaut prudent |
| Argent | `COMMISSION_PERCENT` = 0 ; prix accepté seulement si le jeu l'autorise (`GamePolicy::paid_mods`, `jeux.toml`) ; paiement non branché | Choix de Thomas : zéro commission, le créateur décide |
| Licence | Choisie par le moddeur dans `mod.toml`, CC-BY-4.0 proposée par défaut (déjà en phase 86) | Questionnaire mods |
| Code natif | Section `[native] libraries` (`<os>-<arch>` → fichier) ; jamais installé en un clic (dépôt, portail), jamais imposé ni téléchargé par un serveur ; chargé par `se_native_mods` après l'accord du joueur, gardé par empreinte des fichiers (un mod modifié redemande) ; ABI C versionnée | Recommandation validée par Thomas le 2026-12-21 |
| Anti-triche | `HelloMod.native` (absent = faux, protocole 15 inchangé) ; un serveur dont `[anticheat] enabled` est vrai refuse tout mod natif annoncé, message qui le nomme | Un serveur compétitif ne laisse pas entrer de code hors sandbox ; un client menteur relève de l'anti-triche lui-même |
| Exception à `unsafe` | `#![allow(unsafe_code)]` dans `se_native_mods` seulement (charger une bibliothèque et lire ses symboles via `libloading`, chaque bloc commenté `SAFETY`) et dans la bibliothèque de test `se_native_fixture` (`#[unsafe(no_mangle)]`) ; le reste du workspace garde `unsafe_code = "deny"` | Exception demandée par le plan Greffe, isolée dans un crate que seul le chargement natif utilise |
| Dépendance ajoutée | `libloading` 0.8 (déjà dans l'arbre via d'autres crates) | Chargement portable des DLL / .so / .dylib |

## Élan 4 : mémoire et chargement (phase 101)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Fils de travail | `se_core::par_*` découpe toujours en un morceau par fil (`worker_threads`) mais exécute les morceaux sur la réserve persistante de `rayon` (`rayon::join`, tâches sur la pile) ; `par_fill` écrit dans un tampon gardé par l'appelant | Lancer des fils scopés à chaque tick allouait et coûtait ~50 µs par fil ; un pool persistant sans `unsafe` de notre côté n'existe pas en `std` |
| Allocations mesurées | Pas d'allocateur maison dans le moteur (il faudrait `unsafe`) : un binaire, banc ou test branche une sonde (`set_alloc_probe`) sur un allocateur compteur (`stats_alloc`, dépendance de développement) ; `TickProfile` note alors les allocations de chaque étape | Mesure exacte quand on en a besoin, zéro coût sinon |
| Tick chaud | Requêtes `QueryState` et tampons gardés dans des ressources internes (snapshot des transforms, navigation, obstacles, physique) ; restent hors de notre code : les points d'un chemin A* nouvellement calculé (événement) et quelques petits tableaux par pas dans rapier3d | « Zéro allocation » vérifié par `crates/server/tests/tick_sans_allocation.rs` pour tout le code du moteur |
| Scènes | Lecture en une passe : entités gardées en texte brut (`RawValue`, feature `raw_value` de `serde_json`), composants décodés en parallèle par le registre (`decode`, sans le monde), puis posés dans l'ordre du fichier ; format `.sescene` inchangé | ×5 sur la ville de la démo ; même résultat, même tout-ou-rien, mêmes messages d'erreur |
| Cache des assets préparés | Textures PNG décodées rangées en RGBA + zstd niveau 1 (`<empreinte>.seprep`, format interne binaire) dans `<cache du jeu>/prepared`, à côté des extractions `.sepak` (pas dedans : la purge des versions ne le vide pas) ; seulement au-delà de 16 Kio ; toute erreur du cache = décodage normal | Relire des pixels zstd est ~4× plus rapide que redécoder le PNG ; un asset modifié change d'empreinte |
| Dépendances ajoutées hors liste | `rayon` 1 (réserve de fils) ; `stats_alloc` 0.1 (dev seulement) | Standard de fait en Rust ; aucun `unsafe` dans notre code |

## Ville RP en ligne (phase 65)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Publication | Téléchargement sur se.simplegames.fr et serveur public, sans Steam (choix du mainteneur) | Une démo du moteur n'a pas besoin d'une page de boutique |
| Décor | Les réglages `LivingCity` voyagent (message `extension` du serveur, `PROTOCOL_VERSION` 16), le client régénère bâtiments, forêt et avions | Des dizaines de milliers de pièces statiques sans un octet de réplication |
| Murs | Une fonction pure partagée (`WalkRule`, `Ground::push_out`) rejouée par la prédiction, au lieu de corps `rapier3d` par bâtiment | Pas de correction le long des murs, coût constant grâce à une grille |
| Traversées | Les piétons passent au rouge des voitures, sur les passages seulement ; une voiture reste à la ligne si la sortie du carrefour est pleine | Sans règle de priorité, piétons et voitures finissaient par s'attendre tous (test `traffic_and_walkers_never_jam`) |
| Foule aux coins de rue | Un piéton qui marche 4 s sans faire 2 m ignore les corps des autres jusqu'à en être sorti ; après 10 s contre une voiture garée, il coupe au travers | Ceux qui attendent au feu ne s'écartent pas : 154 piétons sur 1 500 finissaient figés en 82 min. Une seconde de chevauchement se voit moins qu'une foule arrêtée |
| Tenue d'un personnage posé os par os | Une copie du modèle par tenue, 256 au plus | Les couleurs par pièce n'existent que dans la foule ; les ajouter à tous les modèles coûterait à chaque objet dessiné |
| Touche M en ligne | Suivie d'après la lettre écrite, pas d'après sa place | L'écran annonce « M : carte » et un clavier français place M ailleurs ; ZQSD reste suivi par sa place |
| Niveaux de détail calculés d'un personnage | Jamais moins de 256 triangles | Sous ce nombre, un corps perd ses membres, et l'économie est nulle : les quelques personnages sans niveaux fournis sont surtout des joueurs |
| Archive Windows de la démo | Construite à la main par `release-windows.yml` (option `ville_rp`), sur une machine de GitHub ; artefact gardé 7 jours, rien n'est publié | Même script et mêmes contrôles que sur un PC, sans immobiliser celui du mainteneur |
| Rayons | Deux TLAS (décor, objets mobiles), interrogées par chaque rayon ; un modèle est mobile dès que ses instances changent à nombre égal, puis redevient décor après 600 images sans mouvement | Refaire la TLAS de 34 000 instances coûtait 10 ms par image sur le PC fixe ; image identique, testée au bit près |
| Instantané `--restore` | Les entités de la ville sont recréées à chaque démarrage, seul le composant `LivingCity` compte | Une ville corrigée ou agrandie s'applique au redémarrage |
| Refus de version | « Installe la dernière version. » au lieu de « Mets à jour via Steam. » | Les jeux du moteur ne sont pas tous sur Steam |

## Compatibilité dans le temps (phase 157)

Règle publique : [`compatibilite.md`](compatibilite.md).

| Sujet | Décision | Pourquoi |
|---|---|---|
| Période d'annonce | Deux versions mineures avant la 1.0, puis jusqu'à la majeure suivante | Assez long pour corriger, assez court pour ne pas figer un moteur jeune |
| Formats de fichiers | Lisibles pour toujours | Un vieux projet vaut plus que quelques lignes de conversion |
| Table des remplacements | Un fichier TOML ; le code de l'ancienne fonction disparaît tout de suite | Une seule implémentation à maintenir, et la même table sert à avertir, à traduire et à réécrire |
| Contrôle en CI | Un test qui relève l'API sur un vrai serveur et un vrai éditeur | Rien à déclarer : une fonction ajoutée est suivie dès sa publication |
| Témoins | Depuis la 0.1.0, alors que la roadmap demande la 0.2 | Seule la 0.1.0 est publiée : sans elle, le contrôle ne vérifierait rien aujourd'hui |
| Ouvrir un ancien projet | Jamais de mise à jour automatique des scripts | Un aperçu d'abord ; l'ancienne écriture marche en attendant |
| Version d'ouverture (double-clic) | Celle du projet si elle est installée, sinon une plus récente | Pas de surprise au milieu d'un projet |
| Crate `se_compat` | Nouveau, sans dépendance nouvelle | Lu par l'ECS, les scripts, le MCP et le build |

## Assets sans lien cassé (phase 133)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Où vit l'identifiant | Une fiche `.semeta` (TOML) à côté de chaque asset, suivie par Git | Lisible, déplacée avec le fichier, sans base centrale à fusionner |
| Ce qu'écrivent les scènes | Toujours des chemins ; `id:…` est accepté mais jamais imposé | Une scène reste lisible par un humain et par une IA |
| Fichier déplacé sans sa fiche | Retrouvé par son contenu, sinon par son nom s'il est unique | L'explorateur ne déplace pas la fiche tout seul |
| Ancienne place reprise par un autre fichier | Le lien désigne le nouveau fichier | C'est ce que fait quelqu'un qui remplace une image |
| Réparation dans l'éditeur | Automatique et hors historique ; par MCP, annulable | Annuler dans l'éditeur remettrait des liens aussitôt réparés |
| Fichiers à nom fixe, `resources/`, `i18n/` | Pas de fiche | Le moteur les cherche à un endroit précis |
| Jeu distribué | Pas de fiches ; un petit `asset_index.json` seulement si un lien en dépend | Rien d'inutile à télécharger |
| Dépendances | `sha2` et `toml` (déjà utilisées) entrent dans `se_core` | Aucune nouvelle brique |

## Roadmap par système (phases 110 à 171) — 2026-12-21

| Sujet | Décision | Raison |
|---|---|---|
| Langage des briques | Tout en Rust ; une brique existante n'est reprise que si elle est en Rust, très bonne et modifiable pour SE | Choix du mainteneur |
| Lumière, physique, ragdolls | Calcul fondé sur les lois physiques, comparé à une référence (phases 149 et 150), puis optimisé à fond sans changer le résultat au-delà du seuil d'écart | Exigence du mainteneur : rendu réaliste et cohérent, puis le plus rapide possible |
| Formules de matériau (phase 149) | Un seul modèle, `brdf.wgsl`, pour le temps réel et la référence : GGX, Smith corrélé, rebonds entre microfacettes par une table d'énergie calculée d'avance | Sans formules communes, un écart entre les deux images ne dit rien ; la table est plus juste qu'une formule ajustée (0,7 % d'erreur) |
| Atténuation des lampes (phase 149) | 1/d² exact dans les deux rendus, borné à 5 cm ; la portée éteint la lampe en temps réel seulement | Loi physique ; l'extinction à la portée sert à ne calculer que les lampes proches |
| Mesure d'écart d'image (phase 149) | Méthode FLIP réécrite en Rust d'après l'article de 2020, sans dépendance | Proche de ce que voit un joueur, contrairement à une différence de pixels |
| Caustiques de la référence (phase 149) | Reflets de lampes et de soleil après un rebond mat floutés (rugosité 0,35 au moins), énergie gardée | Sans cela, l'image garde des points blancs même après des milliers d'échantillons |
| Données des matériaux | Une seule bibliothèque pour la lumière, la physique et le son (phases 152 et 153) ; valeurs mesurées, avec unité et source, tirées de données libres ; une valeur inconnue reste marquée inconnue | MatWeb interdit la redistribution, et les compilations du NIST sont sous droits |
| Chaleur, électricité, pression | Simulées par zones, objets et réseaux avec les lois réelles (phases 154 à 156), décidées au serveur ; pas de simulation de fluide complète dans tout le monde | Trop coûteux en temps réel avec 1000 joueurs ; les résultats utiles au jeu restent justes |
| Compatibilité | Un projet ancien doit s'ouvrir et se jouer avec une version plus récente (phase 157) | Des jeux seront vendus et doivent durer |
| Véhicules | Un véhicule est un assemblage de pièces simulées, réglable d'« arcade » à « simulation » (phases 118 et 166 à 170) ; décidé au serveur, prédit chez le conducteur | Un seul système pour tout ce qui roule, flotte ou vole ; un débutant garde une conduite facile |
| Données des joueurs | Rapports et statistiques envoyés seulement avec l'accord du joueur (phase 164) | Respect du RGPD |
| Création par MCP | Chaque nouveauté des phases 110 et suivantes est utilisable par MCP dès sa sortie, et son critère est rejoué par l'IA | Un débutant crée son jeu en le décrivant |
| Exceptions non Rust | Luau (C++) pour les scripts ; DLL Steam et Tracy en option ; pilotes et bibliothèques du système | Pas d'équivalent Rust éprouvé pour Luau ; Valve ne fournit que sa DLL |
| Briques C à remplacer | `zstd` : fait en phase 148. `ring` / `aws-lc` : gardés, voir « Tout Rust (phase 148) » | La règle ne doit pas coûter en débit ni en sécurité |
| Moteur physique | `rapier` gardé, modifié si besoin : réglages et points d'extension d'abord, copie modifiée ensuite, chaque changement noté ici | Rust, déterministe, multicœur depuis 0.35 ; une copie oblige à reporter les mises à jour |
| Logique multicœur | Autorisée par les phases 112 et 117 si le résultat reste identique au bit près avec 1 ou N fils ; d'ici là, un seul fil | Garde la règle du déterminisme |
| Voix | **Fait.** Opus par une bibliothèque Rust (phase 130), à la place de l'ADPCM maison | Moins de débit à qualité égale |
| Texte | Mise en forme par une bibliothèque Rust (phase 143) | Écritures arabe, hébraïque et indiennes ; **Parley 0.13** retenu, voir « Texte complet (phase 143) » |
| Mobile | Android et iOS deviennent des plateformes officielles (phase 147) | Objectif du moteur |
| API Luau | Une seule table décrit chaque fonction (types, explication, exemple) ; complétion, fichier `.d.luau`, wiki, MCP et tests en sortent. Les nouvelles fonctions prennent des arguments à la suite, contrôlés avant l'appel ; les services de gameplay gardent leur table d'arguments, partagée avec le MCP (phase 136) | Une documentation écrite à part finit fausse ; un débutant lit `camera.follow(self)` sans aide |
| Réseau des scripts | Messages `net.*` sur le canal d'extension existant, expéditeur donné par la connexion, 32 messages par joueur et par tick ; rien ne passe par `message.*` (préfixe `net:` réservé) (phase 136) | Un client ne peut ni usurper un joueur ni déclencher un message interne du serveur |
| Poussée et impulsion | `physics.push` ajoute une vitesse, quelle que soit la masse ; `physics.impulse` donne une quantité de mouvement (N·s) (phase 136) | Un débutant règle un saut en m/s ; la version physique reste disponible |
| Navigation des scripts | `nav.go_to` construit seul le maillage des chemins s'il n'existe pas (phase 136) | Marche dès le premier essai, sans réglage |

## Entrées et écran partagé (phase 131)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Contextes | Un seul contexte actif par joueur, plus les actions de `[actions]`, valables partout | Plus simple à comprendre qu'une pile de priorités ; un menu et une voiture ne sont jamais actifs ensemble |
| Visée | `input.motion` renvoie des degrés, à la souris (`mouse_sensitivity`) comme au stick (`stick_speed`) | Le même script marche avec les deux, quel que soit le nombre d'images par seconde |
| Contexte changé touche enfoncée | La touche ne compte dans le nouveau contexte qu'après avoir été relâchée | Le clic qui ferme un menu ne tire pas |
| Manettes | Seul : toutes les manettes commandent le joueur. À plusieurs : une chacun, le premier garde clavier et souris ; une place ne change plus de main | On branche et on joue, sans écran de choix obligatoire |
| Touches du joueur | Écarts avec le jeu gardés dans `input_user.toml` (dossier du joueur), pas de copie complète | Une mise à jour du jeu peut ajouter ou changer des actions sans effacer ses choix |
| Écran partagé | Chaque vue est rendue dans sa texture avec son propre historique, puis posée à l'écran | Image identique à la caméra seule ; aucun mélange entre les vues |
| Lumière à plusieurs vues | Sondes à la place de Lueur, sans cache d'ombres, budget de temps divisé par le nombre de vues | Lueur garde un seul historique de caméra ; l'éclairage reste cohérent entre les vues |
| Éditeur | La souris et la molette vont au jeu en lecture ; l'écran partagé se voit dans la capture et le client, pas dans la vue de l'éditeur | La vue de l'éditeur garde sa propre caméra (phases 145 à 147) |

## Mixage (phase 128)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Console | `assets/audio/mixer.toml` facultatif : sans lui, six bus, quatre mixages, la musique qui baisse sous la voix et le limiteur existent déjà | Un débutant n'a rien à régler ; un fichier court ne décrit que ce qui change |
| Volumes | Total d'un bus = joueur × console × mixage, multiplié par celui de ses parents | Le réglage du joueur n'est jamais écrasé par un état du jeu |
| Choix du mixage | Demande explicite, sinon mixage lié à l'état musical, sinon celui par défaut | Un combat change la musique et le mixage d'un coup, une pause reste prioritaire |
| Atténuation | Calculée sur le fil audio, sur le niveau réellement entendu du bus déclencheur ; deux déclencheurs ne s'ajoutent pas | Ne dépend pas des images par seconde ; une voix coupée par le joueur ne baisse pas la musique |
| Limiteur | Maison, à anticipation (4 ms de retard), plafond −1 dBFS, dernier traitement avant le volume général | Le plafond est garanti par le calcul sans écrêter ; le compresseur de kira laisse passer les attaques |
| Carte son | `se_audio` ouvre `cpal` lui-même au lieu de passer par la sortie de kira ; `cpal` devient une dépendance directe (il était déjà compilé avec kira) | La sortie de kira abandonne pour de bon si aucun périphérique ne reste quand le casque est débranché, et refuse de démarrer sans carte son |
| Pendant la coupure | Le mixage continue en silence | La musique et les sons reprennent là où ils en seraient, sans rien relancer |
| Carte figée | Sans appel de la carte pendant 2 s, elle est rouverte | Certains pilotes s'arrêtent sans signaler d'erreur (vu avec un serveur de son arrêté) |
| Client multijoueur | La voix des joueurs passe sur le bus `voice` ; ce mode a son propre moteur audio, sans musique pour l'instant | La baisse de la musique y servira quand il jouera les sons de la scène |

## Fin de l'audit de fiabilité (phase 107)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Plafond d'argent | `MAX_COINS` = 2^53 − 1 par porte-monnaie ; un gain qui le dépasse est refusé, jamais tronqué | Au-delà, Luau et JSON (nombres `f64`) perdent des pièces à l'unité ; un refus se voit, une perte non |
| Débordements en version distribuée | `overflow-checks` pour `se_gameplay`, `se_store`, `se_persist` et `server` seulement | Le rendu et la physique n'en paient pas le coût |
| Récompense qui ne passe pas | La quête ou le combat se termine, la récompense refusée est signalée par un évènement | Un inventaire plein ne doit pas bloquer une partie |
| Nombres impossibles dans une scène | `NaN` et infini enregistrés à 0 | Une scène qui se rouvre vaut mieux qu'une valeur déjà perdue |
| Scène sans titre | Premier nom libre (`sans_titre_2.sescene`…), sans fenêtre de choix | Aucune question à un débutant, aucune perte |
| `empty.sescene` | Modèle copié dans une scène sans fichier, jamais ouvert | Sinon le travail s'enregistre dans le modèle |
| Scène changée par MCP | Reste annulable ; le fichier ouvert suit la scène, à l'annulation aussi | Ctrl+S écrit toujours dans le fichier de ce qui est affiché |
| `save_scene` pendant une partie | Refusé dans l'éditeur, autorisé ailleurs (serveur, client) | Même règle que Ctrl+S |
| Symboles de debug | Numéros de ligne pour nos crates, rien pour les dépendances | Les traces d'erreur restent lisibles ; le dossier de build ne remplit plus le disque |
| Fuzzing | `cargo-fuzz` (libFuzzer, nightly) dans `fuzz/`, hors workspace | Outil de test seulement ; aucun équivalent en pur Rust aussi efficace |
| Alertes `cargo audit` | Quatre crates non maintenus ou sans effet pour nous, acceptés un par un dans `.cargo/audit.toml` | Tirés par `rapier`, `egui_dock`, `renet2` et `ab_glyph`, sans version corrigée |
| Lecteur d'écran sous Linux passé à zbus 6.9 (27 décembre 2026) | `vendor/accesskit` remplace `accesskit_unix`, `accesskit_atspi_common` et `atspi-common` par des copies adaptées à zbus 6.9 officiel | Règle du mainteneur : ne jamais laisser une faille passer. RUSTSEC-2026-0724 n'est corrigée qu'en 6.9 et AccessKit demande encore zbus 5. Corriger zbus 5 chez nous aurait laissé la faille dans la liste d'exceptions de `cargo audit`, qui ne lit que les numéros de version : écarté. Une vraie faille n'entre donc jamais dans `.cargo/audit.toml`, même corrigée de notre côté. Le 30 décembre, RUSTSEC-2026-0740 : passage à zbus 6.11 officiel, sans autre changement. Le 1er janvier 2027, RUSTSEC-2026-0752 : passage à zbus 6.12 officiel, de même. Les copies disparaissent dès qu'AccessKit suit |
| Dépendance ajoutée hors liste | `subtle` 2.6 (comparaison à temps constant) | Pur Rust, déjà présent par `ed25519-dalek` |
| Fichiers `.glb` | Contrôlés par `se_anim::glb::open_glb` avant le crate `gltf`, qui panique sur un fichier abîmé | Un modèle téléchargé ou mal exporté ne doit pas fermer l'éditeur ; garder le crate évite de réécrire un lecteur |
| Édition à plusieurs | Aucune commande de fichier n'est acceptée du réseau, 32 connexions au plus, 5 s pour se présenter ou lire | Rejoindre une session ne donne pas accès au disque des autres |
| Sessions des joueurs partis | 50 000 en mémoire, les plus anciennes oubliées d'abord | La base de données garde le reste ; sans elle, la mémoire reste bornée |
| Tests d'entrées absurdes | Version courte dans la suite, version longue par variable d'environnement | La suite reste rapide, la chasse longue se lance à la main |

## Nouveau projet et modèles de jeu (phase 108)

| Sujet | Décision | Raison |
|---|---|---|
| Crate `se_starter` | Création de projet, modèles, projets récents et exemples dans un crate léger, sans moteur | L'éditeur, les outils MCP et l'installeur partagent le même code |
| Modèles | Trois modèles embarqués dans les programmes, scripts commentés, réglages dans le composant `Data` | Un débutant règle son jeu depuis l'inspecteur avant de lire le code |
| Projet sans fenêtre dédiée | L'écran d'accueil occupe toute la fenêtre ; sans projet, l'éditeur travaille dans un brouillon du dossier de données | L'éditeur et le serveur MCP restent disponibles avant le premier projet |
| Changement de projet | La disposition des panneaux, le serveur MCP, ses jetons et les builds en cours sont gardés | Un client IA n'a pas à se reconnecter |
| Exemples | Toujours ouverts dans une copie | Une mise à jour du moteur ne peut pas effacer le travail de l'utilisateur |
| Vue 3D de l'éditeur | Rendu du jeu avec une caméra orbitale ; caméra de la scène pendant Play | Ce qu'on voit dans l'éditeur est ce que verra le joueur |
| Déplacement en 3D | Seul l'objet déjà sélectionné se déplace ; glisser à côté tourne la caméra | Pas de déplacement involontaire |
| `UiLabel` | Répliqué et dessiné partout où le jeu s'affiche | Un tableau des scores écrit par le serveur est visible sans script client |
| « Jouer à plusieurs » | Serveur sur `127.0.0.1` et deux clients, lancés comme programmes séparés | Même code que le jeu publié, rien d'exposé sur le réseau |
| Build sans Rust | Runtime précompilé dans `bin/runtime/`, livré par l'installeur ; compilation gardée dans le dépôt | Un débutant n'installe pas de chaîne de compilation |
| Travail non enregistré | Les outils MCP de changement de projet refusent, sauf `discard: true` | Règle de confirmation avant écrasement |
| Écran « Projets » du hub | Crée le projet lui-même puis lance l'éditeur avec `--project` | Fonctionne avec toutes les versions installées |
| Dépendances | `image` dans l'éditeur, `wgpu` dans le client | Déjà dans la stack validée |

## Tutoriels et aide aux débutants (phase 109)

| Sujet | Décision | Raison |
|---|---|---|
| Tutoriel | Il regarde l'état de l'éditeur et n'agit jamais à la place de l'utilisateur | Les gestes appris servent ensuite ; l'IA peut suivre le même parcours par MCP |
| Projet du tutoriel | Un vrai projet, créé depuis le modèle de plateforme 2D | L'utilisateur termine avec un jeu compilé qu'il peut continuer |
| Avancement | `tutoriel.json` dans le dossier de données de l'éditeur | Reprise possible, projet non modifié |
| « Ajouter un script » | Script de départ commenté, qui bouge l'objet tout de suite | Un résultat visible avant d'écrire du code |
| Nouvelle scène | Nom demandé à la création, option « scène de départ » cochée | Pas de fichier `sans_titre`, pas d'édition du `.seproj` à la main |
| Erreur au démarrage | Message dans une fenêtre du système (PowerShell, `osascript`, `zenity` ou `kdialog`), sans dépendance | Un programme lancé d'un double-clic n'a pas de console |
| Exemples | Attrape-étoiles (2D), circuit (3D, voiture), loup (en ligne), survie | Un exemple commenté par genre demandé dans la roadmap |
| Code du wiki | Identique aux scripts de l'exemple, vérifié par un test | Un tutoriel ne peut pas se périmer sans que les tests le disent |
| Validation | Phase non cochée tant qu'une personne qui n'a jamais codé n'a pas terminé le tutoriel | Critère de la roadmap |

## Objets attachés (phase 110)

| Sujet | Décision | Raison |
|---|---|---|
| Position | `Transform` et `Transform3d` restent la position dans le monde ; la place locale est dans `Parent.local` | Rendu, physique, réseau et scripts existants marchent sans changement |
| Écriture d'un enfant | Écrire sa position monde recalcule sa place locale par rapport au parent | Un passager marche sur un bateau qui avance sans code particulier |
| Échelle | Position, rotation et échelle se combinent séparément, sans cisaillement | Un transform reste toujours lisible et inversible ; même choix que la plupart des moteurs |
| Suppression | Supprimer un parent supprime ses enfants, sauf les joueurs, détachés sur place ; `keep_children` les garde tous | Pas de roue orpheline, et un joueur ne disparaît jamais avec sa voiture |
| Réseau | La zone d'intérêt d'une famille est celle de son ancêtre ; un enfant ne reçoit aucun instantané tant que le client connaît son parent | Apparition d'un bloc, aucune pièce en retard, moins de débit |
| Physique | Un corps dynamique attaché est piloté par son parent (cinématique) ; les formes composées restent à la phase 114 | Un objet porté ne doit pas tomber des mains de son porteur |

## Cœur increvable (phase 111)

| Sujet | Décision | Raison |
|---|---|---|
| Panique d'un système | Attrapée, signalée, système désactivé jusqu'à `system_enable` ; pas de nouvel essai automatique | Un système cassé qui repanique à chaque tick coûterait plus cher que son absence |
| Désactivation | Par la ressource `Stepping` de `bevy_ecs` (feature `bevy_debug_stepping`), posée seulement s'il y a un système à arrêter | Aucun coût quand tout va bien, aucun fork de `bevy_ecs` |
| Profil de compilation | `panic = "unwind"` reste obligatoire (défaut de Rust) | Avec `abort`, une panique arrêterait le programme sans rien isoler |
| Anciens fichiers | Convertis en mémoire à l'ouverture, écrits dans la nouvelle version à l'enregistrement ; `upgrade_files` pour tout un projet | Ouvrir un fichier ne le modifie jamais |
| Partie rejouable | État de départ, entrées, modifications venues de l'extérieur du tick et empreinte par tick, en JSON (`.sesession`) | Un bug se partage par un fichier lisible, et l'écart est daté et nommé |
| Relecture | Refusée tant que des joueurs sont connectés | Elle remplace le monde |
| Démarrage de l'enregistrement | Le monde est reposé à neuf, sauf si des joueurs sont connectés | Les caches (physique, scripts) repartent du même point qu'à la relecture |

## Matériaux réels (phase 152) — 2026-12-21

| Sujet | Décision | Raison |
|---|---|---|
| Emplacement | Un crate pur `se_matter`, sans dépendance au moteur ; données TOML embarquées, complétées par les `.semat` du projet | Lumière, physique, son et destruction lisent la même source |
| Valeur inconnue | Absente du fichier et listée comme inconnue ; si un système a besoin d'un nombre, il prend une valeur marquée `estimated` ou `engine_default`, et la commande le dit | Ne jamais faire passer une hypothèse pour une mesure |
| Valeurs théoriques | Densités calculées d'éléments jamais pesés écartées | Ce ne sont pas des mesures |
| Seconde source | Une confirmation doit être indépendante : les lignes d'une base qui recopient la première source ne comptent pas. En cas de désaccord, la marge couvre les deux et une note le dit | Une copie ne confirme rien |
| Frottement et rebond d'un objet seul | Frottement du matériau contre lui-même, rebond contre du béton ; `Library::contact` donne la valeur du couple | Rapier n'a qu'un coefficient par collider ; le couple réel arrive avec les phases 116 et 150 |
| Couleur des métaux | Calculée depuis l'indice optique complexe et l'œil standard CIE 1931, jamais réglée à la main | Critère de la phase |
| Couleur des autres matériaux | Mesurée quand elle existe, sinon estimée et signalée | Peu de matériaux courants ont un indice publié |
| Sources | Données libres, avec licence notée par source ; MatWeb et compilations du NIST exclus | Redistribution interdite |

## Captures et occlusion fidèles (phase 105) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Image isolée (`screenshot`, images de référence) | Aucun historique, aucune fusion lointaine (HLOD) en attente, aucun niveau de qualité automatique ; 32 rayons d'ombre par pixel | La même scène donne la même image, et l'ombre n'a pas d'images suivantes pour se lisser |
| Ordre de dessin | Par nom de modèle, pas par ordre de chargement | Recharger une scène ne change plus un seul pixel |
| Fusion HLOD du début | Cellules fusionnées en parallèle ; au-delà de 20 000 objets, ceux qui attendent leur première fusion restent hors de la structure de rayons | La structure n'est plus refaite avec 200 000 objets à chaque image ; au loin, reflets et ombres tracées arrivent quelques images plus tard |
| Reprojection temporelle | Matrice « image courante vers précédente » calculée en `f64` sur le CPU | En `f32`, l'erreur loin de l'origine décalait l'historique et dentelait les arêtes |
| Lueur sans sonde visible | Six rayons fixes en cosinus depuis la surface | Une façade de ruelle ne tombe plus au noir |
| Ombres fines par rayons | Deux rayons par pixel (un avant), répartis dans la surface que le pixel voit et décalés à chaque image | D'un seul point par pixel, l'ombre d'un poteau plus fine qu'un pixel passait entre deux rayons. Les bords d'ombre sont plus lisses : images de référence `soleil`, `metal` et `verre` refaites après contrôle à l'œil |
| Boucles parallèles du rendu | Réserve de fils `rayon`, comme `se_core::par`, au lieu de fils lancés à chaque boucle | Une image de 200 000 objets en compte une vingtaine, et lancer des fils coûte cher, surtout sous Windows. Avec les autres changements du lot 6, l'image passe de 14,3 à 8,0 ms après la fusion sur le PC fixe ; la part de chacun n'est pas mesurée. `rayon` était déjà dans le moteur |

## Ombres ray tracées des feuillages — 2027-01-02

| Sujet | Décision | Raison |
|---|---|---|
| Opacity micromaps | Pas employées | Absentes de wgpu 30 et 31, et réservées à quelques cartes |
| Mesh shaders | Pas employés pour l'instant | Expérimentaux dans wgpu 30, et leurs shaders ne passent que sous Vulkan. Le dessin de la scène est lent par ses lampes et ses ombres, pas par ses triangles ; Maille traite déjà les modèles très denses |
| Précision d'affichage variable (VRS) | Pas employée | Absente de wgpu 30 et 31. Même en calculant un pixel sur quatre partout, elle retirerait au mieux 46 % du temps de la carte sur le parking de la démo, 23 % en course et 20 % en ville (calculé : trois quarts du dessin de la scène, 12,3 ms sur 20,1 au parking, RTX 5070 Ti, 1080p ; en pratique, éviter un pixel sur deux n'a rien rapporté, et 7 % par carreaux de 8 × 8) : une image plus grossière n'est admise que pour 50 % de gain |
| Feuille découpée par sa texture (`AlphaMode::Cut`) | Chaque triangle est partagé en 16 au chargement ; les morceaux pleins font une structure à part, opaque, que seuls les rayons d'ombre voient (masque 8) | Un rayon traversait chaque feuille en perdant une part moyenne de sa lumière, après deux recherches. Il s'arrête maintenant au premier morceau, sur toute carte qui a le ray tracing |
| Gain mesuré (RTX 5070 Ti, 1080p, « haute », trois passages) | Parking : carte graphique 28,0 → 26,3 ms, processeur 7,5 → 6,2 ; lac : 26,6 → 24,6 et 6,5 → 5,0 ; course : rien de changé | Mesuré seul. En plus des feuillages cachés écartés avant l'éclairage, il reste 4 % au parking et 6 % au lac sur la carte, 19 et 23 % sur le processeur |
| Massifs de fleurs plus sombres au parking | Gardés ainsi | L'ombre exacte a les mêmes zones sombres : la part moyenne comptait tout le vide de la planche de textures, et une petite plante ne faisait presque pas d'ombre |
| Surface gardée | Ce qu'un morceau arrondit passe au suivant | Des aiguilles plus fines qu'un morceau donnent la même densité d'ombre. Sur trois arbres de la démo, l'écart à l'ombre exacte (découpe 64 fois plus fine) passe de 2,0 à 0,9 niveau sur 255 |
| Path tracing et ultra | Gardent les triangles du modèle | Ils lisent les sommets touchés, qui doivent être ceux du modèle |
| Au-delà de 60 000 feuilles par modèle, objet à demi effacé ou d'une autre matière | Comme avant | La structure pèserait plus qu'elle ne rapporte ; une feuille effacée laisse passer une part de lumière |

## Liquides et gaz réels (phase 153) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Ordre | Phase faite avant les phases 119 et 121, sur ce qui n'en dépend pas | Les données, les lois et le rendu des liquides tiennent seuls |
| Emplacement | Données et lois dans `se_matter` (pur), simulation dans un crate `se_liquid` | Les lois se testent sans moteur ; la simulation dépend de la physique et des commandes |
| Sources | CoolProp, `chemicals` et `thermo` (MIT), refractiveindex.info (CC0), pbrt-v3 (BSD) et publications citées ; les formules prédictives de `thermo` sont refusées | Une prédiction n'est pas une mesure |
| Forces | `ExternalForce3d`, appliquée par Rapier pendant son pas, plutôt qu'une vitesse corrigée | Corriger la vitesse faussait l'équilibre : Rapier répartit la gravité sur ses sous-pas |
| Volume immergé | Calcul exact par découpe du collider, surface plane | La fraction immergée est un critère ; les vagues qui portent les objets relèvent de la phase 161 |
| Cuve | Couches horizontales triées par densité, qui ne se mélangent pas ; écoulement par tube (Poiseuille puis turbulent) | Rapport des viscosités respecté, sans simulation de fluide (phase 161) |
| Couleur de l'eau | `Water.color` devient facultative ; sans elle, la couleur vient des spectres d'absorption et de diffusion | Une seule valeur donne l'eau bleue en profondeur et claire dans un verre |
| Réfraction et reflet | Tracé dans l'image déjà dessinée, ciel en secours | Marche sans matériel de ray tracing ; ce qui est hors de l'écran n'est pas vu |

Limites connues, à reprendre par la phase indiquée : destruction et corps mous dans l'eau (119) ; ombres et caustiques dans le liquide (121) ; incandescence de la lave et changements d'état (154) ; poussée et pression des gaz (156) ; vagues, mélange et éclaboussures (161). Un objet mouillé prend le frottement « mouillé » même s'il sort de l'huile, et le tube de vidange ignore la tension de surface.

## Fluides simulés (phase 161) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Grandes étendues | Équations de l'eau peu profonde sur une grille de hauteurs, en nombres entiers | Rien ne se perd, même en une heure, et deux machines trouvent le même résultat |
| Eau immobile | Des carreaux de 16 × 16 cases s'endorment et se réveillent par leurs voisins | Un lac calme ne coûte rien |
| Petits volumes | Gouttes à densité constante, 4 000 au plus par source ; elles rejoignent la grille en touchant le sol | Un seau ou un jet se voit mal sur une grille |
| Réseau | Le serveur calcule ; il envoie les carrés d'eau dont l'écart se voit, du plus proche au plus loin. Pour les gouttes, seul le geste part (où, combien, à quelle vitesse) | 16 Ko/s par joueur pendant une crue, 2 Ko/s pour un seau |
| Corps dans l'eau | Un corps prend la place de l'eau dans la grille | La vague d'étrave et le sillage viennent du calcul, sans effet ajouté |
| Sols et seuils | Lois publiées : Manning (frottement), Rehbock (muret), Bingham (boue), Kennedy (vague qui casse) | Chaque loi a son test |
| Érosion | Engelund et Hansen, Meyer-Peter et Müller, seuil de Soulsby, chute de Ferguson et Church, cohésion de Hanson et Simon ; coupée par défaut, réglable jusqu'à 60 fois plus vite | Une digue de sable se vide en 450 s, contre 442 s par la formule de Froehlich ; un débutant ne perd pas sa carte sans l'avoir demandé |
| Terrain creusé | Composant à part (`TerrainWear`), la carte n'est jamais modifiée | `reset` rend le terrain de l'auteur |
| Boue | Densité, viscosité et seuil d'écoulement de la rupture de la digue d'Anhui (Jin et Fread, 1997) | Un cas réel mesuré, trois valeurs cohérentes |
| Lave | À sa température d'éruption, sans seuil ; sa croûte refroidit avec le logarithme de son âge (Hon et al., 1994), pour l'image seulement | Au-dessus de 1 120 °C, une lave basaltique coule comme un liquide simple (Pinkerton et Norton, 1995) |
| Gerbe d'un objet | Au plus 8 L pris à l'étendue, selon la vitesse d'entrée | Réglage choisi pour l'image : pas de loi simple pour toutes les formes |
| Lave et chaleur | Ce qui trempe échange 100 W/(m².K) avec une lave, 1 000 avec un métal fondu ; le rayonnement vient d'une croûte à 1 000 K, compté sur la part de lave que voit chaque face, jusqu'à 30 m (valeurs choisies, pas mesurées) | Une lave se fige contre un objet froid et s'en isole ; du bois touché prend en quelques minutes, derrière un mur rien ne chauffe |
| Courant dans une crue | Deux points se touchent si l'eau va de l'un à l'autre sans sec ni mur, sur 4 096 cases au plus | Deux flaques d'une même étendue ne doivent pas s'électrocuter |
| Filets | Un jet est une file de points reliés, dessinée en tube : chute libre, résistance à l'étirement (Trouton), rupture en gouttes par la tension de surface (Rayleigh, Weber), enroulement d'un filet épais (Ribe) | Un robinet donnait un chapelet de billes ; un vrai filet d'eau ou de miel est continu |
| Liquides épais | Viscosité résolue d'un coup pour toutes les gouttes (gradient conjugué) ; seuil de la boue compté comme une viscosité qui monte quand elle s'arrête | Le miel s'étale à la vitesse de la loi de Huppert, quel que soit le pas de temps |
| Film mince | Dessiné plus large que les gouttes du calcul, à volume égal ; un sol mouillé est assombri (Lekner et Dorf) | Un film d'un demi-millimètre demanderait des centaines de milliers de gouttes |
| Surface des cuves | Somme d'ondes stationnaires amorties par la viscosité, pour l'image seulement ; 35 % de l'élan d'un objet devient des ondes, la pente est limitée à 0,45 (réglages choisis) | Coûte presque rien, et le niveau de la cuve reste exact |
| Miel | Absorption et diffusion choisies pour l'affichage : ambré en filet, doré en pot | Pas de mesure publiée utilisable trouvée ; sans diffusion, un grand pot paraissait rouge sombre |
| Limites des petits volumes | Deux liquides versés ensemble ne se mélangent pas ; les plis du miel qui s'enroule ne restent pas visibles sur le tas ; pas de bulles ni de mousse dans un verre ; un film ne laisse pas de trace humide derrière lui ; en ligne, la couronne de gouttes d'un objet tombé dans une cuve n'est pas vue des joueurs | À reprendre si un jeu en a besoin |
| Écoulement complet des liquides versés | Particules APIC (Jiang et al., 2015) sur une grille décalée creuse, viscosité implicite couplée à surface libre (Batty et Bridson, 2008), pression avec surface au bon endroit dans la cellule, courbure et angle de contact pour la tension | Les gouttes par positions freinaient l'eau et ne donnaient au miel ni ses vraies vitesses ni ses plis. Écrit pour SE d'après les articles, sans code repris |
| Où il tourne | Clients et solo, dès la qualité moyenne ; serveur, tests et qualité basse gardent les gouttes | Le serveur décide seulement où le liquide arrive ; l'image demande le détail. Un fil à part calcule le tick suivant : l'image a un tick de retard, jamais d'attente si le calcul tient dans le tick |
| Finesse | Trois cellules dans le rayon du filet ; au-delà du budget de la qualité (6 000, 16 000 ou 40 000 cellules pour la scène), les cellules grossissent | Le coût reste borné quand la flaque grandit |
| Viscosité et température | Loi d'Arrhenius autour de la mesure, énergie `viscosity_activation` dans la bibliothèque | Une seule valeur par liquide, vérifiable ; assez juste entre 0 et 60 °C |
| Écoulement complet et temps réel | Un versement qui dépasse 70 % du tick six fois de suite passe à des cellules deux fois plus grosses ; un calcul en retard laisse la dernière image du liquide au lieu de retenir le jeu (il coule alors un peu moins vite), six ticks au plus | Mesuré sur Ryzen 7 9800X3D et RTX 5070 Ti : à 1280×720, qualité haute : miel 7 ms par image, eau 9 à 11 ms, miel et eau 8,4 à 9,1 ms (aucune image en retard sur 240). Cinq liquides à la fois : 11,6 à 13,4 ms (2 à 8 images en retard sur 240, avec peu de marge). Miel et eau en ultra : 13,5 à 13,8 ms (2 images en retard sur 240). Les essais du miel seul et de l'eau seule datent d'avant le dernier allègement du dessin |
| Goutte qui retombe sur le liquide | Elle avance pas à pas jusqu'à lui et en prend la vitesse | Lue au point milieu, sa vitesse montait à 11 m/s sans qu'elle bouge, et le calcul se coupait en 12 pas par image au lieu de 2 : l'eau est 4,7 fois plus rapide à calculer, avec les mêmes écarts aux lois |
| Liquide épais (miel, boue, lave) | Pression et tension de surface d'abord, viscosité ensuite, puis une seconde pression | Ajoutée après la viscosité, la tension agitait le bord d'une lave et en faisait sauter des éclats à 0,6 m/s ; coût : environ un quart de calcul en plus pour le miel |
| Image d'un filet transparent | Un seul rayon suivi, dévié deux fois | Un second suivi dans `fs_water` faisait perdre la carte graphique (RTX 5070 Ti, pilote 621.40), même sans aucun filet à l'image |
| Écarts mesurés de l'écoulement complet | Flaque visqueuse : 1 à 4 % de la loi de Huppert ; goutte qui vibre : 2 % ; film sur une pente : 2 % à la surface, 6 % au quart de sa hauteur, davantage contre le sol ; front d'un barrage rompu : 6 à 13 % en avance sur Martin et Moyce ; boue sous son épaisseur limite : 0,1 mm/s au lieu de l'arrêt | Essais `bulk_laws.rs` |
| Limites de l'écoulement complet | Un film plus mince qu'une cellule n'est pas suivi ; la croûte de lave est étalée sur une cellule ; deux versements s'ignorent ; un corps mobile écarte le liquide mais n'en reçoit pas encore la poussée ; angle de contact unique (46°) faute de mesures par matière ; absent du navigateur | À reprendre |
| Limites connues | Une seule hauteur d'eau par case (pas deux étages) ; un seul liquide par étendue ; la lave ne refroidit pas et ne blesse pas les personnages ; les gouttes sont placées au millimètre jusqu'à 10 km du centre du monde, à 8 mm près à 100 km (les étendues, elles, coulent pareil partout) | À reprendre si un jeu en a besoin |

## Liquides à détail variable (phase 185) — 2026-12-25

| Sujet | Décision | Pourquoi |
|---|---|---|
| « 3 ms par image » | Lu comme le temps que les liquides **ajoutent** à l'image du banc. L'image entière et ce que coûte le décor seul sont toujours donnés à côté | Le décor du banc prend à lui seul 5 à 6,7 ms sur le PC fixe : l'image entière ne peut pas passer sous 3 ms, même sans liquide |
| Gros au cœur | Les particules du cœur fusionnent par huit, là où le remplissage est régulier, et se divisent dès qu'elles approchent de la surface, d'un objet ou d'un écoulement brusque ; masse et élan exacts. La grille garde une seule taille de cellule | Aux budgets du jeu (16 000 cellules au plus en haute), le vrai cœur est petit : une grille plus grosse au milieu ferait gagner moins de 20 % et ajouterait des raccords. Partout ailleurs, la fusion rendait les éclaboussures 8 à 10 % trop basses |
| Pression | Gradient conjugué préconditionné par niveaux (McAdams et al., 2010), à partir de 1 000 cellules | 94 tours ramenés à 5 dans une cuve de 36 000 cellules, pour le même résultat |
| Pas de temps | 1/120 s au plus ; 1/60 s pour les liquides épais seulement | À 1/60 s, l'eau perdait de l'énergie et manquait deux lois |
| Finesse | Choisie d'après la taille à l'écran, par crans d'un tiers d'octave ; quand le budget manque, ce qui se voit le moins grossit d'abord | Avant, tout devenait deux fois plus gros d'un coup |
| Nappe, chute, nappe | Au bord d'une marche de plus de 12 cm, près d'un œil, l'eau de la nappe passe par un bec en fente, tombe en volume complet, puis revient à la nappe. En solo, l'eau est vraiment retirée puis rendue ; en ligne, le serveur garde tout dans la nappe et chaque client n'ajoute que l'image de la chute | Une seule quantité d'eau, comptée une fois. Les niveaux en ligne ne dépendent pas du détail affiché |
| Grandes chutes | Une chute dont les cellules seraient plus grosses que les deux tiers de l'épaisseur de la lame reste une nappe | Trop grossière, elle serait plus laide que la nappe ; les grandes rivières sont à la phase 197 |
| Couture entre nappe et chute | La nappe est coupée au bord d'une chute ouverte ; le sol vu sous l'eau s'assombrit par la même loi partout (Lekner et Dorf, 1988), une seule fois quand deux eaux se recouvrent ; un film se voit dès 0,5 mm au lieu de 2 | Un rideau doublait la chute, et le sol changeait de teinte d'un calcul à l'autre |
| Bord d'une chute | Épaisseur de 0,715 fois la hauteur critique (Rouse, 1936) quand l'eau arrive calme | La dernière case de la nappe donnait une lame trop mince, et la chute ne s'ouvrait pas |
| Verser sans réglage | Un liquide nommé, sans jet, tombe en filet droit dont le débit suit la grosseur. Sur un sol sec, un verre ou un liquide épais garde le calcul complet au lieu d'une nappe de cases de 10 cm. Un autre liquide versé là où l'étendue est sèche a sa propre étendue | « Verse du miel sur la table puis inonde la rue » : avant, le miel devenait une nappe grossière et l'eau était refusée |
| Bilan de coût | `banc_ecoulement --check 3` joue chaque scène sans puis avec ses liquides et juge la différence ; la cascade, elle, est jugée sur l'image entière en 1080p | Le décor varie d'un moteur à l'autre et d'un passage à l'autre : seule la différence dit le prix des liquides |
| « Tout calculer » | Les liquides versés y perdent aussi leurs gros grains au cœur | C'est la référence des comparaisons : rien ne doit y être allégé |
| Lame d'une chute | Là où elle est plus mince que deux cellules, sa surface n'est pas lissée ; son épaisseur est lue entre les cellules, elle naît au ras du bord et la nappe avance d'une demi-épaisseur dessus ; l'arête qu'elle touche est dessinée mouillée | Le lissage perçait la lame là où elle s'amincit ; l'épaisseur sautait de 2 mm d'un point à l'autre (0,35 mm maintenant) |
| Copie de l'image | Les liquides qui coulent sans se toucher à l'écran lisent la même copie ; celui qui en recouvre un autre en attend une nouvelle | L'image entière était recopiée pour chacun : 4,6 ms pour vingt flaques sur le PC fixe. Le prix : un liquide n'en reflète un autre que s'il le recouvre à l'écran, comme déjà pour la moitié des paires |
| Fils du calcul | En temps réel, les écoulements ont une réserve à eux (`par_beside`) : quatre fils à partir de seize, aucun en dessous (mesuré en phase 184, à la place de la moitié des cœurs) | Sur les fils communs, un morceau du jeu peut attendre un morceau de l'eau ; au début d'une chute, les ticks montaient à 29 ms de moyenne sur le PC fixe, gain à y remesurer |
| Eau en retard | Au rythme réel, le jeu n'attend jamais le calcul de l'eau. Trois ticks sautés au plus sont rattrapés d'un coup, si un tick d'eau prend moins de 70 % d'un tick de jeu ; sinon les cellules grossissent, dès deux calculs très en retard | Une attente retardait l'image, le tick suivant venait aussitôt et attendait à son tour : 289 images en retard sur 1 620 pour la cascade sur le PC fixe. Le prix : pendant le démarrage d'une chute, l'eau peut couler au ralenti ; `slowed` le mesure |
| Calcul trop long pour un tick | Il avance le jeu d'un nombre entier de pas, choisi pour la meilleure vitesse d'après la durée mesurée d'un pas et les ticks pris (remplis à 85 %) ; seule la peau du dernier tick est construite | Rendu entre deux ticks, il attendait le suivant : à peine trop long, il mettait l'eau à mi-vitesse (50 % de ralenti pendant trois secondes de cascade sur le PC fixe) |
| Filet trop lourd | Ses cellules grossissent jusqu'au rayon du filet (0,8 rayon avant) | À 0,8, l'eau restait à 3,8 mm pendant que ses quatre voisines passaient à 4,8 : dans le conteneur, elle perdait 3 s sur 7, contre 0,3 à 0,4 s maintenant. Il en sort 2 % d'un bac aux parois de 2 mm, contre 10 % avant et 0,1 % au calcul complet : une paroi plus mince qu'une cellule fuit encore un peu à son pied |
| Pas de temps d'une eau en retard | 1/60 s au plus au lieu de 1/120, seulement quand la machine ne suit pas en temps réel ; il redevient court après deux secondes au large | À 1/60 s, l'eau perd un peu d'élan : cela se voit moins qu'une eau au ralenti. Les lois restent vérifiées au pas court |
| Lame d'une chute trop lourde | Ses cellules grossissent jusqu'à 1,2 par épaisseur (1,5 à son ouverture, 2,5 avant) | Une lame plus grossière se voit moins qu'une eau qui tombe au ralenti |
| Zones recopiées | Après le premier tour, seuls les rectangles des liquides qui viennent d'être dessinés sont recopiés | Vingt flaques côte à côte demandaient neuf copies de l'image entière ; le reste de l'image n'a pas changé |
| Chute au ralenti | Quand le calcul prend du retard, la chute ne reçoit que la part d'eau qu'elle peut montrer ; le reste passe tout de suite à l'eau d'en bas, sous la chute, sans rien perdre | Tout s'y entassait : deux fois plus lente, elle portait deux fois plus d'eau, donc deux fois plus de cellules, et ralentissait encore |
| Ciel reflété par un liquide versé | Une goutte ou une flaque renvoie le ciel de tous les côtés : ses nuages sont rangés par direction (512 × 512, `vault/dome.rs`), un trente-deuxième refait à chaque image ; l'air vient de la table de la Voûte. Tout est refait si le soleil, la couverture ou la caméra sautent, et pendant un éclair. Devant un lac ou une mer, la couche du reflet de l'eau sert aussi aux gouttes | Chaque pixel d'eau marchait dans les nuages et dans l'air. Sur le PC fixe, le dessin de vingt flaques passe de 1,08 à 0,58 ms. Un pixel rangé couvre un demi-degré environ : les nuages du ciel simple n'ont rien d'aussi fin. Une image isolée garde le calcul complet |
| Pistes essayées pour les flaques posées, non gardées | La recherche dans l'image garde ses quarante pas un par un, et l'uniforme de chaque flaque est renvoyé à chaque image | Sauter huit pas d'un coup dans le vide raccourcissait le dessin de 16 % en rendu logiciel, sans changer l'image. Sur le PC fixe, en alternance avec l'ancien code, rien : 0,75 et 0,57 ms avant, 0,56 et 0,65 après. Ne pas renvoyer une flaque inchangée ne baisse pas non plus l'envoi au GPU. Un gain en rendu logiciel ne vaut pas mesure |
| Flaque arrêtée d'une image à l'autre | Un liquide versé dont la forme n'a pas changé depuis 0,25 s garde sa couleur. Elle est recalculée une image sur deux si un objet, un personnage ou une fumée bouge, une sur cinq si c'est la caméra, une sur vingt-cinq si rien ne change ; et plus tôt dès que l'œil a tourné de 0,02 radian autour d'un liquide, que la lumière a changé de 1 %, ou après 0,1 s (0,5 s si rien ne change). Entre-temps, chaque point relit la couleur gardée là où il était à l'écran ; un point qui n'y était pas visible est calculé. Seulement avec la TAA, sans MSAA ni écran partagé ni casque. `Renderer3d::keep_still_liquids(false)` rend le calcul complet, pour comparer | Chercher les reflets était presque tout le prix du dessin, et le résultat est le même d'une image à l'autre. Cinq et vingt-cinq, pas quatre ni vingt-quatre : la TAA a huit décalages, et ces tours les parcourent tous. Avec vingt-cinq, l'écart moyen passe à 0,2 niveau sur 255, permis par la marge de qualité du mainteneur (5 % au plus pour 50 % de gain). Écart avec le calcul complet, vingt flaques en 640 × 360 : 0,05 niveau sur 255 en moyenne, 20 au plus, sur des pixels de contour, caméra fixe ou à 20°/s. Sur le PC fixe (RTX 5070 Ti, 1 janvier 2027, 1280 × 720 en haute, trois tours alternés), elles ajoutent 0,70 ms par image au lieu de 1,21, dont la carte graphique de 0,50 à 0,16 ; caméra qui tourne à 20°/s, 1,28 au lieu de 1,41 (deux tours). Un seul liquide qui coule suffit à tout recalculer. Avec le film mince corrigé (ligne suivante), plus d'eau se dessine : 1,04 ms au lieu de 1,72 caméra fixe, 1,62 au lieu de 1,80 en mouvement (un seul tour). Ces moyennes écartent les passages où la carte, peu chargée, a baissé d'elle-même la fréquence de sa mémoire (810 MHz au lieu de 7 001, image à 6,5 ms) : deux des trois tours demandés après le changement. Relever cette fréquence à chaque mesure |
| Points repris d'une flaque arrêtée | Caméra et objets immobiles depuis l'image gardée : un programme court (`fs_kept`) reprend toute la couleur, sans jamais calculer de reflet. Un point de bord découvert par la gigue de la caméra prend la couleur du liquide à moins de deux pixels ; plus loin, il attend l'image complète suivante. Si quelque chose bouge, `fs_water` calcule encore les points découverts | Jusqu'à 276 points par image, dispersés au bord des vingt flaques en 640 × 360, refaisaient toute la recherche de reflets. Écart moyen avec le calcul complet de 0,18 niveau sur 255 au lieu de 0,14, sans clignotement. Dessiner d'abord la reprise, puis le calcul complet dans ses trous, a été essayé et retiré : 0,57 ms au lieu de 0,35 sur le PC fixe (2 janvier 2027). Le programme court seul, même jour, médiane de trois passages : dessin à 0,042 ms au lieu de 0,337 en 1280 × 720 et 0,097 au lieu de 0,601 en 2560 × 1440, caméra fixe ; à 10°/s, 0,204 au lieu de 0,393 et 0,404 au lieu de 0,915. Vingt flaques ajoutent alors 0,51 ms par image au lieu de 1,05 en 1280 × 720, caméra fixe, et 0,84 au lieu de 0,98 en mouvement |
| Envers d'un liquide en volume | Pas dessiné quand la caméra est à plus de 0,2 m de toutes ses boîtes | La peau est fermée et tournée vers l'extérieur : aucun pixel ne change, et la moitié des 130 000 triangles de vingt flaques disparaît |
| Réglages d'une flaque arrêtée | Renvoyés à la carte seulement s'ils ont changé ; l'avance entre deux ticks y est nulle | Une écriture par liquide et par image, pour des octets identiques |
| Couleur d'un liquide selon son épaisseur | Calculée une fois par liquide, refaite quand la bibliothèque de matériaux change (date du dernier changement retenue) | `is_changed`, lu hors d'un système, répond toujours oui : bibliothèque recopiée et spectres refaits à chaque image, dans toute scène avec de l'eau. Trouvé en échantillonnant le fil principal |
| Surveiller une flaque endormie | Chaque tick vérifie seulement que les solides autour n'ont pas bougé (`Physics3d::still_near`, sans rien allouer) ; le reste du calcul est sauté | Le tick de vingt flaques baisse d'environ un tiers dans le conteneur ; elles se réveillent au même tick qu'avant |
| Film plus mince qu'une cellule | La surface dessinée perd sa vitesse vers la paroi à moins de deux cellules d'elle, et le lissage ne l'efface plus contre une paroi | Vue de loin, l'eau posée au fond d'un bac (0,6 mm pour des cellules de 2 à 3 mm) gardait sur la grille la vitesse de sa chute : sa surface était dessinée sous le fond, invisible, et réapparaissait quand la caméra s'approchait. Elle couvre maintenant 44 à 88 % du bac au lieu de 0 à 10 %. Elle paraît alors plus épaisse qu'elle n'est, d'une cellule au plus |
| Calcul du jeu d'une flaque endormie | Une flaque endormie garde sa grille telle quelle, sans en créer une vide à chaque tick. Son composant est prêté au calcul puis remis, au lieu d'être retiré du monde. Les corps du décor ne sont relevés que si une étendue, une cuve ou une nappe peut les porter ou les mouiller | Vingt flaques endormies refaisaient vingt grilles vides par tick, et tous les corps étaient relevés alors qu'un liquide versé ne les lit pas. Sur le PC fixe, le tick ajouté passe de 0,18-0,20 à 0,14-0,15 ms (trois lancements alternés). Même résultat |
| Flaque qui tremble sur place | Elle s'endort quand, pendant une seconde, ni son centre ni son étalement n'avancent de plus de 0,3 mm/s, même si ses particules bougent encore (2,5 cm/s de moyenne au plus) | Un film plus mince que ses cellules ne s'arrête jamais de trembler. Sur vingt flaques au budget moyen, neuf étaient recalculées sans fin. 0,3 mm/s est la vitesse d'un miel qui s'endormait déjà par l'ancienne règle, gardée à côté |
| Verre autour d'un liquide | Éclairé une fois par image au lieu de deux : la composition finale écarte les fragments que les liquides cachent depuis. Refait comme avant quand il se mêle à de la fumée ou à des particules, et en mode de transparence approché | Même image, au pixel près, sur vingt flaques dans des bacs de verre ; 11 % de temps d'image en moins en rendu logiciel. Si la mémoire des fragments déborde, un verre derrière un liquide peut encore se voir par-dessus |
| Flaques côte à côte | Deux liquides sont dessinés dans le même tour dès qu'une droite les sépare à l'écran, à une marge qui suit leur hauteur vue. Les gouttes tombées à côté sont suivies à part, 24 morceaux au plus par maillage | Une flaque ne laisse voir à côté d'elle qu'à peine plus loin qu'elle n'est haute. Avec une marge fixe, vingt flaques demandaient environ neuf tours, chacun avec sa copie et sa passe de dessin ; il n'en faut plus que deux au plus |
| Bec qui change | Seuls les blocs à sa portée relèvent leurs parois | Le bord d'une chute bouge pendant que le ruisseau grossit, et toutes les parois étaient relues ; même mouvement, à la particule près |
| Poche d'eau sans air | Quand la pression n'a pas de solution (une paroi serre une poche fermée), on la recalcule avec une eau très légèrement compressible (1/10 000) | Le calcul divergeait en 300 tours et l'eau partait à 3 × 10⁸ m/s. Les autres cas gardent le calcul d'avant, au bit près |
| Masse sur une heure | Essai à part (`an_hour_of_falls_that_open_and_close_loses_nothing`, un quart d'heure de calcul) : 180 passages entre nappe et chute, 0,0007 % d'écart au pire | Trop long pour la suite habituelle ; à relancer quand `drops/falls.rs` ou `drops/full.rs` change |
| Front de l'eau sur du sec | Le bord dessiné passe entre la dernière case mouillée et la suivante, selon l'épaisseur de l'eau et la forme du front. Avant, il plongeait de 3 cm sous le sol et suivait chaque case | Un film de quelques millimètres avançait en marches d'escalier de 5 cm |
| Lumière à travers un filet | Un filet est une lentille en cylindre : le long de son axe, il ne dévie rien. Il était traité comme une bille | Vu d'un peu haut, il montrait le ciel par morceaux : filet d'eau haché, raies sombres dans le miel, dans le calcul complet aussi |
| Seau posé dans une flaque | Une goutte ne rejoint la nappe que si aucun objet mobile ne la sépare du sol de cette nappe | L'eau d'un seau, plus basse que la flaque autour, passait dans la flaque à travers le fond : le seau se vidait tout seul |
| Vidéo de référence | Pas encore reçue : les lois publiées servent de juge. Elle permettra de régler le grain de la surface, la mousse, la teinte et la vitesse des filets | Les lois donnent le mouvement, pas le goût de l'image |

## Gaz, pression et pneumatique (phase 156) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Loi des gaz | Équation de Peng-Robinson, constantes par gaz dans `gas_state.toml` ; gaz parfait aux faibles pressions par le même calcul | Moins de 2 % d'écart avec CoolProp jusqu'aux pressions d'une bouteille ; un gaz parfait ne se liquéfie pas et se trompe nettement pour le CO₂ ou le butane |
| Volume | Une seule pression, température et composition par volume | Suffit pour une pièce ou une bouteille et coûte presque rien ; pas de couche de gaz au plafond |
| Débits | Barré de Saint-Venant pour un trou, Darcy et Haaland pour un tuyau, bloqués à la vitesse du son | Lois des manuels, sans réglage |
| Vérins | Moteur de glissière de la phase 116 dont la force vient de la pression | Le vérin pousse de vrais corps et se bloque contre ce qui résiste |
| Éclatement | Selon la limite de la matière de la paroi et son épaisseur ; sous une pression extérieure, flambage (Windenburg et Trilling pour un cylindre, un cinquième de Zoelly pour une sphère) | Une cuve mince s'écrase sous le vide bien avant que sa matière ne cède, comme en vrai |
| Explosion de gaz | Vraie combustion dans le volume (oxygène, limites d'inflammabilité, vitesse de flamme), puis la paroi cède | Trop ou trop peu de gaz n'explose pas, comme en vrai |
| Nuage à l'air libre | 5 % de l'énergie part dans l'onde de choc | Valeur courante de la méthode de l'équivalent TNT |
| Onde de choc | Kinney et Graham en champ libre ; derrière un mur, il en reste 30 % (choix de notre part) | Mesures réelles ; suivre l'onde autour de chaque mur demanderait une simulation de fluide |
| Vitres et murs | Une onde longue compte double, une onde plus brève que l'oscillation du mur compte par son impulsion | Diagramme pression-impulsion ; une vitre casse bien plus loin qu'un mur, sans réglage |
| Pneus | Fuite calculée dans l'état de la voiture, pas par un `GasVolume` ; raideur de 80 kN/m par bar, ordre de grandeur d'un pneu de tourisme | Le client prédit la voiture avec le même calcul ; un test compare la fuite à celle de `se_gas` |
| Bouteille dans un feu | Six faces reçoivent les flammes de la phase 154 ; le gaz liquéfié refroidit la partie qu'il mouille, la partie sèche chauffe et perd sa résistance | C'est ainsi qu'éclate une bouteille dans un incendie ; le flux vient du feu de la phase 154, calé sur de petites flammes, donc un grand incendie met plus longtemps qu'en vrai |
| Limites connues | Pas de chaleur de condensation ; l'eau n'entre pas par les trous ; l'aspiration d'un jet est un peu forte en altitude | À reprendre avec les fluides simulés (phase 161) |
| Souffle et joueurs | Une onde de choc pousse les objets et brise les murs, mais ne déplace pas un joueur | Sa marche est prédite chez lui : un recul doit entrer dans l'état partagé, sinon l'image saute. Reporté |
| Coût de `gas_step` | Chaque volume est calculé 24 fois par tick, même isolé | Piste : ne le faire que pour les volumes reliés entre eux |

## Chaleur et feu (phase 154) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Emplacement | Données et lois dans `se_matter`, simulation dans un crate `se_heat` | Même découpage que les liquides |
| Sources | Wood Handbook (USDA), FAA, NIST, FSRI, UCF, BRANZ et publications citées dans `sources.toml` ; une valeur estimée est marquée | Aucun nombre choisi pour l'effet |
| Découpage | 64 cellules par objet en général, 512 au plus, plus une surface calculée par face | Une cellule épaisse ne sait pas quand sa surface s'allume ; la surface donne la bonne durée d'allumage sans grille fine |
| Flamme | 24 à 34 kW/m² reçus par la surface en feu, extinction sous 26 kW/m² dégagés ou sous 14 % d'oxygène | Mesures publiées sur de petites flammes de paroi |
| Propagation | Rayonnement et contact des flammes, puis avance de proche en proche ; aucune probabilité | Le même monde donne le même incendie |
| Vent sur le feu | Vent moyen du lieu (phase 158), un mètre au-dessus de l'objet ; dans une pièce (`RoomAir`), seules les sources locales soufflent | Une flamme à l'abri d'un mur monte droit, un ventilateur la couche même dedans |
| Dessin du feu | Déduit de `Heat` par le client à chaque image avec le rendu de la phase 123, sans rien écrire dans l'ECS ; foyers voisins réunis ; une entité qui porte son propre `SmokeFire` le garde | Rien à régler pour un débutant, rien de plus sur le réseau, et 12 volumes au plus suffisent à un incendie |
| Rupture à chaud | La destruction (phase 119) multiplie la résistance d'un objet par `Heat.strength`, sans modifier le réglage `Breakable.strength` ; les débris gardent la chaleur et le combustible de l'objet | Un acier refroidi retrouve sa tenue, un bois brûlé non, et un mur renforcé par le créateur du jeu reste renforcé |
| Calcul | Seuls les objets chauds, en feu ou chauffés sont calculés ; les échanges entre objets, tous les 4 ticks | 1000 tables froides : 0,01 ms par tick ; 50 en feu : 1,65 ms ; 1000 en feu : 24 ms |
| Réseau | Seul `Heat`, arrondi, part chez les clients, 2 fois par seconde au plus | 10 clients, 6 objets en feu : 2,4 Ko/s par joueur en moyenne, 3,3 au pire |
| Métal chaud | Couleur de la loi de Planck ; 100 cd/m² valent 1 dans l'image (`NITS_PER_UNIT`) | Le moteur n'a pas encore d'unité photométrique ; un acier à 750 °C rougit dans la pénombre et pas en plein soleil |
| Objet consumé | Il disparaît quand il ne laisse que des cendres ; un métal entièrement fondu aussi | Un rideau brûlé ne doit plus arrêter les joueurs |
| Habitants | Un vrai feu donne l'alerte de la phase 163 ; les lieux touchés ne sont détruits qu'à partir de trois objets brûlés | Une chaise brûlée ne détruit pas une maison |
| Annulation | Un composant à retirer déjà parti, ou une entité à supprimer déjà disparue, ne bloque plus l'annulation | Une flamme d'allumage s'éteint seule ; annuler échouait ensuite |

Limites connues : un objet de plusieurs dizaines de mètres est calculé grossièrement ; l'eau ne s'évapore qu'à l'ébullition ; jeter de l'eau sur une huile en feu ne projette rien ; une forme creuse est ramenée à une boîte de même volume et de même surface ; un feu de bois à plus de 25 cm d'un rideau ne l'allume pas toujours, comme en vrai.

## Électricité (phase 155) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Emplacement | Résistivités dans `se_matter`, calcul dans un crate `se_electric` | Même découpage que la chaleur |
| Courant alternatif | Représenté par sa valeur efficace, comme un courant continu | C'est ce que lit un multimètre ; suivre 50 périodes par seconde n'apporterait rien au jeu |
| Calcul | Analyse nodale, factorisation creuse LDLᵀ écrite ici ; chaque circuit séparé est résolu à part, et une coupure ne refait que les colonnes de son quartier, au bit près comme un calcul complet. Un appareil ou un câble stable n'est plus avancé ni mesuré | Aucune dépendance ; une ville au repos ne coûte presque rien |
| Câble à deux fils | Un seul câble porte l'aller et le retour ; `wires: 1` pour un fil simple | Un débutant branche une lampe en un geste, un montage de laboratoire reste possible |
| Chaleur d'un câble | Le métal chauffe d'abord, sa gaine ensuite ; fusion à 160 °C (CEI 60364), feu à 395 °C | Un court-circuit d'une demi-seconde retrouve le facteur 115 de la norme à 12 % près (128) |
| Fusible, disjoncteur | Courbe thermique : ne coupe pas à 1,13 fois son calibre, coupe à 1,45 fois | Un câble trop fin fond avant que sa protection trop grosse ne saute : c'est son contact qui la fait sauter |
| Corps humain | Résistance selon la tension (CEI 60479), dose I²t de Dalziel ; blessure en proportion de la dose mortelle | Le différentiel de 30 mA sauve, comme en vrai |
| Nageur | La tension baisse comme l'inverse de la distance à l'appareil | Mortel tout près, inoffensif à trois mètres |
| Cordon souple | Les brins cassent selon l'allongement (distance entre les bouts ÷ longueur) : 20 % pour un brin de cuivre recuit (EN 13602), le premier à 10 % parce qu'une torsade n'est pas tendue également ; un par pas au plus. L'usure suit Coffin-Manson à l'exposant ½. Réglage à demander (`flexible`) | Lisible et calculé en direct ; les scènes qui donnent une longueur courte pour fixer une résistance ne changent pas |
| Endroit abîmé | 30 cm à la sortie du premier bout, avec les brins restants seulement ; il porte la chaleur du câble, le reste chauffe en proportion | Sur une zone bien plus courte, le cuivre voisin évacuerait la chaleur et rien ne fondrait |
| Aimants | Champ d'un cylindre sur son axe et force B²A/2µ₀, saturation du fer à 1,8 T ; dipôles entre deux aimants | Suffisant à un jeu, sans calcul de champ dans tout l'espace |
| Orages (phase 159) | Au serveur, chaque éclair au sol du ciel vivant frappe pour de vrai, sans réglage à activer ; deux au plus par tick, et rien n'est rattrapé après un saut dans le temps | Un orage courant ne touche un lieu donné que très rarement ; un ciel accéléré 60 fois ne doit pas ravager la carte |
| Averses et feu | La pluie qui mouille un objet est celle de son lieu, lue dans `se_sky` | L'orage qui allume un arbre peut aussi l'éteindre |
| Réseau | Le serveur envoie `Power`, arrondi à quatre chiffres ; les clients ne calculent aucun circuit | Même coupure pour tous |
| Objet branché mais mal placé | Le câble est ignoré, avec une phrase dans `problems` | Rien ne s'arrête pour une erreur de branchement |

Limites connues : pas de condensateur, de bobine ni de décalage de phase ; une clôture sous tension est au même potentiel partout ; un moteur n'a qu'une vitesse par tension ; un cordon tendu ne retient pas l'appareil qui le tire et sa fiche ne sort pas de la prise ; tout cordon souple casse comme du cuivre recuit, quel que soit son métal.

## Vent réel (phase 158) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Transport | Le serveur n'envoie que les réglages, le tick et ce qui arrête le vent (`WindBlocker`) ; chaque client recalcule le même champ | Même rafale pour tous sans débit ; écart mesuré de 0,02 m/s au plus entre deux clients et le serveur |
| Rafales | Turbulence figée transportée par le vent moyen (hypothèse de Taylor), énergie selon la rugosité du sol | Une fonction du lieu et du temps, sans état à synchroniser |
| Abris | Modèle à bilan de masse (Sasaki 1970, Röckle 1990) : sillages, puis correction pour que l'air ne disparaisse nulle part ; calculé sur un fil à part quand le décor ou la direction change | Une vraie simulation de fluide ne tient pas dans 0,5 ms par tick ; un mur baisse le vent de plus de moitié et une rue l'accélère |
| Traînée | `½ ρ C A v²` par axe de la forme de collision, coefficients de Hoerner ; formes quelconques par leur surface vue de chaque côté | 288 N mesurés pour 290 attendus sur 1 m² à 20 m/s |
| Objets posés | Tant que rien ne change et que le frottement suffit, l'objet n'est pas repoussé | Une ville de 3 000 objets laisse dormir la physique |
| Véhicules conduits | Vent moyen du lieu, sans rafales | Le conducteur prédit en avance sur le serveur : une rafale lue à deux instants différents ferait trembler l'image |
| Voiture réaliste (phase 118) | Traînée et appui calculés sur la vitesse de l'air, avec la surface du flanc en plus ; la part « arcade » garde la règle des autres véhicules | Sans vent, ses mesures ne changent pas d'un chiffre ; de travers, les pneus cèdent un peu, comme en vrai |
| Drapeaux, vêtements | Simulés à l'écran par `se_cloth`, avec la force d'une plaque inclinée ; le battement est une onde de travers qui descend le vent | Une surface seule ne bat pas : son sillage n'est pas calculé. L'amplitude est donc approchée, pas prédite |
| Fluides et vent | `se_liquid` ajoute sa force au lieu d'écraser celle des autres | Un bateau reçoit l'eau et le vent |
| Son | Fabriqué par calcul : pression en `U³` (Curle), sifflement à la fréquence de Strouhal | Aucun fichier à fournir, et le son suit la rafale |
| Orages (phase 159) | Chaque averse étale au sol un air froid, fort au bord de la pluie (environ 15 m/s sous 50 mm/h), le plus rapide vers 50 m, nul au-dessus de 1 500 m ; il s'ajoute au vent, freiné par les mêmes abris | Fonction pure du ciel : tous les clients le sentent au même endroit. Sans averse, rien n'est calculé |
| Altitude (phase 159) | Loi logarithmique jusqu'à 300 m, puis passage continu, à 1 000 m, au vent qui pousse les nuages | Un avion dans un nuage avance avec lui |
| Personnages | `F = ½ ρ S v²` avec `S` = 0,75 m² (adulte habillé), retenue par les semelles `G = µ m g` ; au-delà, glissade à `(F − G) / m` ; inclinaison `tan θ = F / (m g)` | Lois vérifiées par formule ; un adulte de 75 kg glisse à 34 m/s, l'ordre de grandeur observé en ouragan |
| Marche contre le vent | Vitesse réduite de la part `F / G` que les semelles emploient déjà, `F` étant comptée en plus du frein de l'air calme (de même pendant un saut) | Simple et continue jusqu'à l'arrêt ; dans le dos, le vent ne fait pas marcher plus vite |
| Joueurs en ligne | Vent moyen, sans rafales ; l'élan donné par le vent voyage dans l'état de marche | Aucune correction mesurée à 62 m/s avec 100 ms de latence. Le client navigateur calcule le même champ ; sans fil à part, la carte des abris avance par morceaux de quelques millisecondes à chaque image. Le temps de ce calcul, après le chargement, les pas peuvent être corrigés |
| Cheveux, jupes, capes | Pièces « souples » du catalogue (`soft`), simulées à l'écran pour les 12 personnages les plus proches, à moins de 30 m et dès 1 m/s | Aucun réglage pour un débutant ; sans vent, l'image et le coût ne changent pas |
| PNJ de navigation | Ils se penchent et tombent, mais gardent leur vitesse de marche | Freiner une foule demanderait de lire le vent pour chaque agent |
| Dépendances | Aucune nouvelle | |

Une « caisse légère » du critère est un carton vide de 1 m et 4,5 kg : à force 11, il est emporté sur plus de 100 m par petits bonds d'environ 15 cm. Une caisse de 8 kg glisse sans presque décoller.

Limites connues : derrière un mur, l'air est calme au lieu de tourbillonner ; un objet mobile n'abrite pas ; la carte des abris s'arrête à 4 km ; un tir instantané ne dévie pas ; les vagues suivent le vent général ; un client n'abrite que derrière le décor qu'il a reçu ; seuls les 12 tissus les plus proches sont simulés à chaque image. Les flammes et la fumée (phase 123) suivent le vent moyen du lieu, sans les rafales, pour qu'une image isolée soit toujours la même. La propagation du feu (phase 154) lira `WindField::mean_at`.

## Navigation à étages (phase 137)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Source des étages | Les colliders fixes (et `NavSurface` pour un décor sans collision) sont lus comme des solides ; aucun maillage de navigation à dessiner | Un débutant pose ses murs et ses dalles, les PNJ suivent |
| Couche du sol | Inchangée ; les étages s'ajoutent tuile par tuile, là où il y a des solides | Une ville sans étage garde ses chemins et ses temps de calcul |
| Tailles d'agent | Un maillage par taille déclarée (`AgentSize`) | Exact et simple à lire ; un seul maillage avec des largeurs par portail serait plus court en mémoire, mais plus lent à chaque recherche |
| Escalier ou ascenseur | Chaque agent compare la durée : 1 m de montée coûte 2,2 m de marche, l'attente dépend du nombre de personnes devant la cabine | La foule se répartit sans règle écrite à la main |
| Portes et cabines | Corps cinématiques dont l'état est dans des composants, pilotés à pas fixe par la navigation | Même résultat à chaque exécution, sauvegarde et réplication gratuites |
| Dépendances | `se_nav` dépend de `se_physics` pour lire `Collider3d` | Une seule description de la forme d'un objet |

## Éditeur testé (phase 146) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Rejouer l'éditeur | Le vrai `EditorUi`, sans fenêtre, avec des évènements de souris et de clavier egui ; les éléments sont trouvés par leur libellé dans l'arbre d'accessibilité (AccessKit, déjà dans egui) | Un parcours vérifie ce que voit et clique une personne, sans dépendance de plus et sans écran en CI |
| Format | Un fichier JSON `.sejourney` par parcours, embarqué dans l'éditeur | Lisible et écrit aussi bien par un humain que par une IA |
| `run_journey` | Projet temporaire, dans un fil à part, un seul à la fois ; l'étape `tool` est réservée aux parcours fournis | L'éditeur ouvert ne bouge pas et un client MCP ne contourne pas ses permissions |
| Bouton « Build » en test | Le jeu copié est un exécutable déjà compilé | Le parcours vérifie l'archive et le dossier produits, pas dix minutes de compilation |
| Scène « enregistrée » | Comparée à l'état de l'historique, pas au nombre de modifications | Tout annuler ramène vraiment à la scène du fichier |
| Composants d'une entité | Ceux que le moteur remplit pendant la partie ne sont pas proposés à l'ajout | Ils n'ont pas de sens hors d'une partie ; MCP et Luau y ont toujours accès |
| 60 images par seconde avec 100 000 objets | Jugé sur le temps médian d'une image entière, GPU compris, en 1920 × 1080 sur le PC fixe (RTX 5070 Ti) | Mesuré le 22 décembre sur `d6110f67` : 3D 6,3 ms à l'arrêt et 15,4 ms en déplaçant un objet, 2D 9,1 ms (objectif 16,6). En 3D, une image sur cent dépasse encore l'objectif : 17 ms à l'arrêt, 22 ms pendant un déplacement |

## Construire vite (phase 145) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Meubles et murs | Calculés par le moteur (`@table`, `@mur`…), sans fichier ; origine au sol, face avant vers +Z | Disponibles dans tout projet dès sa création, sans licence à suivre ni téléchargement |
| Aimant | Actif par défaut : grille de 0,25 m et angles de 15° ; Ctrl l'inverse le temps d'un geste | Une pièce est alignée sans réglage |
| Poser un objet | Rayon contre les triangles des modèles, pas contre leur boîte ; l'objet se pose sur la surface visée (sol, table, mur) | Un livre va sur l'étagère visée, pas sur le dessus du meuble |
| Copies | Numérotées (« chaise 2 ») | Lisible dans la hiérarchie et facile à nommer pour une IA |
| Plusieurs objets réglés ensemble | Seul le champ modifié est recopié | Le reste des réglages de chaque objet est gardé |
| Un geste | Une seule entrée d'historique, même pour 50 objets | Un Ctrl+Z annule ce que la personne vient de faire |
| Validation | Parcours `piece-meublee` : 56 objets posés à la souris en 76 gestes. Le temps humain est estimé par la méthode KLM (temps moyens par geste publiés) : environ 5 minutes | Le parcours est rejoué en CI. C'est une estimation, pas un chronométrage avec une personne |

## Tout Rust (phase 148) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Codec zstd | `structured-zstd` 0.5 (Apache-2.0) à la place de la bibliothèque C, nouvelle dépendance utilisée par un seul crate | Seul des cinq codecs Rust essayés à tenir nos trois usages (dictionnaire réseau, niveau 1 des textures, niveau 19 des archives) à la taille de la bibliothèque C, à 0,3 % près |
| Codecs écartés | `zrip` : s'arrête au niveau 4, messages isolés 9 % plus gros. `zenzstd` : ne relit pas nos trames à dictionnaire telles quelles, version de trois semaines. `zstd-rs` 0.1 : lecture jusqu'à 43 % plus lente. Feature `rust-backend` du paquet `zstd` : préversion, demande encore un compilateur C sous Linux x86-64 | Mesures ci-dessous |
| Branchement | `crates/zstd` reprend le nom et l'API du paquet `zstd`, et le remplace dans tout l'arbre par `[patch.crates-io]` | `zip` demande ce paquet pour les `.sepak` ; une dépendance future ne ramènera pas la bibliothèque C. Changer de codec ne touche qu'un crate |
| Sûreté du décodeur | `structured-zstd` contient du code `unsafe` (SIMD) et n'a pas d'audit connu : la taille décompressée est bornée avant toute allocation, et `survives_damaged_frames` lui donne des trames abîmées à chaque CI ; 10 millions d'essais sous AddressSanitizer le 22 décembre sans erreur, passe à refaire à chaque mise à jour | Un paquet réseau vient de l'extérieur |
| Format | Inchangé : fichiers et paquets déjà écrits restent lisibles, dictionnaire réseau et `PROTOCOL_VERSION` gardés | Testé sur des trames écrites par la bibliothèque C 1.6.0 |
| Chiffrement | **Blocage : `aws-lc-rs` et `ring` restent.** `rustls-rustcrypto` demande lui-même de ne pas l'utiliser en production et se dit incomplet. `graviola` se dit « très nouveau », n'a pas d'audit connu, repose sur de l'assembleur (vérifié formellement) et exige AVX2, ADX et BMI2 : il exclut des PC anciens | La sécurité passe avant la règle « tout en Rust » |
| Deux bibliothèques de chiffrement | Gardées toutes les deux : `renet2_netcode` impose `ring` (par `quinn`) et active `aws-lc-rs` (par `rustls`) | N'en garder qu'une demande de modifier `renet2_netcode` ; `aws-lc-rs` apporte en plus l'échange de clés post-quantique |
| Où reste ce chiffrement | Serveur, éditeur, installeur et client de développement. Le client distribué d'un jeu (sans la feature `mcp`) n'en contient pas | Vérifié par `cargo tree` |
| À réexaminer | Quand un fournisseur Rust pour `rustls` aura été audité, ou à chaque mise à jour majeure de `rustls` | Le blocage tient à la maturité, pas à l'architecture |
| Liste des exceptions | `docs/briques-non-rust.toml`, exacte dans les deux sens et vérifiée par le test `native_deps` de `se_build` | Une brique C n'entre plus sans raison écrite, et la liste ne garde pas de ligne morte |
| Création par MCP | Aucun outil ajouté | La phase ne crée rien dans un jeu |

Mesures du 22 décembre 2026, machine Linux à 4 cœurs, meilleur temps de plusieurs passes. Réseau :
1586 vrais messages capturés sur le serveur. Textures : 3 images du dépôt en RGBA.

| Usage | Taille, C → Rust | Écriture, C → Rust | Lecture, C → Rust |
|---|---|---|---|
| Messages isolés, dictionnaire | 66 840 → 66 837 o | 469 → 332 Mo/s | 1191 → 1029 Mo/s |
| Lots de 10 messages, dictionnaire | 41 378 → 41 509 o | 949 → 804 Mo/s | 1889 → 1962 Mo/s |
| Lots de 100 messages, dictionnaire | 37 144 → 37 144 o | 854 → 1053 Mo/s | 2437 → 2943 Mo/s |
| Textures, niveau 1 | 844 269 → 843 220 o | 804 → 701 Mo/s | 1601 → 1698 Mo/s |
| Scènes JSON, niveau 19 | 32 752 → 32 764 o | 1,6 → 3,4 Mo/s | 3734 → 4599 Mo/s |
| Textures, niveau 19 | 80 252 → 80 190 o | 3,3 → 4,4 Mo/s | 2455 → 2543 Mo/s |

Un message isolé (264 octets en moyenne) coûte 0,2 µs de plus à écrire : sans effet visible sur le
tick. Serveur à 1000 bots : 8,0 Ko/s par joueur avant et après, tick moyen de 64 ms avant et 62 ms
après sur cette machine, trop lente pour tenir les 50 ms avec l'une ou l'autre version.
Textures relues depuis le cache (`banc_chargement`) : 36,1 ms avant, 35,7 ms après. Archive de tous les
assets du dépôt : 24,0 → 24,2 Mo, ouverte en 63 ms dans les deux cas ; celle écrite par la bibliothèque C
donne les mêmes fichiers.

Test à 1000 joueurs sur le PC fixe, optimisé, 5 passes avant et 5 après en alternance : tick moyen 29,1 ms avant, 29,2 ms après ; 8,0 Ko/s par joueur et 20 ticks par seconde dans les deux cas. Ce test compresse peu : il montre que rien n'a ralenti, pas la vitesse du codec. Il échoue avant comme après, car sa limite relative (1,6 fois l'ancien mode de réplication + 5 ms, soit 26 ms) est dépassée : défaut antérieur, à traiter côté réseau.

## Animation qui agit (phase 125)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Où vivent les événements et le déplacement | Dans le `.seclip`, à côté des clés ; un `.glb` exporté les perd et l'outil le dit | Une seule timeline à éditer ; glTF n'a pas de place standard pour eux |
| Instant d'un événement | Instant exact du clip et place exacte du personnage à cet instant, même entre deux ticks | Un coup a la même portée à 10, 20 ou 60 Hz |
| Émotes sur le réseau | Ancrées sur un tick du serveur (`EmoteClock`), plus sur l'horloge de chaque client | Même image au même tick chez tous ; écart mesuré entre deux clients : 0 m |
| Clients | Ils retrouvent seuls les événements dans le clip, pour les sons et les effets ; seul le serveur déplace et blesse | Aucun message réseau de plus, serveur autoritaire |
| Joueur qui frappe | `MoveLock` tant que son clip le déplace : les touches sont lues mais ne le font pas marcher, et il se voit à la place du serveur | Prédire une marche que le serveur refuse le ferait trembler |
| Coup qui blesse | Événement `hit` appliqué au même tick par `se_combat` : portée, ouverture, hauteur, décor fixe entre les deux | Une épée marche sans script ; un autre nom d'événement laisse la règle au jeu |
| Obstacles | Rayons à deux hauteurs et glissement le long du mur (`stop_at_walls`) | Suffisant pour un pas ; le personnage solide de la phase 115 pourra remplacer cette règle, branchée par `RootMotionRule` |
| Pieds du geste « coup d'épée » | Cibles IK calculées à partir de l'avancée du corps | Un pied posé ne glisse pas pendant que le personnage avance |

## Corps crédible (phase 127) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Objet tenu | `Parent` (phase 110) et `BoneSocket` : l'objet reste une entité du monde, placée après l'animation de chaque tick, et à l'affichage d'après la pose de l'image | Un seul système d'attache, et une épée collée à la main à toute cadence |
| « main_droite » | Le côté +X du personnage, qui regarde −Z, quel que soit le nom de l'os | Les modèles du moteur nomment « .D » leur côté gauche ; les renommer casserait les clips existants |
| Épée par défaut | Modèle embarqué dans `se_mcp`, copié dans le projet à la première demande, tenue lame basse | « Donne-lui une épée » marche dans un projet vide |
| Gestes | Ressorts critiques en forme exacte, pas d'intégration par pas | Même geste à 20, 60 ou 144 Hz, sans vibration |
| Poignée | La main libre ouvre ; opposée à la poignée, elle pousse le battant plus près du corps. La main qui tient un objet s'écarte le long du corps. La porte part 0,2 s après le contact | Rien ne traverse la porte |
| Sens des portes battantes | Elles s'éloignent de celui qui ouvre | Il n'a pas à reculer |
| Masses des membres | De Leva 1996 (masse, centre, rayon de giration), corps de 75 kg | Table publiée la plus citée |
| Amplitude des articulations | CDC, complétée par le ministère australien des anciens combattants | Mesures publiques |
| Force des muscles | Harbo 2012 pour l'épaule, le coude, le poignet, la hanche, le genou et la cheville ; tronc, cou, flexion du genou et flexion plantaire **estimés**, signalés dans le code | Pas de mesure libre trouvée pour ces quatre valeurs |
| Relevé | Poses clés en part de la hauteur du bassin, appuis par IK sur le sol réel ; la cheville est bornée et le talon se lève | Vaut pour toutes les tailles et sur des marches |
| Objets attachés en ligne | Ce qui est attaché à une entité répliquée l'est aussi | Un objet donné en cours de partie doit se voir |
| Butées des articulations | Limites du solveur, puis correction exacte à chaque sous-pas (tolérance 0,5°), sans déplacer le centre de masse | Le solveur seul laissait passer jusqu'à 28° au moment d'un choc |
| Membre coincé sous le corps | Quand l'axe d'un membre franchit une surface, il ressort par où il est entré : l'articulation plie d'abord, puis le corps recule | Le solveur partage mal un choc entre une main de 0,5 kg et un corps de 75 kg ; doubler la cadence n'y changeait rien |
| Amortissement de l'air | Aucun | La chute doit suivre la gravité ; le calme vient des muscles et des contacts |
| Au sol | Les muscles se relâchent dès que le corps se calme ; il compte comme immobile après 0,4 s sous 0,08 m/s, 8 s au plus | Pas de bras qui retombe une fois « au sol » |
| Relevé après une chute | Le geste est suivi par le corps physique à vitesse limitée ; l'animation ne reprend que sur les derniers 14 % ; place choisie parmi 50 (10 directions, 5 décalages) ; bloqué, il retombe et essaie ailleurs | Les membres butent sur les marches au lieu de les traverser |
| Bras guidé (main posée) | Le coude tourne autour de l'axe épaule-poignet jusqu'à ce que l'épaule soit dans ses limites, puis le poignet est borné | Même règle anatomique que la chute |
| Clips d'animation | Affichés tels quels, sans correction ; `body_state` signale ce qui dépasse | Un clip appartient à son auteur. La marche du moteur plie la cheville jusqu'à 38° (limite 20°) et le coude dévie de 7° |
| Marche du personnage du moteur | Le pied se pose sur le talon, reste à plat 28 % du cycle, puis roule sur la pointe ; le bassin monte sur la jambe d'appui | À plat pendant tout l'appui, la cheville pliait de 48° pour 20° possibles |
| Personnages de foule | Leurs modèles simplifiés gardent leurs 9 os et leurs anciens clips | Un squelette plus riche coûterait la moitié de calcul en plus par passant |
| Enregistrement commencé pendant une chute | Le corps renaît de ses os, sans son élan, à l'enregistrement comme à la relecture | Les deux partent du même état, donc la partie se rejoue à l'identique |
| Relevé, pied resté sur une autre marche | L'animation reprend sous les pieds réels ; très loin de sa place, il se repose et réessaie une fois | Traîner le pied jusqu'à la place prévue le faisait traverser le nez de la marche |
| Corps posé au sol | Sa pose est tenue tant que rien ne le pousse ni ne lui retire son appui (centre de masse sous 0,3 m/s) | Le frottement réel retient un membre coincé ; le solveur le faisait trembler sans fin |
| Regard d'un PNJ | Les sens posent un `LookAt` marqué `auto` vers ce qui est vu ou entendu, 3 s après la perte, et le retirent au calme | Un seul système de regard, répliqué comme les autres ; un regard donné par un script ou l'IA passe avant |

## Jeu de voiture en quelques phrases (phase 171)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Compréhension de la phrase | Mots-clés français dans le moteur (`Brief::from_text`) ; l'IA précise le reste avec les arguments des outils | Même résultat à chaque fois, sans modèle de langage dans le moteur |
| Modèles, relief et sons | Calculés par `se_race` et écrits en `.glb` et `.wav` ; le nom suit le contenu | Aucun fichier à fournir, aucun droit d'auteur, rien à recharger à la main |
| Circuit livré | Toujours essayé par l'IA avant d'être rendu ; un tracé qu'elle ne termine pas est refusé avec l'endroit du blocage | Un débutant ne reçoit jamais un circuit impossible |
| Difficulté | Adversaires réglés pour finir 15, 8 ou 2 % plus lentement que l'IA d'essai, sur ce circuit et avec cette voiture | « Facile » veut dire la même chose partout |
| Pilotes | Mêmes entrées qu'un clavier, même physique que le joueur | Aucune triche, et l'IA prouve que le jeu est jouable |
| Conduite | Véhicules « arcade » par défaut ; `realiste` (phase 118) quand la phrase ou le réglage le demande | Un débutant tient la route tout de suite ; un amateur de simulation l'obtient en un mot |
| En ligne | Le serveur envoie les réglages et les points ; chaque joueur calcule la route et le décor. Seules les voitures passent par le réseau | Moins de 5 Ko/s par joueur à 8 voitures |
| Places libres | Tenues par l'IA, qui rend le volant à l'arrivée d'un joueur et le reprend à son départ | On joue tout de suite, seul ou à plusieurs |
| Point déplacé dans l'éditeur | Route refaite après 0,35 s sans mouvement, jointe à la modification : une seule annulation | Aucun bouton à connaître |
| Modèle « Jeu de voiture » | Calculé à la création, dans l'éditeur seulement ; l'installeur propose les trois modèles embarqués | Les fichiers font 12 Mo, et l'installeur devrait embarquer une bonne partie du moteur |
| Nuit | La route s'éclaire toute seule (`RaceGame.lit`) : lampadaires avec une vraie lumière, fenêtres allumées. Pas de phares qui éclairent : le moteur n'a pas encore de projecteur | On voit la route sans rien régler |
| Plus de 16 lumières sans Myriade | Les plus importantes vues de la caméra, au lieu des premières de la scène | Une longue rue garde ses lampadaires proches |
| Moto, bateau, avion | Motos et bateaux : voir « Courses de motos et de bateaux ». Avions : pas encore | Une course en l'air demande des portes à franchir, pas une route |

## Rendu solide (phase 120) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Perte du GPU | Tout le rendu est recréé (périphérique, textures, modèles, écrans) à partir de l'ECS et des assets ; aucun état de jeu ne vit sur la carte graphique | Rien à sauvegarder avant la perte, qui arrive sans prévenir |
| Pilote pendant la reprise | Gardé chargé jusqu'à la réouverture, puis relu du disque si elle échoue | Sans shader à compiler, une scène 2D mettait 9,8 s à revenir sur une machine chargée, contre 0,1 s de travail pour le moteur. Sur le PC fixe au repos (24 décembre 2026) : 1,5 s en 2D et 2,0 s en 3D dès le premier lancement, dont 1,4 s pour rouvrir la carte |
| Essai de la reprise | Outil MCP `test_gpu_loss`, qui détruit vraiment le périphérique | Une reprise jamais essayée ne marche pas le jour où elle sert |
| Pipelines | Créés avant la première image continue pour la qualité choisie et pour le dernier palier de la qualité automatique ; toute création passe par `three/pipelines.rs`, qui la compte | Une compilation en pleine partie fige l'image ; le compteur rend l'oubli visible dans un test |
| `renderer.rs` | Découpé en modules d'un même dossier, sans changer le contenu des fonctions | Plusieurs phases peuvent y travailler en même temps |
| Images de référence | Comparaison perceptuelle avec une tolérance, une seule série d'images pour toutes les cartes | Deux cartes arrondissent différemment ; une série par carte serait vite périmée |
| Machine de validation | PC fixe (RTX 5070 Ti) et rendu logiciel (lavapipe) ; portable non exigé | Consigne du mainteneur du 21 décembre 2026 : essais sur le PC fixe seulement |
| Fusion du décor lointain | Sur d'autres fils, 4 carrés à la fois, attendue au bout de 8 images | L'image n'attend plus la fusion ; le résultat arrive au même endroit, un peu plus tard |

## Un seul monde physique, personnage solide, physique de référence (phases 114, 115 et 150) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Moteur physique | `rapier` gardé, sans copie modifiée : ses points d'extension (`PhysicsHooks`, réglages du solveur) ont suffi | Mises à jour gratuites ; une copie modifiée reste permise si un défaut l'exige |
| Décor fixe | Terrain, Relief et ville entrent comme colliders fixes rattachés à une entité (`insert_static`), sans entité par morceau | Des dizaines de milliers de pièces sans alourdir l'ECS |
| Sous-pas | 60 Hz, 4 itérations, quel que soit le tick du jeu | Pile de 10 caisses immobile 60 s, pénétration au repos sous 5 mm |
| Frottement | Modèle `Simplified` de `rapier` | Le modèle `Coulomb` donnait 6 à 14 % de frottement en moins sur une pente |
| Rebond | Vitesse de rebond corrigée de la part de chute que le sous-pas ajoute avant le choc | Sans cela, le rebond dépend de l'instant du choc dans le sous-pas |
| Contacts | Raideur 45 Hz, pas de réutilisation des contacts d'un pas à l'autre, sommeil après 1 s immobile | Un objet posé près de son angle de glissement s'endormait avant de partir |
| Objets attachés | Les membres d'une famille (`Parent`) ne se cognent pas ; détachés, ils sont réveillés | Un coffre fixé sur un camion ne doit pas le pousser |
| Contrôleur de personnage | Maison, sur les requêtes de `rapier`, le même code au serveur, chez le client et dans le navigateur | Prédiction identique au bit près |
| Repère | En 3D, la position d'un personnage est celle de ses pieds | C'est l'origine des modèles, et rien ne bouge quand il s'accroupit |
| Joueurs entre eux | Ils ne se bloquent pas | Le client ne connaît les autres qu'avec retard : les bloquer ferait trembler |
| Monde sans sol | La hauteur de départ sert de sol | Les scènes d'exemple sans collision restent jouables |
| Plateformes | Le personnage est posé là où la plateforme sera après le pas de physique ; à l'écran, elle est montrée là où le joueur est prédit | Écart sous les pieds ramené de 25 mm à 1 mm à 0,5 m/s |
| Entrées perdues | Chaque paquet porte toutes les entrées non confirmées (3 octets chacune) | Une rafale de paquets perdus ne coûte aucune correction |
| Coupure en l'air | Après 0,5 s de silence, le serveur termine la chute ; si le joueur revient dans les 1,5 s, il reprend où il en était | Ni joueur suspendu, ni correction au retour |
| Obstacle au repos | Sa pose exacte est envoyée une fois, en plus des instantanés arrondis à 8 mm | Un mur décalé de 8 mm suffit à créer une correction |
| Protocole | `PROTOCOL_VERSION` 18 | État de marche dans l'instantané, réglages du personnage dans `welcome` |
| Terrain dans le navigateur | Les fichiers de terrain n'y sont pas chargés : la hauteur du serveur sert de sol | À lever quand Toile saura charger les terrains |

## Articulations, formes et contacts (phase 116) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Articulations | Une liste dans un composant (`Joints3d`, `Joints2d`) de l'un des deux objets ; `to` absent = le monde | État dans l'ECS, lisible en JSON, sauvé et répliqué comme le reste |
| Valeurs par défaut | Ce qui n'est pas donné (second point, longueur, raideur) est rempli au premier tick d'après la position des objets | Un débutant relie deux objets là où il les a posés |
| Unités | Degrés, mètres, newtons, newtons-mètres | Celles du reste des fichiers |
| Points et axes des outils | Donnés dans le monde (`at`, `to_at`, `axis`), convertis dans le repère de l'objet | Personne ne calcule un point local de tête |
| Précision | Corps articulés seulement : 12 pas internes et 7 passages de solveur en plus | Un pont de 39 planches s'étirait de 7 mm par corde et rebondissait sans fin ; 0,3 mm maintenant |
| Treuil | Câble enroulé à chaque sous-pas, avec une fermeté de 30 Hz | Tout à fait raide, il lançait la charge en l'air. Il cède de 5 mm sous 400 kg |
| Sommeil | Un corps articulé ne s'endort que presque immobile (0,01) | Un pendule ou un ressort restait figé à un bout de sa course |
| Objets reliés | Ils se cognent s'ils sont liés par une corde ou un ressort, pas s'ils partagent un gond | Une porte ne doit pas buter sur son propre cadre ; une charge doit heurter son crochet |
| Matières | Avec `RealMaterial` des deux côtés, frottement et rebond du couple ; un réglage fait à la main sur le collider l'emporte | Juste par défaut, libre pour le jeu |
| Frottement | Passage progressif du frottement statique au frottement dynamique (courbe de Stribeck, 0,02 m/s) | Un seuil net faisait glisser le caoutchouc ou coller la glace |
| Triangles | Forme `mesh` réservée au décor, arrêtée des deux côtés ; un objet creux qui tombe est découpé en morceaux convexes | Une surface n'a ni masse ni intérieur |
| Détection continue | Tous les corps contre le décor ; contre les objets mobiles, seulement ceux qui traversent leur propre épaisseur en un sous-pas | `rapier` ignore les chocs entre deux corps ainsi surveillés : les surveiller tous laissait passer les balles à travers un mur mobile |

Limites connues : deux projectiles rapides ne se voient pas entre eux ; pendant qu'un treuil tourne, la force lue est plus faible que la vraie (elle est exacte à l'arrêt) ; un capteur et une `Zone` sur la même entité enverraient `on_enter` deux fois, il faut choisir l'un des deux ; dans une forme composée, une échelle différente selon les axes n'est exacte que pour les morceaux alignés sur ces axes.

## Tick sur plusieurs cœurs (phase 112) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Systèmes en parallèle | Exécuteur parallèle de `bevy_ecs` (feature `multi_threaded`, hors navigateur), encadré par deux passes à nous (`crates/core/src/ordering.rs`) | Seul, il laisse libre l'ordre de deux systèmes en conflit. Nos passes en fixent un pour chaque paire : celui des ajouts |
| Ordre des étapes | Toujours celui des appels à `add_fixed_systems`, sauf contrainte explicite | C'était la règle écrite, mais le tri de `bevy_ecs` pouvait ranger autrement deux étapes sans lien |
| Commandes | Appliquées avant que commence tout système ajouté après celui qui les émet ; deux systèmes à commandes ne tournent jamais ensemble | Les numéros d'entités créées seraient sinon distribués au fil le plus rapide |
| Quand paralléliser | Automatique, décidé tous les 100 ticks sur le temps mesuré : gain attendu de plus de 0,25 ms par tick | Lancer des tâches coûte des dizaines de microsecondes. L'horloge ne choisit que la vitesse, jamais le résultat |
| Systèmes exclusifs | Restent seuls ; les plus lourds se découpent à l'intérieur (`se_core::par_*`) | La plupart lisent et écrivent tout le monde ; le vrai travail est dans leurs boucles |
| Foule | Une ligne par agent, chaque passe n'écrit que dans sa ligne ; budget de chemins, flow fields, ascenseurs et échelles décidés entre deux passes, dans l'ordre des `EntityId` | Même empreinte que la version d'avant, avec 1, 3 ou 4 fils |
| Objets immobiles | Marque de changement commune par table (`summary_tick`) sur `Transform` et `Transform3d` | Un million d'objets immobiles : 1,1 ms avant, 0,03 ms après |
| Panique sur un autre fil | Rapportée au moteur par l'exécuteur, système désactivé comme en phase 111 ; deux paniques au même tick : la seconde est vue au tick suivant | Un autre fil n'a pas accès au moteur qui l'emploie |
| Dépendances | `indexmap` et `bevy_platform` citées directement par `se_core` | Types de l'interface des passes ; déjà apportées par `bevy_ecs` |
| Mesure du critère | PC fixe (8 cœurs, 16 fils), 1 million d'objets : 1,20 ms par tick sur 1 fil, 0,55 ms sur 8, 0,48 ms en automatique, même empreinte | Le critère demandait 2 fois plus vite sur 8 cœurs |

## Physique sur plusieurs cœurs (phase 117) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Calcul parallèle | Feature `parallel` de `rapier2d` et `rapier3d`, hors navigateur | Son découpage ne dépend que de la scène : 1, 2, 3 ou 4 fils donnent le même état au bit près, contacts et articulations compris (`tests/multicoeur.rs`) |
| Nombre de fils | Automatique : un seul sous 400 corps éveillés, puis un par tranche de 200, arrondi à la puissance de deux, dans la limite de la machine | Mesuré sur un processeur de 8 cœurs et 16 fils : 1 600 corps vont aussi vite sur 8 fils que sur 16, 5 000 y gagnent encore 8 % |
| Réserve de fils | Partagée par tous les mondes physiques du programme | Plusieurs mondes ne doivent pas multiplier les fils |
| Budget | Compté en corps éveillés, jamais en millisecondes | Une décision prise à l'horloge changerait d'une machine à l'autre : une partie ne se rejouerait plus à l'identique |
| Budget dépassé | Deux tiers des sous-pas, puis un tiers au double du seuil (10 000 corps par défaut) ; un ragdoll garde la cadence de ses muscles | Les sous-pas portent tout le coût ; réduire les itérations du solveur n'en touche qu'un tiers |
| Contacts au-delà du budget | Leur fermeté baisse avec le nombre de sous-pas (45 Hz à 60 sous-pas par seconde, 15 Hz à 20) | Trop fermes pour le rythme, ils faisaient trembler les piles : elles ne s'endormaient jamais et la scène restait bloquée au-dessus de son budget |
| Boîte contre boîte | Calcul du moteur (`boxes.rs`), branché sur `rapier3d` par son aiguilleur ; `parry3d` garde les autres formes | Le cas le plus courant, plus de deux fois plus rapide ; mêmes points, mêmes numéros et même ordre que `parry3d`, vérifié sur 60 000 paires |
| Copie de Rapier | `vendor/rapier` remplace `rapier2d` et `rapier3d-f64` 0.36.1 de crates.io ; trois parcours corrigés, listés dans son `LISEZ-MOI.md`, et aucune règle de simulation touchée | Trois opérations relisaient tout le monde à chaque pas : le coût d'un objet qui tombe grandissait avec le nombre d'objets endormis. Rien ne permettait de l'éviter de l'extérieur. Même état au bit près qu'avec l'original, hors contacts 3D (phase 113) ; Rapier reste sous licence Apache 2.0, compatible avec la nôtre |
| Réutilisation des contacts | Toujours coupée | Plus rapide, mais les piles glissent (phase 150) : juste d'abord |
| Mesure du critère | PC fixe (8 cœurs, 16 fils), 20 000 corps dont 5 000 actifs : 9,33 ms par tick en médiane, 95 % des ticks sous 9,94 ms, 39,2 ms sur un seul fil, même empreinte de 1 à 16 fils | Le critère demandait moins de 10 ms ; la marge est mince, à remesurer avec le calcul en 64 bits de la phase 113 |

## Sens des PNJ (phase 138)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Niveau d'un bruit | En décibels à 1 m, moins 6 dB à chaque doublement de la distance (loi de l'inverse du carré) | Loi physique, et des valeurs que l'on trouve partout : pas 50, voix 60, cri 85, tir 140 |
| Murs et sons | Un mur retire 30 dB ; le son peut aussi faire le tour par le chemin le plus court du navmesh, et le plus fort des deux est entendu | Une porte ouverte change ce qu'on entend, sans simuler l'onde ; règle remplacée par le calcul de la phase 129, le navmesh ne sert plus que si les murs ne sont pas des boîtes |
| Source des bruits | Journal `se_command::Noises`, rempli par les pas, les chocs, les tirs, les émetteurs et `audio.play` ; consommé au tick suivant | Un seul endroit pour tous les systèmes, sans dépendance du son vers l'IA ; rejoué à l'identique (phase 111) |
| Pas | Ceux de l'animation s'il y en a (événement `pas`, `step` ou `footstep` du clip), sinon déduits de la distance parcourue ; niveau selon la vitesse | Un personnage sans animation s'entend aussi, un personnage animé s'entend quand son pied touche le sol |
| Vue | Portée, angle, et trois rayons (tête, torse, jambes) vers tout collider solide ; la certitude monte plus lentement de loin ou à demi caché | Une tête qui dépasse se remarque, mais pas tout de suite ; une porte fermée cache |
| Mémoire | Dans le composant `Perception` : huit souvenirs, endroits déjà fouillés, patience | État dans l'ECS : sauvegardé, rejoué, lisible par MCP |
| Recherche | Dernier endroit perçu, puis cachettes proches que le garde ne voit pas de là où il est | Il fouille derrière les murs au lieu de tourner au hasard |
| Bruits entre gardes | Un garde n'écoute que ce que `detects` désigne et les bruits sans auteur | Deux gardes ne s'alertent pas l'un l'autre avec leurs pas |
| Relié depuis | Terrain et colliders composés (114) : une colline cache le joueur sans réglage, car tout partage le même monde physique ; mémoire durable (163) | Vérifié par un test |
| Reste à relier | Propagation du son (129, dans sa propre phase), regard vers ce qui est perçu (127) | Phases non finies ; rien à changer dans les scènes quand elles arriveront |

## Vies de PNJ reliées (phase 163)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Un seul système | Le module `lives` ne remplace ni les cerveaux ni les dialogues : il leur donne des variables (`night`, `rain`, `danger`, `grief`…) et des lieux (`@house`, `@work`, `@friend`, `@leisure`, `@safe`, `@shelter`) | Un arbre, une utilité, un GOAP ou une mini IA Instinct peut jouer un habitant sans code nouveau |
| Vérité et souvenirs | Un fait est écrit une seule fois, dans la chronique `Town` ; chaque habitant retient seulement qu'il le connaît, d'où il le tient, s'il sait qui l'a fait et avec quelle certitude | Un fait raconté dix fois reste exact ; la mémoire de 1000 PNJ reste petite |
| Rumeurs | Un fait passe de bouche en bouche entre habitants proches et éveillés, plus vite entre parents et amis, et perd 10 % de certitude à chaque fois ; on ne le répète plus sous 30 % | La rumeur s'éteint d'elle-même, sans jamais inventer |
| Qui parle | Le coupable ne raconte pas son crime et personne ne le raconte devant lui ; un témoin va prévenir la victime qui ignore le voleur | Comportement attendu, et la victime finit par savoir |
| Dialogue | Un sujet « souvenir » a été ajouté à l'entraînement de la mini IA ; si sa réplique ne contient pas le fait exact, la phrase juste, construite par le moteur, la remplace | Le modèle choisit le ton, jamais les faits ; tout reste local |
| Modèle `base` inchangé | Un modèle réentraîné avec les souvenirs note mieux (0,84 contre 0,73 au départ ; 0,89 contre 0,86 une fois affiné sur le forgeron), mais sa note ne monte plus à la troisième itération d'affinage : il ne passe pas le test de la phase 67 et n'est pas livré | On ne relâche pas un critère pour faire passer un modèle ; les faits sont exacts sans lui |
| Mesure | 1000 habitants en optimisé, conteneur à 4 cœurs, deux passes de 29 000 ticks : 1,3 à 1,8 ms par tick en moyenne (3 ms pendant un incendie), 99 ticks sur 100 sous 3,7 ms. Seconde passe : aucun tick au-dessus de 5 ms, le pire à 3,7 ms ; première : 3 ticks entre 5,1 et 5,3 ms, à d'autres moments, donc dus à la machine. Les deux premiers ticks après un chargement (murs relus, régions du navmesh) prennent 4 à 32 ms et ne sont pas comptés | Critère de 5 ms par tick |
| Mesure avec les corps solides | Depuis la phase 139, les habitants s'évitent et ne se traversent plus, ce qui coûte plus cher. Conteneur à 4 cœurs, même séance, deux passes de 10 500 ticks par version : 3,3 ms par tick en moyenne au lieu de 3,9, et 4 % des ticks au-dessus de 5 ms au lieu de 13 %. Le gain vient des sens calculés sur plusieurs cœurs et de copies supprimées ; la journée est identique (mêmes activités aux mêmes heures). Les ticks restants au-dessus de 5 ms viennent surtout des recherches de chemin et de l'évitement aux heures de pointe : à remesurer sur le PC fixe. |
| Départs simultanés | Un long trajet prend plus de place dans le budget de chemins du tick (une unité, plus une par 60 m) | Toute une ville qui part travailler étale ses recherches de chemin ; les petits trajets ne changent pas |
| Sans modèle | Un PNJ sans modèle de dialogue raconte quand même ses souvenirs avec ces phrases | Un projet débutant marche sans rien entraîner |
| Incendie | `raise_alert` et `clear_alert`, appelés par le jeu, par Luau, par MCP ou par un vrai feu (phase 154) ; les lieux touchés brûlent, puis sont détruits jusqu'à `lives.repair` | Branché sur le feu simulé (phase 154), qui appelle ces deux fonctions |
| Relogement | D'abord là où un parent a déjà un lit, puis le logement libre le plus proche qui accueille toute la famille ; sinon le refuge | Les familles restent ensemble |
| Calcul au loin | Un habitant est mis à jour une fois par seconde près d'un joueur, toutes les cinq secondes au loin, et jamais tous au même tick ; au-delà de la distance de gel de la navigation, il avance tout droit | Le temps écoulé est rattrapé d'un coup : la vie est la même, le calcul non |
| Liens dans les scènes | Un composant déclare les entités qu'il cite (`ComponentRegistry::link_entities`) ; la scène et l'instantané du serveur écrivent ces liens avec des `id` propres au fichier, comme `Parent` | Les identifiants changent au chargement : sans cela, chacun se réveillait dans la maison d'un autre |
| Joueur après un redémarrage | Reconnu à son nom | Il n'est pas dans l'instantané et revient avec un autre numéro |
| Dépendance | `se_gameplay` dépend de `se_brain` et de `se_physics` | Les souvenirs alimentent les dialogues et la ville a des murs ; aucune dépendance externe de plus |
| Limites connues | Le découpage d'une carte en tuiles (`WorldId`) ne garde pas encore ces liens ; une ville vivante se met dans une scène entière | Hors du sujet de la phase, à traiter avec le monde ouvert |

## Jeux sur téléphone (phase 147, Android)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Fabrication de l'APK | Écrite par nous, en Rust : manifeste et ressources binaires, archive alignée, signature v2 | Aucun Java, Gradle ni Android Studio à installer : le bouton marche sur un PC de débutant |
| Compilation du runtime | Avec le NDK, une fois par version du moteur ; l'installeur livre le résultat | Le créateur d'un jeu n'a pas à compiler |
| Application | `NativeActivity`, sans code Java | Une seule bibliothèque, en Rust |
| Système minimal | Android 9 (API 28), processeur `arm64-v8a` ; `x86_64` pour l'émulateur | Vulkan courant et signature v2 suffisante ; les téléphones 32 bits sont trop faibles pour le moteur |
| Pages mémoire | Bibliothèque alignée sur 16 Ko | Demandé par Android 15 et Google Play |
| Signature | ECDSA P-256 (`ring`, certificat `rcgen`), une clé par application, créée au premier build dans les données de l'utilisateur, hors du projet | Une clé dans le projet finirait publiée ; sans la même clé, un téléphone refuse la mise à jour. Le bilan du build dit où elle est et d'en garder une copie |
| Commandes tactiles | Elles produisent des touches, boutons ou axes déjà connus | Aucun script à changer ; un jeu jouable à la manette l'est au doigt |
| Qualité | Sur un téléphone, le préréglage de la scène devient « bas » et le jeu est limité à 60 images par seconde ; les effets réglés un à un par le créateur restent | Un préréglage choisi pour un PC ne tient pas sur un téléphone, et 120 images par seconde vident la batterie |
| Première image 3D | Sur un téléphone, moteur 3D créé et première image dessinée hors écran sur un autre fil, avec une barre d'attente ; la partie commence ensuite | Compiler les shaders prend plusieurs secondes, et Android ferme un jeu qui ne lit pas ses événements pendant 5 secondes |
| Shaders d'un jeu 3D sur téléphone (2026-12-26) | Seulement ceux que montre la scène avant la partie, comme sur PC, et deux compilations à la fois au plus ; pendant la partie, une à côté du jeu. Remplace « au téléphone, tout est compilé d'abord » | Galaxy S22 : les 163 pipelines sur tous les cœurs montaient à 2,8 Go, et le pilote fermait Circuit et Arène après une minute. Même chargement en rendu logiciel sur PC, 4 cœurs : 58,9 → 13,3 s et 3 655 → 1 116 Mo. Vérifié ensuite sur le S22 : 21 et 26 s, 1,0 et 1,2 Go, plus de plantage. Contrepartie : une matière jamais montrée apparaît quand son shader est prêt |
| Shaders gardés d'un lancement à l'autre | Cache de pipelines de `wgpu`, dans le dossier privé de l'application, avec son empreinte et la version du moteur. Effacé avant de servir, réécrit une fois la partie ouverte. L'appel `unsafe` reste dans `se_android` | Le pilote d'un téléphone ne les garde pas : le deuxième lancement de Circuit durait autant que le premier. Mesuré sur le S22 : première image en 20,3 s, puis 0,9 et 1,0 s ; fichier de 1,2 Mo ; pic de mémoire de 1 022 puis 677 Mo. Un cache qui ferait planter le pilote ne sert qu'une fois |
| Clavier d'un téléphone couché (2026-12-28) | Un champ de texte d'Android (`EditText`), invisible, créé par JNI dans l'activité native. Il demande un clavier réduit ; son texte et celui du champ du jeu sont tenus identiques, et le jeu montre la ligne au-dessus du clavier s'il couvre le champ | Une activité native n'a pas de champ : Android ouvre alors sa page de saisie en paysage, qui cache tout, et n'envoie que des touches, donc ni mots proposés, ni écriture japonaise. Un clavier dessiné par le moteur n'aurait servi qu'aux codes et aurait perdu la langue du joueur ; une activité à nous demanderait du code Java dans l'APK |
| Boutons tactiles et affichage du jeu (2026-12-28) | Les boutons lisent ce que le jeu affiche vraiment (textes, panneaux) et se décalent à la place libre la plus proche, du même côté de l'écran. Un texte de passage ne compte pas, un décor de plus du tiers de l'écran non plus ; un bouton placé par le joueur ne bouge jamais. Le nom vient de la traduction `action.<nom>`, sinon d'une liste du moteur en français et en anglais | Changer seulement la place par défaut n'aurait réglé que le jeu de course : chaque jeu a son affichage, et chaque téléphone ses proportions. Un nom plutôt qu'une icône : le moteur n'a pas de dessin pour les actions propres à un jeu |
| Barres du système | Cachées au lancement, revues par un glissement (`WindowInsetsController`, ou l'ancien réglage avant Android 11) | Les boutons prenaient une bande de l'écran sur le Galaxy S22 |
| Finesse de la 3D sur téléphone (2026-12-26) | Calculée sur 720 lignes au plus, puis agrandie ; l'interface garde tous les pixels. La qualité automatique (phase 94) est active et vise 25 ms : elle baisse par paliers, jusqu'à 45 % de l'écran, et remonte quand il y a de la marge. `render_scale` et `budget` de la scène, puis les réglages du joueur, gardent le dernier mot | Un Galaxy S22 calculait 2340 × 1080 pixels, soit 2,2 fois plus, et ralentissait en chauffant (Circuit : 46 → 39 images par seconde en 3 minutes). Viser 40 images par seconde laisse de la marge au-dessus des 30 demandées. Vérifié sur le S22, 3 minutes par jeu : Circuit 42 → 58 images par seconde (GPU 13 ms), Arène 53 → 58, sans baisse en fin de partie |
| Compteur d'images | En bas au centre ; le journal du téléphone reçoit toutes les 10 s le coût de la 3D par étape | En haut, il cachait le bouton Pause de la Coupe Cévenne et le score de Pong. Sans ce détail, on ne sait pas quoi alléger |
| Mise en arrière-plan | Surface de rendu et carte son rendues, partie figée, réglages sauvés | Android ferme sans prévenir une application en arrière-plan |
| Jeux en ligne | La partie en ligne prend la fenêtre et la boucle du jeu en solo, au lieu de relancer l'exécutable ; adresse `127.0.0.1` refusée au build si le jeu n'a pas de mode solo | Un téléphone n'a qu'une fenêtre et ne relance pas un programme ; sur un téléphone, `127.0.0.1` est le téléphone |
| Partie en ligne en arrière-plan | Rien n'est envoyé ; au retour, le client reprend sa session si le serveur a libéré la place | Android gèle l'application ; le serveur protège déjà les joueurs partis |
| Essais | Émulateur sur les machines de GitHub | Ni les conteneurs ni le runner interne n'ont le kit Android |
| Changement de réglage du téléphone | Le jeu déclare qu'il gère toutes les configurations, y compris les couleurs et polices du système | Sinon Android recrée l'activité et la partie repart de zéro |
| Activité détruite par Android | État lu par JNI (`Activity.isDestroyed`, crate `jni`, déjà tiré par `android-activity`) quand le jeu est en arrière-plan ; le jeu se termine alors | winit ne transmet pas cet événement, et Android déclare bloqué un jeu qui ne se termine pas |
| Pilote graphique de l'émulateur | `lavapipe` ; avec `swiftshader_indirect`, la 3D sort noire | Défaut du pilote de l'émulateur : la même scène est juste avec SwiftShader sur un PC. Les images par seconde de l'émulateur ne disent rien d'un téléphone |
| Limites connues | Manettes Bluetooth non lues (`gilrs` ne connaît pas Android) ; bande noire à côté de la caméra sur certains écrans | À voir avec un téléphone réel |
| Google Play | Un `.apk` seulement ; le format `.aab` exigé par la boutique reste à faire | Le premier but est de jouer sur son téléphone |
| Messages d'Android | Après une image de plus de 250 ms, pause d'un dixième de sa durée, prolongée par chaque message, trois fois au plus | Android n'envoie souvent un message qu'une fois le précédent lu ; une douzaine d'images de 500 ms dépasse son délai de 5 s |
| Fermeture d'un jeu | Les fils qui lisent des modèles ne sont pas attendus ; sur téléphone, rien n'est attendu une fois la partie sauvegardée et le serveur prévenu | Le processus s'arrête juste après : le système reprend tout, alors qu'attendre la carte graphique ou un modèle fait déclarer le jeu bloqué |
| Reste à faire | 30 images par seconde sur un téléphone réel ; iOS (Mac et compte développeur Apple) | Matériel et compte absents |

## Doigts et gyroscope (phase 132)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Visée au doigt | Zone de visée au lieu d'un manche : la vue suit le doigt, 140° par hauteur d'écran | Un manche donne une vitesse, le doigt donne un angle : on vise juste du premier coup |
| Gestes | Des liaisons comme les autres (`Touch:SwipeLeft`, `Touch:PinchIn`…), hors des commandes affichées | Un jeu lit une action, sans savoir d'où elle vient |
| Gyroscope | Rotation autour de la verticale réelle, donnée par la pesanteur, et non autour d'un axe du téléphone ; tremblement de la main atténué sans retard | Tourner à droite vise à droite, téléphone droit ou penché. Méthode publiée par Jibb Smart, réécrite |
| Gyroscope au départ | Coupé, sauf si le jeu choisit `on` ou `touching` ; le joueur a le dernier mot | Une vue qui bouge seule surprend ; `touching` permet de se recaler en levant le doigt |
| Réglages du joueur | Taille, opacité, gaucher, vitesses, place des boutons, gardés dans `touch_user.toml` à côté de ses touches | Un téléphone et une main ne se ressemblent pas |
| Commandes affichées | Seulement celles qui servent dans le contexte en cours | Un bouton de tir n'a rien à faire dans un menu |
| Lecture du capteur | `ASensorManager` par `ndk-sys` (déjà tiré par `android-activity`), dans `crates/android`, sur son propre fil ; capteur éteint quand il ne sert pas | winit ne le donne pas ; 200 mesures par seconde sans dépendre de l'image, et sans vider la batterie |
| Essai par une IA | `touch_play` pose des doigts sur la disposition du jeu, sans téléphone | Même code que l'écran tactile : ce que l'IA vérifie est ce que le joueur aura |
| Parties en ligne | Mêmes manches et boutons, qui enfoncent les touches du client en ligne ; boutons choisis d'après ce que le joueur peut faire (porte, objet, véhicule, boutique) ; `touch_online.toml` pour les remplacer | Le jeu en ligne a ses propres touches, `touch.toml` parle de celles du jeu en solo |
| Manette en ligne | Elle enfonce les mêmes touches que le clavier et les doigts, choisies selon la situation (`net_pad`) ; les gâchettes accélèrent et freinent au volant | Un seul chemin d'entrée : un geste ajouté au doigt doit exister à la manette, un test le vérifie |
| Limites connues | Le gyroscope d'une manette n'est pas lu (`gilrs` ne le donne pas) ; gyroscope pas encore essayé sur un téléphone réel. Dans l'émulateur, à 4 images par seconde, la vue tourne de 45,6° pour 45,6° mesurés par le capteur ; les 35° lus d'abord venaient de l'essai (téléphone couché d'un coup, doigt compté en retard) et des trous de plus de 0,1 s, alors jetés | Phase 147 pour le jeu en ligne et le téléphone réel |

## Foules naturelles (phase 139)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Évitement | Évitement réciproque ORCA (van den Berg, Guy, Lin, Manocha, 2011), réécrit en Rust d'après l'article, sur les 12 voisins les plus proches à moins de 3,5 m, 2 s d'avance | Chacun fait la moitié de l'effort : pas d'hésitation face à face, résultat déterministe, calcul réparti sur les cœurs |
| Choix d'une file | Une carte du sens de marche par case de 1 m ; chaque PNJ compare sept files devant lui sur 9 m et tient sa droite | L'évitement seul créait un embouteillage de 390 personnes entre deux foules de 500 ; avec les files, 3 au plus s'arrêtent un instant |
| Aucun chevauchement | Quatre passes d'écartement après le déplacement, corps de 25 cm de rayon | Quand la foule est trop dense, aucune vitesse sûre n'existe : la règle dure reste vraie |
| Actif par défaut | Tous les PNJ existants en profitent ; `avoidance = false` rend l'ancienne poussée au contact | Un débutant n'a rien à régler |
| Mesure | Critère : 1000 PNJ dans une rue de 12 m, écart minimal 0,499 m entre deux centres, aucun abandon, 122 s pour un trajet qui en demande 117 sans personne en face, 2,2 ms par tick en moyenne (4 cœurs) | Vérifié par un test, puis refait par MCP |
| Laisser passer | Quelqu'un à l'arrêt fait un pas de côté quand un autre est coincé derrière lui depuis une demi-seconde | Un groupe de badauds ne ferme pas une rue |
| Isolé dans la foule d'en face | Celui que la foule emporte à reculons, sans personne de son côté autour de lui, compte comme arrêté : on le contourne | Tenir sa place dès qu'on recule créait des embouteillages ; le critère tient sur 16 placements de départ différents |
| Choix de la file | Refait tous les quatre ticks, ou tout de suite si l'on est freiné | Même résultat, calcul divisé par deux |
| Tourner en rond | Sans se rapprocher du but pendant 3 s, un PNJ va droit devant et les gens à l'arrêt s'écartent ; tout près d'un but occupé, il s'arrête | Pièce bondée, sortie d'ascenseur |
| Nouvelles du quartier (phase 163) | On parle plus entre voisins, et d'abord à ceux près de chez qui le fait s'est produit | « Le vol est connu du voisinage le lendemain » ne tenait que dans certaines villes (38 à 86 % selon la graine) ; il tient maintenant dans les huit villes essayées |
| Ville `lives.town` | Un poste par personne sur son lieu de travail, 45 élèves par école au plus | Les corps ne se traversent plus : 94 élèves ne tenaient pas dans une pièce de 8 m sur 7 |
| Files d'attente | L'état est dans l'ECS (`NavQueueTicket` sur chaque personne) ; 1,1 m entre deux personnes par défaut | Survit à un redémarrage ; un passant peut encore couper la file |
| Groupes | Le chef a un vrai chemin, les autres visent une place autour de lui sans calcul de chemin tant qu'ils la voient ; la place revient au plus proche | Peu coûteux, et personne ne se croise pour changer de côté |
| Abris | Cherchés par rayons dans le monde physique, quatre recherches par tick au plus, revérifiés deux fois par seconde | Un abri arrête vraiment les tirs, quel que soit le décor ; un obstacle sans collider n'en est pas un |
| Limites connues | L'état « caché » est dans `NavCover`, mais aucune posture accroupie n'est jouée d'office | À relier avec les personnages (phase 127) |

## Son en relief (phase 129) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Filtres d'oreille | Mesures KEMAR du MIT (Gardner et Martin, 1994), 710 directions, réduites à 100 Ko et comprises dans le moteur ; auteurs cités dans `crates/audio/data/LISEZMOI.md` | Référence publique, libre d'usage si les auteurs sont cités |
| Moteur binaural | Maison, en Rust : retard entre les oreilles, puis filtres à phase minimale | Une bibliothèque C++ (Steam Audio) sortirait de la règle « tout en Rust » |
| Accentuation des filtres | Aucune : amplifier les écarts du spectre selon la direction aide à distinguer devant et derrière, mais la méthode de Brungart et Romigh est brevetée (US 8,428,269 et 9,173,032) | Ne pas exposer les jeux des créateurs à un brevet |
| Devant et derrière | Le critère est mesuré avec un modèle d'auditeur qui tourne la tête de 10° (93 %) ; tête immobile il tombe à 73 % | Avec une tête qui n'est pas la sienne, la confusion devant/derrière est connue ; tourner la vue la lève, et un joueur tourne la vue |
| Casque ou enceintes | Automatique : enceintes si le nom du périphérique le dit (HDMI, écran, barre de son), casque sinon ; réglable par `audio.set_listening` et `set_audio_listening` | Windows nomme « Haut-parleurs » la prise casque de la plupart des PC |
| Murs | Les `AudioOccluder` et les colliders fixes en boîte d'au moins 1 m sur deux côtés ; loi de masse et absorption par bande depuis les matériaux réels (phase 152), 30 dB sans matière connue | Aucun réglage pour un débutant ; une chaise ne cache pas le son |
| Passage du son | Plus court chemin par les arêtes des murs. Dehors, perte d'un écran (ISO 9613-2). Sous un plafond, au plus 3 dB par coin (coude de gaine non traité, ASHRAE) | Dedans, les parois renvoient le son dans l'ombre du mur : la formule du plein air étoufferait trop une porte ouverte |
| Pièce | 128 rayons, 12 rebonds, formule d'Eyring et absorption de l'air par bande, dès que l'auditeur a bougé. Une `ReverbZone` avec un préréglage garde la priorité ; `auto` ou aucune zone : calcul | Même durée que Sabine sur une salle simple, juste aussi quand les murs absorbent beaucoup |
| Porte | 12 kg/m² (porte intérieure alvéolaire) et 2 mm de jour dessous, réglable par `gap` | Une porte en chêne massif laisserait surtout passer le son par le jour, donc toutes les bandes pareil |
| Coût | Premiers échos pour les 4 sources les plus proches ; 48 voix réelles au plus | 4,0 ms de calcul par image de 16,7 ms sur le conteneur de test, sous le quart du temps réel |
| Ouïe des PNJ | Même calcul que pour le joueur, sur les mêmes murs | Un garde n'entend pas ce que le joueur, à sa place, n'entendrait pas |

## Textures pour chaque machine (phase 134)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Encodeurs | Écrits par nous, en Rust (`se_render::blocks`) | Les briques existantes sont des enveloppes de C ou d'ISPC (`intel_tex_2`, `astcenc`, `basis-universal`) ou ne couvrent pas les cinq familles de blocs |
| Contrôle | Chaque format est relu par un décodeur indépendant en Rust, `texture2ddecoder` (tests seulement) ; BC7, BC5, BC6H et RGB9E5 passent aussi par le GPU | Un encodeur relu par son propre décodeur peut se tromper deux fois pareil |
| Défauts trouvés dans ce décodeur | Il lit de travers une extrémité BC6H égale à 512 et l'ordre des indices EAC à deux canaux ; les tests les contournent, en suivant la norme Khronos | La norme fait foi, pas la bibliothèque |
| Mobile | ASTC 4×4 par défaut, ETC2 au choix (`pipeline.mobile_textures`) | ASTC est lu par les appareils depuis 2015 environ, avec une qualité proche du BC7 ; ETC2 couvre tout Android |
| HDR | BC6H sur PC, RGB9E5 sur mobile | L'ASTC HDR manque à beaucoup d'appareils ; RGB9E5 est lu partout |
| Normales | Deux canaux ; le bleu se recalcule dans le shader | Toute la précision va aux deux canaux utiles |
| Textures des `.glb` | Seules les couleurs de base sont converties, et le fichier garde son nom | Ce sont les seules que le moteur dessine ; aucun lien à réécrire. Le type `image/ktx2` sort de la norme glTF : ces fichiers ne vivent que dans le jeu construit |
| GPU qui ne lit pas le format | Décodage sur le processeur, en RGBA | Un paquet marche partout, plus lourd en mémoire vidéo |
| Paquet mobile | Assets seuls ; l'APK de la phase 147 embarque exactement ce paquet | Une seule fabrication des textures de téléphone |
| Réglage `bc7` | Devient `compressed` ; l'ancien nom reste lu | Le format dépend maintenant de la machine |
| Limites connues | ASTC et ETC2 n'ont pas encore été lus par un vrai GPU mobile (aucun sous la main), seulement par le décodeur indépendant ; un ciel panoramique HDR n'existe pas encore | À vérifier avec la phase 147 |

Qualité mesurée sur une image du dépôt (1280×640) : BC7 53,6 dB, ASTC 61,1 dB, ETC2 42,5 dB. Normales : BC5 53,5 dB, ASTC 52,2 dB, EAC 54,5 dB. HDR : 1,1 % d'erreur moyenne en BC6H, 0,1 % en RGB9E5.

## Sons du monde (phase 130) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Origine des sons | Calculés : chaque objet a ses modes de vibration, tirés de sa matière (phase 152), de sa forme et de son poids. Aucun fichier son | Tout couple de matières sonne, y compris celles ajoutées par un jeu |
| Force du choc | Vitesse d'approche au point touché, juste avant le contact, relevée dans la physique ; énergie des vibrations limitée à la moitié de celle du choc | L'élan échangé compte aussi le rebond et donnerait un choc trop fort |
| Durée du choc | Formule de Hertz ; un sol meuble (terre, sable) crisse au lieu de résonner | Elle fixe la brillance : dur et léger = aigu |
| Amortissement | Métaux : Cremer et Heckl. Brique, béton cellulaire, aggloméré, aluminium : table de Hopkins. Les autres matières ont un ordre de grandeur, pas une mesure | Aucune table libre ne couvre tout |
| Frottements et pas | Niveau réglé sur des cas connus (caisse traînée, marche), forme calculée | Pas de formule simple pour la rugosité réelle ; à ne pas présenter comme une mesure |
| Objet sans matière | Contreplaqué s'il bouge, béton s'il est fixe, terre pour le terrain | Un débutant entend un son plausible sans rien régler |
| Écart entre faible et fort | 50 dB réels rendus par 20 dB à l'écoute | Un pas et un tonneau qui tombe diffèrent de 70 dB : le pas serait inaudible |
| En ligne | Le serveur envoie la description du contact (matières, forme, vitesse), jamais le son ; 2 Ko/s au plus par joueur, les plus forts d'abord ; joué au tick affiché | Le son tombe avec l'image, qui a un léger retard sur le serveur |
| Pas du joueur | Envoyés par le serveur comme les autres, donc entendus avec le retard de la connexion | Une seule règle ; à prédire chez le joueur si ce retard gêne |
| Joueurs reconnus sans script | Le serveur pose l'étiquette `Player` même sans dossier de ressources | Sans elle, ni pas ni zone ne voyaient les joueurs d'un jeu sans script |
| Coût | 1000 caisses qui tombent ou glissent ensemble : aucun écart mesurable par tick une fois les modes gardés en mémoire (64 objets) | Le premier calcul coûte 0,3 ms, les suivants 0,01 ms |
| Voix | Opus par `ruopus` (MIT, Rust pur, aucune dépendance), 16 kHz, 16 kbit/s, mode voix imposé (SILK, bande moyenne) | Le choix automatique de la bibliothèque donne une voix moins bonne à ce débit |
| Mesure de la voix | PESQ, huit enregistrements réels. ADPCM 33 kbit/s : 3,51 en bande téléphone, 2,66 en bande large. Opus 17 kbit/s : 3,91 et 3,58. Encodage 53 µs, décodage 15 µs par trame de 20 ms | Meilleur partout pour la moitié du débit ; l'ADPCM ne reste dans le code que comme point de comparaison |
| Trame perdue | Reconstruite par le décodeur, jusqu'à 100 ms | Une perte ne fait plus de trou |

**Bruit des explosions (phases 130 et 156).** Le son est l'onde de choc elle-même : la forme de Friedlander, avec le niveau et la durée que donnent les lois de Kinney et Graham loin de la charge (un test les compare à l'onde de la phase 156), puis des échos au hasard sur le terrain. Un niveau réel de 180 dB ne se joue pas : l'excédent, resserré comme les autres sons, repousse jusqu'à 60 m au plus la distance où l'explosion commence à faiblir. Portée limitée à 1500 m. En ligne, seuls l'endroit et l'énergie voyagent. Les échos et ces deux distances sont des choix d'écoute, pas des mesures. Une fuite siffle : la puissance du bruit suit la loi de Lighthill (vitesse du jet puissance 8), sa hauteur le nombre de Strouhal 0,2. La forme du bruit et la perte d'un sifflement trop aigu pour l'oreille sont des approximations.

**Bruit de la casse (phases 119 et 130).** Un objet qui se brise rend l'énergie élastique que sa matière gardait au moment de céder : σ²/2E au plus tendu, un neuvième en moyenne pour une plaque pliée, fois le volume libéré. La moitié passe en vibrations des éclats, chacun à la hauteur de sa taille. Le temps de relâchement est celui que met la fissure à traverser l'éclat (0,29 fois la vitesse du son, 1 500 m/s dans le verre). Ordres de grandeur obtenus à 1 m : 117 dB pour une vitre, 106 dB pour un pan de brique. Le partage de l'énergie et l'étalement des tailles (de la moitié au double) sont des réglages, pas des mesures. Ensuite chaque éclat qui tombe sonne d'après sa propre taille. En ligne, la casse voyage dans une liste à part du message `world_sound` : le protocole ne change pas.

## Image finale (phase 124) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Vitesse des objets | Texture à part (`Rg16Float`) qui ne contient que le déplacement propre de l'objet ; 0 = décor | Le décor garde la reprojection par la profondeur, exacte et gratuite ; seuls les objets qui bougent sont redessinés |
| Foule et personnages à plus de 40 m | Vitesse prise sur une boîte englobante | Quelques pixels à l'écran : redessiner le maillage coûterait plus que le défaut évité |
| Zone découverte par un objet | L'historique est refusé si, à l'image d'avant, un objet en mouvement occupait ce pixel | C'est là que se formait la traînée |
| Flou de mouvement | Reconstruction par tuiles d'après McGuire et coll., 2012 | Le flou déborde du contour de l'objet, le fond reste net |
| Sortie HDR | scRGB (16 bits flottants, linéaire), géré par wgpu | Même calcul que l'image ordinaire, sans courbe à encoder ; accepté par Windows et macOS |
| Rendu des hautes lumières | Tons sombres et moyens identiques à l'image ordinaire ; la courbe s'étire au-dessus | Une scène réglée sur un écran ordinaire garde son aspect |
| Interface en HDR | Reste au blanc du système (réglable) | Un menu à 1000 cd/m² éblouit |
| Réglage par défaut | HDR **coupé** ; `auto` suit l'écran | Pas encore vérifié sur un vrai écran HDR ; à passer en `auto` après cette vérification |
| Captures | Toujours en sRGB | Un PNG ordinaire ne sait pas porter le HDR |
| Couleurs | Ombres, tons moyens, hautes lumières ajoutés après le tone mapping, avec des poids qui font toujours 1 | Résultat prévisible, sans effet croisé entre zones |

## Actions instantanées (phase 141)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Latence du critère | 150 ms aller-retour, soit 75 ms dans chaque sens | C'est ce que mesure un joueur (« ping ») |
| Qui décide | Le client affiche le résultat attendu, le serveur vérifie avec ses propres positions ; un refus se défait en douceur, avec sa raison | Réactif sans rien céder à un tricheur |
| Messages | Extension du canal fiable existant (`action`, `action_result`, `inventory`) ; l'inventaire n'est envoyé qu'à son propriétaire | Pas de nouveau canal ; personne ne voit le sac des autres |
| Portes | Ce sont celles de la navigation (`NavDoor`). Ouverte par un joueur, une porte reste ouverte jusqu'à ce qu'un joueur la ferme ; les PNJ gardent leur minuterie | Une seule sorte de porte pour les PNJ et les joueurs |
| Corps touchable | Capsules calculées depuis les os du personnage ; `HitBody` pour un corps sur mesure ; corps debout si le modèle est illisible (le serveur prévient au démarrage) | Rien à régler pour un débutant |
| Pose jugée | Temps des animations en boucle déduit du tick et de l'entité, position et cap arrondis comme dans les instantanés | Le serveur et le tireur calculent le même corps, au millimètre |
| Animations calculées par le serveur | Graphes et émotes sont évalués en reculant leur horloge, sans garder chaque pose en mémoire ; un changement d'état pendant les 300 ms de rembobinage peut décaler un membre | Mémoire constante quel que soit le nombre de joueurs |
| Dégâts par partie | Tête × 2, torse × 1, bras et jambes × 0,75, réglables par arme | Valeurs courantes des jeux de tir |
| Cadence d'un tir | Deux ticks de tolérance en avance, repris sur le tir suivant : la cadence moyenne reste celle de l'arme | La gigue du réseau ne doit pas annuler le tir d'un joueur honnête |
| Triche | Seuls les gestes qu'un client honnête ne peut pas envoyer sont signalés (très loin de l'objet, tir dans le futur ou hors de portée) ; alerte au-delà de 5 par minute | Un refus ordinaire (porte verrouillée, objet déjà pris) n'est pas une triche |
| Essai par l'IA | `action_probe` connecte un vrai client sur un fil à part, avec une porte et une cible temporaires | Le chiffre vient du même code que celui des joueurs |
| Hors de cette phase | Portes de `se_building` (aucune action réseau du joueur aujourd'hui) et fonctions Luau pour déclencher un geste | À reprendre quand ces systèmes seront ouverts aux joueurs |

## Voir en ligne ce que contient la scène

| Sujet | Décision | Raison |
|---|---|---|
| Composants d'affichage et de son | Liste explicite `SHOWN` (`crates/server/src/shown.rs`), envoyée par défaut | Un débutant pose une lampe et s'attend à la voir en ligne ; la règle « rien ne part par accident » est gardée |
| Caméra, heure et météo 3D | Hors de la liste | Chaque client suit son joueur ; `Environment` a déjà son message |
| Grands objets | Rayon déduit de la taille, de la portée de la lampe ou du son ; réglages de scène, soleil et terrain connus partout ; `NetReach` pour choisir | Une zone d'intérêt en cellules ne connaît que le centre d'un objet |
| Éclair et câble | Portée d'un éclair : 10 km ; d'un câble : son tracé | Un éclair de 0,4 s se voit à des kilomètres ; un câble part d'un bout et mène loin |
| Recopie dans le monde du client | Composants comparés quand il en arrive, puis une image sur 16 | Tout comparer à chaque image prenait le tiers du temps d'un client entouré de 100 avions ; un script du client qui change un composant est repris en un quart de seconde |
| Objet dans les bras | Le client attend 12 ticks le composant `Held` après l'accord du serveur | L'accord part aussitôt, le composant à la comparaison suivante (4 ticks) |
| Composants relus par le serveur | Seulement ceux que l'ECS marque modifiés ; `Parent`, `Reach`, `LookAt` et `LiquidTank` toujours, car ils citent une autre entité | Un décor de milliers d'objets immobiles était remis en JSON cinq fois par seconde ; une écriture faite par `bypass_change_detection` ne part donc pas |
| Hors de portée des instantanés (250 m) | Pose exacte de l'apparition, puis de chaque arrêt | Une position sur 16 bits n'y tient pas |
| Rotation complète et taille | Trame à part, seulement pendant le changement, un quart du débit au plus ; véhicules exclus | Un joueur debout n'a besoin que du lacet : les instantanés restent aussi petits |
| Trame de rotation en retard | L'objet continue de tourner sur sa lancée, 250 ms au plus, comme les positions ; sa taille ne bouge pas | Il se figeait une fraction de tick à chaque trame tardive |
| Entité de grande portée en mouvement au-delà de 250 m | Pose exacte environ une fois par seconde par le canal fiable | Les instantanés n'écrivent qu'à ± 256 m ; assez précis pour une carte, et presque gratuit |
| Composant nouveau | Un essai oblige à choisir : envoyé (`SHOWN`) ou réservé au serveur (`SERVER_ONLY` de `decor_en_ligne.rs`) | Un oubli marche en solo et manque en ligne sans que personne le voie |

## Fluide sur mauvaise connexion (phase 140)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Lecture du critère | 5 % de pertes et ± 50 ms de variation dans chaque sens, 120 ms d'aller-retour ; jugé image par image sur un joueur qui marche en carré | Le cas le plus dur de l'énoncé : avec un instantané toutes les 50 ms, un sur huit arrive après son successeur |
| Saut et arrêt visibles | Saut : plus de 1,7 fois la vitesse de marche entre deux images. Arrêt : trois images de suite presque immobile alors que le joueur marche | Mesurable par un test et par une IA |
| Retard d'affichage | Attente réellement mesurée entre deux instantanés sur 3 s, gigue et pertes comprises, sans les deux pires cas ; entre 100 et 200 ms | Une bonne connexion garde le retard d'avant ; une mauvaise ne paie que ce qu'il lui faut |
| Horloge | L'horloge ralentit de 10 % ou accélère de 3 % au plus, elle ne saute et ne recule jamais | L'ancienne correction, à chaque instantané, se voyait comme un tremblement |
| Mouvement prolongé | 250 ms au plus : 100 ms à pleine vitesse, puis freinage. Seulement un mouvement établi (deux pas semblables) | Un départ, un arrêt ou un objet déplacé d'un coup ne doit pas être inventé |
| Retour à la vraie position | L'écart se résorbe en 250 ms ; au-delà de 8 m, l'entité est replacée d'un coup | Une téléportation reste une téléportation |
| Tirs | Rembobinage permis : 200 ms d'aller-retour plus le retard maximal, soit 400 ms (300 avant) | Sinon, tous les tirs d'un joueur en mauvaise connexion seraient refusés. Contrepartie : on peut être touché un peu plus tard après s'être abrité ; `max_delay_ms` plus petit la réduit |
| Protocole | Pas de nouvelle version : un champ facultatif à l'accueil et un message envoyé seulement quand le réglage change | Un client d'avant la phase 140 continue de jouer |
| Entité moins souvent envoyée | Ses deux derniers échantillons diffèrent : elle bougeait encore, son mouvement est étalé sur le silence (1 s au plus). Le serveur répète toujours la position d'une entité qui s'arrête | Un silence voulait dire « immobile » : à court de débit, les véhicules s'arrêtaient puis repartaient d'un coup |
| Envoi à 1000 joueurs | Un spectateur = une tâche sur `se_core::par`, état du monde en lecture seule, envoi dans l'ordre sur le fil du serveur | Le coût est par spectateur ; mêmes octets avec 1 ou N fils (test `parallel`) |
| Annulation | `net_smoothing` renvoie les valeurs d'avant (`previous`), à renvoyer pour annuler | Le réglage du serveur ne vit pas dans la scène, donc pas dans son historique |
| Textures des textes | Celles des textes qui ne s'affichent plus servent aux suivants (`se_ui`) | Des chiffres qui changent sans cesse remplissaient la mémoire vidéo |

Mesuré dans le conteneur, essai `net_probe` de 12 s : aucun saut ni arrêt sur 740 images, vitesse apparente au plus 1,07 fois la vraie, écart maximal 10 cm, retard 184 ms. Même connexion avec l'ancien réglage : 8 sauts, 5 arrêts, 60 cm.

## Endurance (phase 142)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Ce que garde un joueur | `Inventory`, `Wallet`, `Skills`, `QuestLog` dès qu'ils changent ; `Job`, `CriminalRecord`, `Data` une fois par seconde. Liste réglable (`[player_save]`) | Ce qui a de la valeur ne doit jamais reculer ; les états qui changent sans arrêt peuvent perdre une seconde |
| Ordre d'écriture | Journal local d'abord, envoi au joueur ensuite, base par lots enfin | Ce que le joueur a vu existe déjà sur le disque : tuer le serveur ou couper la base ne lui retire rien |
| Étendue de la garantie | Processus tué ou base coupée. Une panne de courant peut coûter les derniers instants écrits par le système | Forcer le disque à chaque tick arrêterait le serveur |
| Base injoignable | Requête abandonnée après 10 s, nouvel essai chaque seconde ; un joueur dont la sauvegarde est illisible attend en étant prévenu | Entrer avec un inventaire vide effacerait le vrai à la sauvegarde suivante |
| Enregistrement refusé par la base | Isolé et signalé, les autres passent | Un seul joueur abîmé bloquait la sauvegarde de tous |
| Réseau coupé quelques secondes | Un joueur qui revient avec son jeton reprend sa place si l'ancienne connexion se tait depuis 800 ms | Il recevait une session neuve tant que le serveur ne l'avait pas cru parti (15 s) |
| Essai | 1000 bots et 50 vrais joueurs témoins, qui gagnent un objet et une pièce par seconde ; tout recul est une perte, et la base est relue à la fin | Les bots n'ont pas d'inventaire à perdre : seul un vrai client dit ce qu'un joueur voit |
| Coupures | Par un relais TCP devant la base et un interrupteur dans le client ; le serveur témoin est un processus à part | Rien d'autre sur la machine n'est touché |
| Tick sous 50 ms | Un tick sur 10 000 peut dépasser, plus deux par démarrage du serveur | Le système d'exploitation prend parfois la main ; au démarrage et à l'arrêt, le monde se charge ou s'enregistre en entier pendant que les joueurs attendent |
| Mémoire stable | Sur chaque vie du serveur d'au moins 90 minutes, 45 minutes de mise en route écartées : hausse de 5 % ou 16 Mo au plus | Une fuite se voit sur la durée ; le démarrage remplit des caches, et l'historique des joueurs met 30 minutes à se remplir |
| Historique des joueurs (`admin_rollback`) | Seuls les composants changés depuis l'état précédent sont gardés, en texte ; un joueur parti est oublié après la durée de l'historique | Un état complet toutes les 5 s pour 1000 joueurs montait à plus de 1 Go en 30 minutes, et les joueurs partis n'étaient jamais oubliés |

## Destruction, corps mous et eau (phase 119) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Quand une plaque casse | Contrainte de flexion (Roark, tables 11.4) comparée à la résistance en traction de la matière ; force du choc par Hertz et la raideur de la plaque, corrigée selon Olsson (2000) pour les chocs légers | Formules publiées, vérifiées par un exemple calculé à la main ; aucun « point de vie » |
| Limites du choc | Il faut aussi l'énergie d'ouvrir une fissure (Griffith), et la force plafonne quand la matière s'écrase sous une pointe (3 fois la résistance en compression, prise à 10 fois celle en traction) | Sans cela, une bille de 1 g ou une balle de 9 mm abattait un mur de brique |
| Nombre de morceaux | 5 % de l'énergie du choc va dans les fissures | Valeur choisie, pas mesurée ici ; le nombre se fixe aussi par objet (`pieces`) |
| Objet déjà fissuré | Résistance × 0,3 | Un mur entamé cède plus facilement ; valeur choisie, pas mesurée |
| Matières cassables | Fragiles seulement (verre, brique, béton, pierre, céramique, plâtre, glace, bois). Les métaux et le caoutchouc sont refusés avec un conseil | Un métal plie, il ne se brise pas : à faire avec la plasticité |
| Matière sans ténacité connue | Médiane de sa famille, signalée dans `assumptions` | Un résultat plausible plutôt qu'une erreur, et dit comme tel |
| Morceaux au repos | Figés, puis réveillés par un choc ou la perte d'un appui | Aucun tremblement, et rien à calculer ni à envoyer |
| Formes | Boîte, boule, capsule, cylindre, convexe et composée se brisent ; une surface « mesh » est refusée. Un corps mou est une boîte, une boule, une capsule ou un cylindre | Une surface n'a ni épaisseur ni masse ; un corps mou demande un maillage régulier de tétraèdres |
| Bloc épais | Charge ponctuelle (ISRM 1985) : il se fend sur une longueur proche de son épaisseur | Un choc touche un point, pas toute la hauteur |
| Personnages | Ils passent à travers les petits débris, pas à travers les morceaux encore en place | Comme dans les autres jeux : ne pas rester coincé dans un tas de gravats |
| Corps mous | Éléments finis néo-hookéens de rapier (feature `fem`), avec la rigidité réelle ; pression de l'eau sur la peau. 1,5 % d'écart sur une colonne sous son poids | Une seule physique ; pas de dépendance en plus |
| Coût des corps mous | La matrice de rigidité et sa factorisation sont gardées tant qu'aucune cellule n'a tourné ni changé de forme de plus de 0,005 ; les forces restent exactes | Une balle de 125 points posée coûte 3 ms par tick au lieu de 8,6, avec la même forme d'équilibre |
| Balle molle qui roule | Contacts des corps mous à la raideur des autres contacts (Rapier la quadruple), et résistance au roulement par la matière qui rend moins qu'elle n'a pris : `α (3/16) (a / R) N` (Greenwood, Minshall et Tabor, 1961) | Un contact plus vif que le sous-pas rendait de l'énergie : lancée à 1 m/s, une balle de mousse se balançait plus d'une minute. Elle s'endort maintenant en 8 s |
| Limites des corps mous | Pas de déformation permanente, rigidité au plus de 1 GPa, coefficient de Poisson plafonné à 0,45 | L'état plastique ne se sauvegarde pas encore ; au-delà le calcul se bloque |
| Réseau | La découpe se refait chez chaque client ; seules les poses voyagent, et seulement quand elles s'écartent d'une trajectoire que le serveur et le client calculent tous les deux. 8 Ko/s par joueur, avec une réserve d'une seconde | 200 morceaux lancés jusqu'à 11 m/s : 15,8 Ko/s au plus fort, 11 cm d'écart moyen pendant la chute (retard du réseau mis à part), 2 mm au repos. La trajectoire prévue compte la glissade au sol, et un message retardé rattrape son âge |
| Protocole | 20, avec une trame binaire réservée aux modules (`KIND_MODULE_DOWN`) | Un client plus ancien ne saurait pas lire les morceaux |
| Affichage | Un modèle pour les morceaux en place, un par morceau détaché ; les emplacements servent de nouveau | Ombres, rayons et vitesse des objets justes, mémoire stable |
| Limites connues | Une vitre porte une ombre pleine (phase 121) ; Lueur ignore les morceaux ; une balle s'arrête à la première vitre | À reprendre dans ces systèmes. L'effondrement des bâtiments est en phase 160 |

## Rendu sur son propre fil (phase 122) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Qui change de fil | Le rendu ; le monde ECS et les scripts restent sur le fil principal | L'hôte Luau et la fenêtre sont liés à leur fil, et le rendu n'a besoin que d'un état extrait |
| Quand | Le moteur de rendu est prêté à un second fil le temps du tick ; il ne dessine que si l'image suivante est due avant la fin | Un tick court ne coûte rien et n'ajoute aucune latence ; un tick long et imprévu est couvert aussi |
| Images intermédiaires | Mélange de la dernière image montrée et de l'état du tick déjà calculé (positions, rotations, os, foule, lumières, caméras, sprites) | Pas de copie du monde ; seuls les objets qui bougent sont recalculés |
| Retard d'affichage | Égal à la durée des ticks quand ils dépassent 4 ms, un tick au plus ; nul sinon | Le mouvement reste régulier au lieu de s'arrêter à chaque tick ; aucune extrapolation, donc aucun objet qui revient en arrière |
| Navigateur | Un seul fil, tout à la suite | Pas de fil avec accès au GPU dans WebAssembly sans réglages particuliers du site |
| Jeu en réseau | Même fil de rendu, entre les deux derniers états reçus ; actif seulement si la réception et la prédiction prennent plus de la moitié du temps d'une image | Cette logique tourne à chaque image, pas à pas fixe : deux tours de retard suffisent à garder un mouvement régulier, et rien ne change quand elle est rapide |
| Retard en réseau | Il suit la plus courte des deux dernières durées de tour et baisse d'un vingtième de l'écart à chaque tour | Un pic isolé (chargement) gardait 290 ms de retard pendant 15 s ; deux tours longs de suite sont une vraie charge |
| Casque VR | Inchangé | Le casque a sa propre reprojection |

## Fumée, feu et particules (phase 123) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Fumée et feu | Gaz simulé sur une grille par effet (écoulement à faible Mach), pas des images animées | Une explosion, une torche ou un incendie sortent du même calcul, et le vent, les murs et la lumière agissent sans réglage |
| Combustion | Limitée par l'oxygène présent, mélange au rythme de la poussée d'Archimède (modèle de FDS) | Un grand feu manque d'air et fume, comme en vrai |
| Rayonnement | 30 % de la chaleur imposés dans les flammes, plus les pertes du gaz et de la suie | Une cellule de 10 cm ne voit pas les filaments de flamme : sa température moyenne rayonnerait trop peu (même choix que FDS) |
| Couleur des flammes | Corps noir à la température réelle de la suie, 1800 K (propre) à 1400 K (chargée), 1900 K dans une explosion | La température moyenne d'une cellule donnerait un feu rouge sombre |
| Bilan de masse | Interpolation pondérée par la masse, puis correction globale à chaque pas | Sans elle, la chaleur dégagée dérivait de 1,4 à 2,8 fois |
| Mélange fin | Diffusion par les tourbillons plus petits qu'une cellule, tirée de l'écart de vitesse entre voisines (fonction de structure, Métais et Lesieur) | Sans elle, une part du combustible brûlait trop haut : flammes deux fois trop longues |
| Écarts mesurés, feu de 300 kW | Chaleur 304 kW ; rayonnement 34 % ; flammes 1,55 m contre 1,48 m (Heskestad) ; vitesse sur l'axe à 19 % près de McCaffrey ; température juste jusqu'à 1 m, puis 15 à 45 % trop haute | Grille de 10 cm en qualité basse ; suivis par `crates/render/tests/fumee.rs` |
| Éclat | Automatique : physique en plein jour, jusqu'à 40 fois la nuit (l'œil s'habitue au noir), 12 fois pour une explosion, qui éblouit ; `brightness` 1 force la valeur physique | Les lampes du moteur sont réglées pour un œil habitué au noir ; à l'échelle du soleil, un feu y serait invisible |
| Ordre d'affichage | Volumes, vitres et particules transparentes passent par Vitrail dès qu'ils peuvent se croiser ; sinon dessin direct | Tri juste par pixel, sans payer Vitrail pour un feu seul |
| Pas de temps | 1/30 s, 6 pas au plus par image ; une capture isolée repart du même instant | Coût borné, et la même image à chaque capture |
| Départ d'un effet | Noté par le moteur quand le composant apparaît (`EffectStart`), hors des scènes | Une explosion créée en jeu commence maintenant, sans que le script compte le temps |
| Fumée côté serveur | Calculée par le client seul, jamais utilisée pour décider d'un résultat | Elle est décorative ; les dégâts du feu viennent de la phase 154 |
| Décor | `Collider3d`, terrain, et à défaut les modèles qui remplissent 60 % de leur boîte | Une scène sans collision réglée marche, et un arbre n'arrête pas la fumée comme un mur |
| Nombre d'effets | 8 simulés au plus, les plus proches de la caméra | Mémoire et temps bornés ; les petits effets nombreux restent des particules |

## Nuages et météo vivants (phase 159) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| État du ciel | Un composant léger, `LivingSky` ; nuages, pluie et éclairs s'en déduisent par des fonctions pures (`se_sky`) | Le serveur n'envoie que quelques octets, et un joueur arrivé pendant l'orage voit exactement le même |
| Altitude des nuages | Calculée : une bulle d'air monte, se refroidit et condense (température, humidité, instabilité) | Pas d'altitude à régler, et un air sec donne des nuages hauts, comme en vrai |
| Anciennes scènes | Elles gardent le ciel simple ; `set_sky` ou `add_weather` ajoutent le ciel vivant, et un environnement créé par l'IA l'a d'office | Aucun jeu existant ne change d'aspect tout seul |
| Cartes des nuages | Refaites sur un fil à part, un cinquième d'un cœur au plus ; l'image montre l'ancienne carte en attendant. Une capture isolée les calcule tout de suite | Une carte prend 30 ms : refaite pendant l'image, elle bloquait 200 images sur 600 dans un orage accéléré 10 fois, contre aucune maintenant (3,9 ms au pire, sans carte graphique) |
| Lumière dans le nuage | Première diffusion exacte (gouttes, glace, pluie), puis diffusion entre les sorties du nuage : haut, bas, soleil, opposé, côtés | C'est la théorie de la diffusion sans absorption ; quinze lectures de densité par point, sans volume à tenir à jour |
| Écart avec la référence | Estimation seule : 10,1 % en moyenne sur six vues (8,1 à 11,7 %). En jeu, avec les rebonds : 3,6 à 7,7 %, 6,1 % en moyenne, sous l'objectif de 10 % | Mesuré zone par zone face à une image calculée goutte à goutte. Tableau et cause dans `docs/lumiere.md`. Une lumière diffuse résolue en volume a été essayée sur des formes plus étroites : 10,6 % au lieu de 10,8 %, pour des passes de calcul en plus ; non retenue |
| Lumière d'un éclair sur la scène | Ajoutée à part, selon la part de ciel que Lueur voit ; les sondes attendent la fin de l'éclair | Lueur et les sondes s'étalent sur plusieurs images : l'éclair y arriverait en retard et y resterait |
| Rebonds dans les nuages | De vrais rayons, avancés de quelques pas par image, leur écart avec le modèle cumulé dans une carte des directions ; coût plafonné ; réservés à « haut » et « ultra », désactivés en « bas », en « moyen » et dans les captures | Seule façon trouvée de passer sous 10 % partout : la moyenne tend vers la référence, sans volume à résoudre, et le coût reste fixe. En « moyen », 1 à 2,2 ms par image sur une RTX 5070 Ti seraient trop pour une différence qui se voit peu. Une capture isolée doit être la même à chaque fois et n'a pas d'images précédentes |
| Rideau de pluie | Traînées tirées du bruit, plus rares au bord de l'averse, penchées par le vent ; au loin, son pied se perd dans la brume ; un éclair l'éclaire surtout sous la base du nuage. La pluie au sol ne change pas | Le rideau dessinait un cylindre aux bords droits, coupé net en bas, visible comme un bloc la nuit sous un éclair |
| Étoiles | Éclat ramené de 2 à 0,35 | Elles perçaient les nuages minces, bien plus claires que tout le reste du ciel |
| Formule de la lumière | Gardée telle quelle, au-dessus du but de 10 % à elle seule | 74 autres termes, lus aux mêmes endroits ou sur dix rayons de plus, ont été combinés par moindres carrés : même tous ensemble, avec des poids sans sens physique, une vue reste à 10,3 %, et 11,1 % avec onze termes. Des pas quatre fois plus fins ne changent rien. Le reste vient de la forme locale du nuage, qu'il faudrait suivre rebond par rebond |
| Ciel d'un joueur | Placé au tick affiché, comme les rafales et les objets ; repris si le jeu est resté figé | Un message en retard, une fenêtre déplacée ou un changement de serveur ne décalent plus l'orage |
| Plusieurs zones de serveur | La zone où le temps change le publie avec un numéro de révision ; au départ, la première zone de la carte l'emporte. Les instances gardent leur propre ciel | Un seul monde, un seul ciel, sans serveur central ; rien ne circule quand rien ne change, sauf un rappel toutes les 5 s |
| Bord des nuages | Cherché par moitiés, puis pas réglés sur l'opacité traversée | Plus de grain au loin, et la même lumière à toutes les qualités |
| Air du ciel vivant | Même physique que le ciel simple, en tronçons serrés près de l'œil | Des tronçons égaux rendaient l'horizon jaune en plein jour ; le ciel simple n'est pas touché, pour ne changer aucun jeu |
| Halo et arc-en-ciel | Issus des fonctions de phase : cristaux hexagonaux (22°), gouttes de Descartes (42° et 51°) | Ils apparaissent là où il faut sans être dessinés |
| Tonnerre | Son calculé : une onde de choc par morceau d'éclair, qui arrive selon sa distance (Few, 1969) | Claquement près, roulement au loin, sans fichier de son |
| Eau au sol | 0,5 mm retenus, évaporation de Penman ; couleur mouillée d'après Twomey (1986) | Un bitume sèche en trente à soixante minutes au soleil |
| Abri de la pluie et de la neige | Carte de profondeur vue de dessus, 128 m autour de la caméra, un point tous les 12,5 cm, dessinée seulement par temps humide et gardée tant que rien n'y change | Exact pour tout objet du jeu, sans réglage ; l'abri du vent (158) est trop grossier pour un seuil de porte |
| Ce qui n'abrite pas | Objets en mouvement, personnages, surfaces transparentes, modèles Maille ; terrain, herbe et modèles Maille restent mouillés partout | Une voiture qui passe laisserait une trace sèche sur la route ; les modèles Maille ne dessinent que ce que voit la caméra |
| Pluie d'un orage local | Routes, feux, objets chauds et givre des avions la lisent là où ils sont ; l'eau d'une route est suivie par carrés de 64 m | L'orage mouille un quartier et pas l'autre ; l'adhérence baisse sous l'averse, puis revient quand la route sèche |
| Coût du ciel | Réduit par la phase 106, voir « Voûte » | Lancée par le mainteneur le 2026-12-22 |

## Animation légère (phase 126)

| Sujet | Choix | Raison |
|---|---|---|
| Formats de fichier | `.glb` et `.seclip` inchangés, compression à la lecture | Aucun projet à convertir ; les outils (Blender, Pantin) gardent des courbes exactes |
| Encodeur | Le nôtre, dans `crates/anim/src/compress.rs` | L'encodeur de référence (ACL) est en C++ ; son portage Rust (`acl-codec` 0.1.0) vient de paraître et n'est presque pas utilisé. Il fallait aussi mesurer l'écart sur le squelette du moteur |
| Clés | Retirées quand l'interpolation des voisines les redonne ; une courbe immobile devient une valeur, ou rien si c'est celle du repos | L'essentiel du gain vient de là |
| Valeurs | Rotations sur 6 octets (trois plus petites composantes), 8 pour les os qui portent un long membre ; positions et échelles sur 6 ou 8 dans les bornes de la courbe | La même erreur d'angle déplace dix fois plus une main quand elle vient du bassin |
| Écart | 0,5 mm visé, mesuré à chaque clé d'origine sur la peau (10 cm au moins autour de l'os) ; au-delà, nouvel essai plus fin ; un clip hors norme reste non compressé | Une garantie, pas une estimation |
| Mesures | 63 clips du moteur : 431 → 89 Ko (÷ 4,9), écart 0,35 mm ; capture d'une minute, 50 os, 60 images par seconde : 7,2 → 1,15 Mo (÷ 6,3), écart 0,40 mm ; 2 000 poses : 35 ms sur un cœur, 9 ms sur quatre (compilation de test) | `crates/anim/tests/clips_legers.rs` |
| Lecture à la demande | Seules les courbes du clip sont relues dans le `.glb`, puis compressées ; un même clip n'est gardé qu'une fois pour le jeu et le rendu | Le reste du fichier (textures, maillages) n'est pas relu |
| Première lecture | Sur le fil qui demande le clip, sans tâche de fond | Le serveur et le client doivent afficher la bonne pose dès le premier tick. Un clip d'une minute peut coûter une image longue : le jouer une fois pendant un chargement l'évite |
| Budget | 64 Mo, 24 sur téléphone ; un clip joué dans les 120 derniers ticks ou images n'est jamais rendu | Dépasser un peu vaut mieux que relire un clip en boucle |
| Modèle réexporté pendant le jeu | Clip et os retrouvés par leur nom | Les courbes ne sont plus en mémoire : leur place dans le fichier a pu changer |
| Navigateur | Clips compressés dès le chargement du modèle | Il n'a pas de fichier à relire |
| Poses sur plusieurs cœurs | Calcul en lecture seule, résultats appliqués dans l'ordre des entités | Même résultat, quel que soit le nombre de cœurs |

## Vie privée des programmes distribués

| Sujet | Décision | Pourquoi |
|---|---|---|
| Chemins de compilation | Remplacés par des noms neutres (`cargo/registry/…`) avec `--remap-path-prefix`, et l'équivalent pour le C et le C++ (`-ffile-prefix-map`, `/d1trimfile`) | Le nom du compte de la personne qui compile partait avec son jeu ; les messages d'erreur gardent le fichier et la ligne |
| Contrôle | `sebuild` relit l'exécutable qu'il vient de compiler et échoue s'il y reste un chemin personnel ; l'installeur fait de même | Une dépendance ajoutée plus tard pourrait écrire un chemin autrement |
| Racine du moteur | Cherchée au démarrage (`se_starter::engine_root`), jamais écrite avec `env!("CARGO_MANIFEST_DIR")` hors debug | Aucune option du compilateur ne remplace cette valeur ; un test le vérifie |
| Compilation à la main | `cargo build --release` seul garde les chemins | Les options dépendent du compte et ne peuvent pas être écrites dans le dépôt ; passer par `sebuild` pour distribuer |

## Très grands mondes (phase 113) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Position exacte | `Transform3d.translation` reste en simple précision, complétée par un petit reste (`fine`) au-delà de 1 024 m du centre ; JSON, MCP et Luau ne voient qu'un nombre précis | Les composants et les scripts existants marchent sans changement, et les petites scènes gardent les mêmes valeurs au bit près |
| Image | Mesurée depuis une origine proche de la caméra, multiple de 1 024 m sur X et Z, zéro à moins de 2 048 m du centre | La carte graphique calcule en 32 bits : à 100 km, un point y saute de 8 mm |
| Déplacement de l'origine | L'historique du rendu est décalé, pas effacé ; les ombres sont redessinées sur la même grille du monde | Le joueur ne voit rien passer |
| Son | Mesuré depuis l'auditeur | Même raison, et même code au centre |
| Physique 3D | Rapier en double précision (`rapier3d-f64`, même famille que `rapier3d`), conversions réunies dans `se_physics::convert` ; la 2D reste en simple précision | Une seule physique pour tous les joueurs, où qu'ils soient : décaler l'origine n'aide pas un serveur dont les joueurs sont à 200 km les uns des autres |
| Prix de la double précision | Rapier tel quel : 39 % de temps en plus sur la scène de la phase 117 (un cœur, conteneur) | Un vecteur du processeur porte deux fois moins de nombres en 64 bits qu'en 32 |
| Changements vus entre deux pas de physique | Corrigé dans notre copie de Rapier (`PhysicsWorld::detect_collisions`), pas chez chaque appelant | Casse, monde miroir, outils et montée de marches passent tous par là ; le pas de simulation ne change pas |
| Repère d'un circuit | `Track::origin` : le centre du monde s'il est proche, sinon un point rond près du premier point ; les points de la route (`Node`) sont en 64 bits dans le monde | Un modèle de route écrit en coordonnées du monde perd ses millimètres loin du centre ; près du centre, les fichiers produits ne changent pas |
| Force des aimants | Au plus 7 g pour le plus léger des deux corps (`MOST_PULL`) | Un vrai aimant tire un clou à plus de 100 g, plus que ce qu'un contact souple retient : il traversait l'aimant. À 7 g il s'enfonce de moins de 2 mm. Limite connue : une petite pièce de fer ne porte pas, par une articulation, plus de six fois son poids |
| Place dans un véhicule | Gardée dans la sauvegarde du joueur (`@seat`), rendue à moins de 500 m du véhicule | Une mise à jour du serveur ne fait plus tomber un pilote ; une voiture partie avec un autre conducteur ne téléporte pas l'ancien |
| Une seule physique, en 64 bits | Sur le PC fixe, scène de la phase 117 à 16 fils : 9,37 ms en simple précision, 10,75 ms après la fusion, 9,56 ms ensuite (médiane de trois passages, tous sous 10 ms ; 46,7 ms sur un fil). Contrôle de la version entrée dans le lot 7, PC un peu plus occupé : 9,34, 9,87 et 9,94 ms, contre 10,04 à 10,76 pour la version précédente relancée au même moment ; la marge est mince, on ne compare que des passages de la même session. On garde le 64 bits partout, et le temps manquant s'est gagné sur ce que Rapier faisait encore sur un seul cœur (enregistrement des paires, couleurs de peu de contacts, statistiques, tampons), sans changer le résultat au bit près | Deux physiques, une près du centre et une au loin, doubleraient les essais et feraient changer un objet de règles en route |
| Compilation de la physique | `rapier3d-f64`, `parry3d-f64` et `se_physics` en une seule unité de code, en `release` comme en `dist` | Sur le PC fixe, 5 % de temps en moins par tick ; seules ces trois compilations s'allongent |
| Fils gardés éveillés entre deux boucles | Essayé et écarté : aucun gain mesuré sur le PC fixe | Des cœurs occupés à attendre pour rien |
| Contacts 3D en précision mixte | Dans notre copie de Rapier, les efforts de contact se résolvent en 32 bits dans un repère centré sur l'un des deux corps ; positions, vitesses, recherche des contacts et articulations restent en 64 bits | Seules les positions ont besoin de 64 bits. Le surcoût tombe à 19 % ; le résultat reste identique quel que soit le nombre de cœurs, et une scène à 100 km se joue comme au centre |
| Relevé trop à l'étroit | Entre un mur et un objet mobile, la place du personnage relevé s'écarte du mur, même si elle recouvre l'objet | L'objet peut être poussé, pas le mur |
| Lecture anticipée | La recherche des contacts demande d'avance à la mémoire les objets des paires suivantes | Environ 10 % de temps en moins par pas, même résultat au bit près |
| Repères locaux | `se_ecs::local_origin` : multiple de 1 024 m sur X et Z, le centre du monde à moins de 1 024 m. Marche, véhicules, débris, corps mous, animations et ragdolls calculent en simple précision depuis lui ; `QueryFilter3d::measured_from` interroge le monde dans ce repère | Le même calcul au millimètre partout, sans tout passer en double précision |
| Repère d'un véhicule | Multiple de 16 m, tout près de lui | Il avance de moins d'un millimètre par sous-pas : à 500 m de l'origine, les arrondis s'ajoutaient (2 mm par seconde de virage) |
| Chutes | Un ragdoll garde le repère de son départ | Le changer pendant la chute déplacerait ses os d'un arrondi |
| Sensibilité d'une chute ou d'un choc | À 100 km, la même chute à moins d'un millimètre pendant la première seconde (0,14 mm mesuré, moins d'un micron avant le premier choc), puis les mêmes étapes | Un corps articulé qui heurte un escalier amplifie toute différence, au centre aussi |
| Réseau | Protocole 23 : le reste exact de la position voyage en 12 octets, seulement loin du centre | Aucun octet de plus dans un petit monde |
| Terrain du navigateur | Demandé par `WebSession::wanted_files`, limité au dossier des assets ; la hauteur du serveur sert de sol jusqu'à son arrivée | Même sol que le client de bureau, donc même prédiction |
| Limite connue | Le point d'impact d'un tir et le point visé par une main ou un regard restent en simple précision (4 mm d'écart au plus à 100 km) | Sous l'épaisseur d'une peau ; un seul point, sans accumulation |
| Herbe, vagues et nuages | Numérotés depuis le centre du monde | Une prairie ne change pas de dessin quand on la traverse |
| Composant qui cite une autre entité | Il déclare son lien avec `link_entities` et s'ajoute au test `components_keep_pointing_at_the_same_entity` ; une cible disparue donne `null`, 0 ou sort de la liste | Une scène rechargée renumérote ses entités : sans lien déclaré, le composant désigne un autre objet |
| Scène sans aucun « id » | Un numéro cité est le rang de l'entité dans le fichier, à partir de 1 | C'est ce qu'il valait déjà dans un monde neuf : les scènes écrites à la main continuent de marcher |
| Annulation qui échoue sur un fichier | Elle reste dans la pile au premier échec et en sort au second | Un antivirus libère vite un fichier ; un fichier bloqué pour de bon ne doit pas empêcher d'annuler le reste |
| Vent d'une scène | Limité à 150 m/s par axe, rafales à 3 fois celles du terrain, sources à 200 m/s et 2 km de rayon, quel que soit le chemin (scène, script, MCP) | Au-delà, il n'y a plus de sens physique et tous les objets partent à l'infini |
| Horloge d'un monde restauré | Le tick est écrit dans `world.tick`, à côté de l'instantané | Des composants et des scripts notent des numéros de tick ; un moteur plus ancien relit toujours la même sauvegarde |
| Biens d'un joueur absent | Les joueurs ne sont pas dans l'instantané : après un redémarrage, un logement ou une enchère qui les citait ne désigne plus personne | Leur numéro d'entité change à chaque connexion ; garder l'ancien donnerait le bien à un inconnu. Un lien par compte reste à faire |

## Saisons et cycle de vie (phase 162) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Plantes | Calculées par générations (même espèce, même âge) dans des zones de 64 m ; la place et la robustesse de chacune viennent de la graine | Un million de plantes tient en quelques kilo-octets et chacune reste à sa place |
| Pas de temps | Le jour entier, avec un temps qu'il fait calculé depuis la graine et la date | Une zone quittée puis retrouvée refait exactement les mêmes jours : aucun écart avec un calcul continu |
| Références | Eau et évaporation : FAO-56 ; croissance : lumière captée (Monteith) ; glace : loi de Stefan ; bois : Chave et al. | Lois publiées, ordres de grandeur vérifiables (rendement du maïs, épaisseur de glace) |
| Date et heure | Deux vitesses séparées : `year_minutes` pour les saisons, `day_length` pour le soleil | Une année en dix minutes ne doit pas faire clignoter le jour et la nuit |
| Réglages de départ | Climat tempéré, 15 avril, un jour en 24 minutes ; une scène sans `season_set` ne change pas | Beau et vivant du premier coup, sans toucher aux jeux existants |
| Réseau | `Planting` et `Water` sont connus à toute distance ; les clients reçoivent un état compact par zone, une fois par seconde au plus | Une forêt se voit de loin, et envoyer les plantes une par une serait impossible |
| Année accélérée | La météo reste claire quand un jour dure moins d'une minute, et la neige garde un fondu d'au moins cinq secondes | Sans cela, pluie et neige clignotent |
| Herbe et cultures de loin | Passage direct à l'image, sans maillage simplifié | Des brins regroupés deviennent de grosses lames |
| Glace | Porteuse à partir de 10 cm | Recommandation courante pour une personne à pied |
| Fonte et rivières | `Climate.melt` donne la neige fondue du jour ; elle rejoint les étendues `LiquidFlow` petit à petit pendant la journée (phase 161), et la neige qui tombe n'y ajoute rien | La même eau ne doit pas compter deux fois |

## Incendies de végétation (phases 154 et 162) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Vitesse du feu | Modèle de Rothermel (1972) avec les corrections d'Albini (1976), morts et verts calculés à part, vérifié sur sept combustibles d'Anderson (1982) : 5 % d'écart sur l'herbe, les feuilles et le maquis, 20 % sur des landes vertes, à la limite de s'éteindre | Référence des services forestiers, publiée et libre |
| Forme | Le front est une ellipse allongée par le vent ; le feu passe de case en case (3 m environ) selon la vitesse dans cette direction | Il recule et s'étale comme un vrai, sans dépendre de la grille |
| Sous-bois | Les buissons brûlent, et les conifères laissent un tapis d'aiguilles (300 g/m² par an) | Une futaie propre ne porte qu'un feu bas ; c'est le sous-bois qui mène le feu aux cimes |
| Cimes | Seuil de Van Wagner (1977), puis 3,34 fois la vitesse au sol (Rothermel, 1991) | Un feu de conifères change de nature quand les arbres prennent |
| Arbres | Hauteur roussie (Van Wagner, 1973) et mort selon l'écorce (Ryan et Reinhardt, 1988) ; chacun est tiré avec la graine | Certains survivent, toujours les mêmes d'une partie à l'autre |
| Arbres brûlés | Ils restent debout, noircis, tant que leur génération existe | Une forêt qui disparaît d'un coup ne ressemble à rien |
| Humidité | Celle de l'air et de la température du moment pour ce qui est mort ; l'herbe sèche sur pied quand le sol a perdu plus de la moitié de son eau | La saison et la sécheresse décident du danger, sans réglage |
| Lien avec les objets | Un foyer de végétation est un feu comme un autre pour `se_heat`, et une flamme allume l'herbe à sa portée | Une toile brûle au passage du front, une voiture en feu allume le talus |
| Réseau | Le serveur calcule ; les joueurs reçoivent des foyers de 12 m (`WildfireView`), renvoyés seulement quand ils changent vraiment | Un front de plusieurs centaines de mètres tient dans un paquet, au lieu de milliers de cases |
| Température dehors | Celle du climat ou du ciel vivant quand il y en a un, pour tous les calculs de chaleur | Une seule température dans la scène |
| Limite | Pas de brandons portés par le vent ; le sol sans plantes n'existe qu'entre deux plantations | À faire quand un jeu en aura besoin ; le client navigateur n'affiche pas encore la végétation, donc pas ces feux non plus |

## Véhicules réalistes (phase 118) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Modèle | Fonction pure `se_vehicle::real::step`, la même au serveur, dans la prédiction du conducteur et au banc ; chaque tick de 50 ms est découpé en petits pas | Même résultat partout, au bit près, et une seule physique à vérifier |
| Réglages | Une liste plate de nombres nommés (`RealCarParams`), avec neuf modèles prêts | Une IA ou un débutant change « pression des pneus » sans connaître la structure |
| Arcade ou réaliste | `arcade` de 0 à 1 mélange les deux modèles ; les anciens véhicules gardent leur conduite, mais se percutent aussi au lieu de se traverser | Tout cran intermédiaire existe, et un jeu déjà fait se conduit pareil |
| Références | Arrêt : v² / 2µg, plus la montée en pression des freins. Virage : µg corrigé du transfert de charge et de l'appui | Lois vérifiables sans données propriétaires ; écart admis de 10 % |
| Températures | Calculées dans le véhicule (disque, gomme, air) | La phase 154 apportera la chaleur commune ; elle pourra lire et remplacer ces valeurs |
| Sol | Matière lue sur l'objet touché (couche de terrain, matériau réel), pluie et neige lues dans la météo de la scène, avec effet immédiat | La route mouille dès qu'il pleut ; l'accumulation progressive viendra avec la météo par région |
| Chocs entre véhicules | Impulsion de corps rigides dans le plan de la route, masse et inertie réelles, instant du choc recherché dans le tick, ordre par identifiant ; calcul au serveur seulement | Deux joueurs voient le même choc ; à 100 km/h une voiture avance de 1,4 m par tick et traverserait l'autre sans cette recherche |
| Dégâts | Par côté, selon le changement de vitesse subi ; ils touchent le moteur, la traînée, le parallélisme et les pneus ; réparables, réglables par `damage_rate` | Le joueur sent où il a tapé |
| Aide au clavier | Le braquage est limité à ce que les pneus tiennent (`steer_help`), correcteur de trajectoire coupable | Une touche vaut « tout à fond » : sans aide, une voiture réaliste part en tête-à-queue |
| Camions | Deux essieux ; remorques et essieux multiples en phase 166 | Suffit au critère, et l'attelage est un sujet à part |
| Rallye et piste | Sans ABS ni correcteur de trajectoire | Comme les vraies ; un réglage les remet |

## Lumières réalistes (phase 121) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Types de lampes | Un seul composant `PointLight` avec `kind` (point, projecteur, panneau, tube), au lieu d'un composant par type | Les scènes, scripts et outils existants marchent sans changement ; changer de type garde les réglages |
| Unités | `lumens` pour les lampes, `lux` pour le soleil, en option. 1 unité d'intensité = 100 candelas ; soleil d'intensité 3,4 = 100 000 lux | Les valeurs lues sur un emballage ou une fiche marchent. Deux échelles, car l'exposition est fixe : avec une seule, une ampoule serait invisible en plein jour et le soleil éblouirait |
| Nuages par temps clair | Ciel simple : sous 0,5 de couverture, la lumière suit la part de ciel vraiment voilée par les nuages dessinés (0,2 % à 0,15, la valeur du temps clair) | Le soleil perdait 4 % et le ciel grisait de 15 % sans un nuage visible. À partir de 0,5, rien ne change |
| Grain des reflets en « ultra » | Lissé tant qu'il est fort, sur 6 pixels au plus ; très peu pour un miroir | Un lissage large changeait les petits éclats en étoiles. Écarté : recalculer les miroirs à chaque image (RTX 5070 Ti, 1080p : rien de visible à l'arrêt, 1,6 ms de plus dans la rue mouillée, jusqu'à 3,5 ms devant les boules de métal, mesure peu stable). Reste à faire : une boule chromée dans une pièce éclairée par le jour est encore granuleuse |
| Panneaux et tubes | Cosinus transformés linéairement (Heitz et al., 2016), table calculée par nos soins à partir de notre propre matériau | Reflet juste pour toute rugosité, sans grain ; aucune donnée reprise |
| Profils IES | Tableau de 16 × 64 valeurs par profil, 32 profils au plus par image | Couvre les luminaires courants pour 4 Ko chacun |
| Émission | Un objet lumineux éclaire vraiment son entourage (Lueur, reflets, ultra) ; la surface d'une lampe est vue mais ne compte pas deux fois | Un néon ou une fenêtre éclaire sans réglage |
| Ultra | Lumière de chaque pixel calculée par les mêmes rayons que la référence, un chemin par pixel et par image, puis débruitée | Même calcul des deux côtés : l'écart restant ne vient que du débruitage |
| Haute | Reflets par rayons avec le vrai matériau, Lueur pour l'indirect, occlusion sur la lumière indirecte seulement | L'occlusion assombrissait aussi la lumière directe |
| Verre | Chaque face laisse (1 − reflet) × (1 − opacité) × √couleur, partout : ombres par rayons, carte de teinte du soleil sans ray tracing, fond vu à travers | Même calcul que la référence ; la carte de teinte et la passe de filtre n'existent que si la scène montre du verre |
| Vitre sans épaisseur | En « ultra », le verre d'un maillage ouvert est une feuille : le rayon la traverse sans être dévié, dans les deux sens. Un maillage est ouvert quand la somme de ses aires orientées, ou leur moment, n'est pas celle d'un volume fermé | Les vitres des voitures sont de simples feuilles : prises pour la sortie d'un bloc de verre, elles réfléchissaient tout au-delà de 41°. Le calcul se fait une fois, au chargement, sans chercher les bords |
| Lissage entre images | En ultra, vue immobile : vraie moyenne ; ailleurs, un point très lumineux pèse moins | La moyenne pondérée perdait jusqu'à un quart de la lumière des petites lampes, mais elle évite le scintillement en mouvement |
| Sonde de réflexion | Posée seule hors des objets quand la scène n'en choisit pas la place | Un métal reflétait l'intérieur de l'objet où la sonde tombait |
| Sonde de réflexion et terrain | Chaque modèle garde un relevé de ses sols (65 × 65 points au plus, fait au chargement) ; la sonde posée d'office remonte à 1,50 m au-dessus du sol qui la recouvre | Au milieu de la scène, 1,50 m au-dessus du point le plus bas, elle tombait sous la moindre colline et ne voyait que le ciel : reflets faux. La boîte d'un terrain ne dit pas où est son sol |
| Sondes de Lueur | Place arrondie au quart de voxel ; une sonde à égale distance de deux murs ne bouge pas | Les cartes graphiques ne lisent pas une texture avec la même finesse : une sonde décalée d'un rien voyait d'autres voxels, et la façade changeait de teinte d'une carte à l'autre |
| Cache de lumière de Lueur | Lu à un vingtième de voxel devant la surface touchée par un rayon matériel | Un sol ou un mur aux cotes rondes tombe pile entre deux voxels : la carte graphique choisissait lequel répondait |
| Préréglage bas | Garde sa lumière ambiante uniforme : une pièce fermée et éteinte n'y est pas noire | Aucun calcul d'éclairage indirect sur les petites machines |
| Reflets des surfaces lisses | Tracés à pleine résolution en « haut » (rugosité sous 0,4), environ 180 Mo de plus en 1080p | À demi-résolution, une carrosserie en mouvement se couvre de taches |
| Suivi d'un reflet | Recherche de l'endroit qui montrait le même point, avec la courbure et la vitesse | La distance du point reflété ne suffit que pour un miroir plat |
| Ombre d'un relief simplifié | Départ du rayon décollé de l'écart toléré entre les deux niveaux de détail | Les rayons voient le modèle complet, l'écran le modèle simplifié |
| Reflet des vitres | Un rayon par pixel, pour la vitre la plus proche et de rugosité sous 0,4 ; environ 41 Mo en 1080p, seulement si une vitre est visible. Une vitre vue à moins de 3 m derrière une autre ne reflète rien | L'image d'ambiance, prise ailleurs, donnait un reflet strié et trop clair. Tracer chaque épaisseur de verre coûterait plusieurs fois plus |
| Ombres de nombreuses lampes | En « haut », rayons pour les deux lampes les plus fortes du pixel, carte d'ombre pour les autres (12 lampes au plus) ; 6 faces redessinées par image au lieu de 24 | Sur la carte libre de la démo (76 lampes), un rayon par lampe et par pixel triplait presque le dessin de la scène |
| Diffus des matières rugueuses | Oren-Nayar qui garde l'énergie (Fujii ; Portsmouth, Kutz et Hill, 2025), relief égal au carré de la rugosité, comme celui du reflet. Une matière garde sa couleur : un blanc renvoie toute la lumière | Avec Lambert, une route vue du siège renvoyait 2 mcd/m²/lx, contre 10 à 40 mesurés sur de vraies routes sèches |
| Phares | Intensité, portée et inclinaison inchangées | Elles sont déjà celles de vrais phares : c'est la route qui était trop sombre |
| Carte d'ombre hors de vue | Dessinée une fois, puis refaite seulement quand la caméra peut voir ce qu'elle éclaire | Un passant sous une lampe derrière la caméra faisait redessiner sa carte à chaque image |
| Rebonds | En « haut », premier rebond suivi par pixel (deux rayons à mi-résolution), sondes de Lueur pour les suivants | Des sondes à un mètre l'une de l'autre laissent des taches d'un mètre ; les resserrer coûterait huit fois plus à chaque division par deux |
| Tirages des sondes de Lueur | Une rotation par sonde, tirée d'une suite régulière, au lieu d'une rotation au hasard commune à toutes | Toutes voyaient la tache de soleil la même image, ou aucune : la pièce entière battait |
| Rebonds de la référence | 32 au lieu de 8 | Dans une pièce claire, s'arrêter à huit retirait jusqu'à un cinquième de la lumière |
| Lampe d'intensité 0 | Éteinte, même avec des `lumens` | C'est ce qu'attend un script qui éteint une lampe |
| Copie de wgpu-core | `vendor/wgpu-core` remplace `wgpu-core` 30.0.2 de crates.io ; une seule modification, décrite dans son `LISEZ-MOI.md` | À chaque passe de rayons, wgpu relisait la liste de tous les objets de la scène, un par un, au lieu des maillages différents. Rien ne permet de l'éviter de l'extérieur. Écrit en Rust, licence MIT ou Apache 2.0, compatible avec la nôtre |

## Atelier de véhicules (phase 166) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Plan | Seul le plan (`Design` : famille, aide, usure, pièces) est enregistré et envoyé ; masses, réglages et modèle sont recalculés à l'arrivée | Un même fichier donne le même véhicule partout, et un fichier reste lisible à la main |
| Voitures | Une voiture à quatre roues devient une voiture réaliste (phase 118) aux réglages tirés de ses pièces | Une seule physique de voiture à vérifier |
| Autres familles | Un corps rigide, une force par pièce, et une répartition des commandes entre gouvernes, rotors et propulseurs selon leur place | Un quadrirotor, un avion ou un engin inventé volent sans code particulier |
| Aide | `assist` de 1 à 0 : à 1, l'engin se tient seul (assiette, altitude, équilibre du motard, freinage d'un vaisseau) | Une touche du clavier suffit à un débutant ; à 0, les commandes sont directes |
| Matériaux | Bibliothèque du moteur seulement ; sinon `mass` | Un `.semat` propre au jeu pourrait manquer chez un joueur et changer la masse |
| Usure | Calculée dans le pas de physique, d'après l'usage à pleine charge et la durée de vie de chaque sorte de pièce ; `wear` règle la vitesse (0 : jamais) | Serveur et conducteur voient la même panne au même instant |
| Chocs | Une pièce s'abîme selon sa distance au point d'impact et le changement de vitesse | Le joueur sent où il a tapé |
| Modèle 3D | Chemin `@atelier/<empreinte>` : chaque programme dessine la forme depuis le plan. `vehicle_design` écrit aussi un `.glb`, remplaçable par un vrai modèle | Rien à télécharger quand un véhicule est créé ou changé en pleine partie |
| État envoyé au conducteur | Seules les valeurs non nulles et les pièces abîmées voyagent | Le paquet de conduite est limité à 255 octets ; au-delà, il était tronqué et la prédiction s'arrêtait |
| Anciens véhicules | Ils s'ouvrent et se conduisent comme avant ; la traduction en pièces est un choix (`vehicle_convert`). Le cheval n'est pas concerné | Un jeu déjà fait ne change pas de comportement |
| Banc en Luau | Non proposé : il dure trop longtemps pour un tick de jeu | Il est dans l'éditeur et dans le MCP |
| Limite | 32 pièces, exemplaires symétriques compris | Tient dans l'état envoyé ; les trains et remorques relèvent de la phase 167 |

## Avions et hélicoptères (phase 169) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Ailes | Chaque aile est coupée en tranches ; portance et traînée d'après l'angle, l'allongement, la vitesse et la densité de l'air ; au-delà du décrochage, loi de la plaque plane | La vrille, le roulis et l'effet du souffle naissent du calcul, sans règle écrite pour eux |
| Vitesse de décrochage | `√(2 m g ÷ ρ S Cz max)`, mesurée en vol au banc par l'accélération subie (V ÷ √n) | Un seul chiffre à comparer à la formule, même si l'avion n'est pas en palier parfait |
| Rotors | Théorie de l'élément de pale et du souffle induit, régime calculé d'après son inertie | L'autorotation est le résultat du bilan d'énergie, pas une chute ralentie |
| Panne d'hélicoptère, aide active | Il prend de la vitesse vers l'avant (1,4 fois sa descente à la verticale) puis se cabre avant le sol | C'est la manœuvre réelle ; à la verticale, il touchait à 8 m/s. De 0,8 à 6 tonnes, il touche sous 3 m/s |
| Volets, train, parachute | Une seule commande `config` ; avec l'aide, volets et train se gèrent seuls et le parachute s'ouvre à temps | Huit boutons seulement voyagent sur le réseau, et un débutant n'a rien à apprendre |
| Givre | Il vient de la météo (pluie, brouillard ou neige, sous 0 °C), alourdit la traînée et avance le décrochage ; il fond dans l'air chaud | Le ciel de la scène suffit, rien à régler |
| Vent de travers | Le pilote assisté garde le nez dans l'axe de l'air : l'avion dérive exactement avec la masse d'air | Lutter contre l'air coûtait de la vitesse et faussait la dérive |
| Banc d'un aéronef | Toujours piloté avec l'aide, même si le plan la coupe | Il mesure l'appareil, pas le pilote |
| Souffle des rotors | Ajouté au vent de l'instant (tissus, fumée, objets), absent du vent moyen que lisent les véhicules | Serveur et client ne placent pas les appareils voisins au même endroit au même instant : la prédiction tremblerait |
| Instruments | Affichés au pilote par défaut ; `instruments: false` les cache et `vehicle.instruments` donne les valeurs | Un jeu prêt sans travail, et un tableau de bord à soi si on le veut |
| VR | Pas de touche pour couper le moteur | Plus de bouton libre ; la commande existe au clavier, en Luau et par MCP |

## Texte complet (phase 143) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Bibliothèque | **Parley 0.13** (MIT ou Apache 2.0, tout en Rust), qui s'appuie sur HarfRust pour lier les lettres et sur ICU4X pour couper les lignes | HarfRust seul ne choisit ni les polices, ni le sens de lecture, ni les coupures : il aurait fallu les réécrire |
| Version | 0.13 et non 0.14 | Mêmes HarfRust et Skrifa que l'éditeur (egui) : rien n'est compilé deux fois. Monter les deux ensemble |
| Polices du système | Jamais utilisées | Le même texte s'affiche pareil sur tous les ordinateurs, et les captures restent comparables |
| Dessin des glyphes | `ab_glyph`, comme avant | Parley ne dessine pas ; le rendu des textes latins ne change pas de moteur |
| Polices de secours | Noto Sans Arabic, Hebrew et Devanagari (OFL, 0,8 Mo) en plus de la CJK, intégrées au client | Un projet créé depuis un modèle n'a aucune police : ses textes japonais ou arabes seraient des carrés vides. Coût : 4,2 Mo dans l'exécutable |
| Balises | Crochets (`[b]`, `[color=#…]`, `[icon=…]`), seulement si `rich` est vrai | Lisibles dans un JSON, et le message d'un joueur n'est jamais interprété |
| Sens de lecture | Miroir appliqué au moment du dessin, d'après la langue du jeu | Les écrans `.seui` n'ont rien à prévoir ; les images et les textes ne sont pas retournés |
| HUD (`UiLabel`) et chat | Pas mis en miroir | Leur position est choisie par le jeu |
| Options d'un `choice` | Non traduites par `@clé` | Leur libellé est aussi leur valeur enregistrée |
| Chiffres | 0 à 9 dans toutes les langues ; groupes indiens en hindi (12,34,567) | Usage courant à l'écran et polices plus légères |
| Traductions arabe, hébreu, hindi | Écrites par l'IA | À faire relire par un locuteur ; chaque jeu peut les remplacer |

## Interface vivante (phase 144) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Fond de la carte | Dessiné une fois d'après la scène (sols, bâtiments, eau, terrain), sur un autre fil, et refait seulement quand le décor change | Rien à fournir pour un débutant, et presque rien par image. Une deuxième caméra vue de dessus redessinerait toute la scène à chaque image |
| Jeu qui connaît mieux son monde | Il donne son fond (`world_map::set_ground`) et le joueur suivi (`set_focus`) | La ville de démo dessine ses rues et ses parcs d'après son plan |
| Orientation | Le nord est l'axe −Z ; la minimap tourne avec la caméra, la grande carte garde le nord en haut | Usage courant des jeux en monde ouvert ; réglable par `rotate` |
| Panneaux 3D | Dessinés après la mise à l'échelle et les effets, avec le test de profondeur de la scène | Le texte reste net et garde ses couleurs. Conséquence : ils ne reçoivent ni lumière ni ombre, et n'apparaissent pas dans les reflets |
| Image d'un panneau | Refaite seulement quand son contenu change | Un écran immobile ne coûte qu'un rectangle |
| Thème | Un fichier `ui/theme.toml` : une base livrée et les couleurs à remplacer | Un jeu change d'allure sans toucher à ses écrans |
| Contraste | Seuil WCAG AA (4,5) : signalé, jamais imposé | L'auteur garde la main ; le joueur a le contraste élevé |
| Transition par défaut | Fondu de 0,16 s, qui ne bloque jamais les entrées | Un menu doit répondre tout de suite |
| Mouvement réduit | Coupe les transitions et le flou de mouvement | Les deux causes de gêne que l'interface et le rendu ajoutent d'eux-mêmes |
| Coût | Calcul mesuré sur le HUD complet, minimap et cent repères : 0,37 ms par image sans optimisation du compilateur | Critère de la phase : moins de 1 ms par image. Le dessin par la carte graphique reste à mesurer sur le PC fixe |
| Hors de cette phase | Lecteur d'écran, maintenir ou basculer, alerte de flashs | Phase 165 |

## Débit des apparitions et anti-triche (chasse aux bugs) — 2026-12-22

| Sujet | Choix | Raison |
|---|---|---|
| Apparitions en ligne | Compte à part : un quart des octets libres du tick (trois quarts au-delà de 100 en attente), lots d'environ 1 200 octets | Une apparition par tick, même en dette, privait les positions de débit pendant 10 s |
| Lot parti avec le véhicule qu'on conduit | Complété par ce qui est tout près, même si le lot précédent n'est pas remboursé (2 janvier 2027) | Seul, il laissait 5 000 octets de dette : la voiture d'un autre joueur, à 4 m, restait invisible plus de 4 s |
| Octets libres que personne n'utilise | Ils remboursent le lot précédent | Loin de toute foule, le lot suivant part trois fois plus tôt, sans dépasser le budget |
| Dette de débit | Une seconde de budget au plus, et un quart du tick toujours gardé pour les positions | Un afflux de mises à jour ne doit jamais figer le monde |
| Vitesse contrôlée par l'anti-triche | Le trajet marché par le joueur ; portée, poussée et chute sont retirées, un joueur conduit par une animation n'est pas suivi | Le serveur décide de ces mouvements, le joueur n'y peut rien |
| Joueur téléporté par le jeu | Tout déplacement fait pendant la logique du serveur (scripts, physique) ou par un appel MCP est retiré de la même façon | Une mesure d'ensemble couvre toutes les fonctions Luau, présentes et à venir ; un joueur ne passe jamais par là |
| Tracé d'un circuit | 30 km au plus, points à moins de 50 km du centre, 4 à 40 m de large, dévers de 45° au plus | La route est échantillonnée tous les quelques mètres : un point à un milliard de mètres épuisait la mémoire |
| Taille d'une forme physique | 1 000 km au plus par dimension, refusée à la lecture | Au-delà, les calculs de Rapier débordent et la physique de tout le monde s'arrête |

## Déplacer un objet dans une grande scène 3D (suite des phases 65 et 146)

| Sujet | Décision | Raison |
|---|---|---|
| Structure de rayons | Le partage entre décor et objets mobiles se fait objet par objet, par empreinte, et non plus par modèle | Dans l'éditeur, déplacer un cube faisait passer tous les cubes parmi les mobiles, refaits à chaque image |
| Objets nouveaux | Jusqu'à 64 à la fois, ils entrent parmi les mobiles ; au-delà, le décor est refait avec eux ; un mobile immobile pendant 600 images rejoint le décor | Poser un objet ne coûte pas une reconstruction, charger une cellule n'encombre pas les mobiles |
| Liste des modèles dans la fenêtre du jeu | L'image montrée prend la liste à la scène au lieu de la copier ; les images intermédiaires de la phase 122 la déplacent, puis elle est remise en place au bit près et rendue. Un numéro de révision empêche une liste plus ancienne de resservir | Sans cela, une scène de 100 000 objets immobiles était relue et recopiée à chaque image |
| Champ de Lueur | Seule la boîte qui contient l'ancienne et la nouvelle place des objets changés est effacée puis réassemblée ; tout est refait au-delà de 256 changements, pour une image isolée, ou si le dernier assemblage a manqué de place | Résultat identique au bit près à une reconstruction complète (test `partial_updates_give_the_same_field_as_a_full_build`) |

## Accessibilité complète (phase 165) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Lecteur d'écran | AccessKit (`accesskit`, `accesskit_winit`), nouvelle dépendance | Écrit en Rust, déjà utilisé par egui, et relié à Windows, macOS et Linux. Aucune brique non Rust ajoutée |
| Mise en route | Le lecteur est servi dès que le système le demande ; aucun réglage | Une personne aveugle ne peut pas chercher une option qu'elle ne voit pas |
| Nom d'un contrôle sans nom | Le texte qui le précède ; le titre d'un écran est son plus grand texte | Les jeux existants sont lisibles à l'oreille sans modification |
| Aides aux commandes | Appliquées avant la lecture des actions ; les scripts ne changent pas | Tout jeu en profite, même s'il n'y a pas pensé |
| Défauts | Toutes les aides sont coupées ; un jeu donne les siennes dans `[assist]` d'`input.toml`, puis le joueur choisit | Le jeu normal ne change pas |
| Vitesse du jeu | 30 à 100 %, en solo seulement | En ligne, le serveur garde le même temps pour tous |
| Flashs | Seuil WCAG 2.3.1 : plus de trois par seconde, sur une grande partie de l'image | Règle publique, celle des sites web |
| Vérification | Elle signale et explique, sans bloquer le build | L'auteur garde la main |
| Fond des textes `UiLabel` | Opacité 0,94 au lieu de 0,72 | À 0,72, un texte blanc devant un décor blanc tombait à 3,1 de contraste pour 4,5 demandés |
| Reste à faire | Essai par une personne non-voyante sous Windows | Aucun test automatique ne le remplace ; la phase reste ouverte |

## Outils pour les créateurs (phase 164)

| Sujet | Décision | Raison |
|---|---|---|
| Accord | Deux cases décochées (plantages, statistiques), refus aussi visible que l'accord, question posée une fois, changement d'avis par l'action `privacy` | RGPD : un accord est libre, précis et réversible |
| Refus | Aucune connexion ouverte et rien d'écrit dans la file d'envoi, vérifié par un faux serveur qui compte les connexions | C'est la seule preuve qui vaille |
| Données | Numéro au hasard, début arrondi à l'heure, noms de dossiers personnels retirés, derniers messages du jeu jamais envoyés | Le journal peut contenir une discussion |
| Adresses | `https` obligatoire hors de la machine, aucune redirection suivie | L'accord donné pour un serveur ne vaut pas pour un autre |
| Fiche de plantage | Empreinte : fichier, fonction et forme du message ; la ligne n'y entre que si la fonction est inconnue | Un bug garde sa fiche quand le fichier bouge un peu |
| Niveau abandonné | Dernier niveau d'un joueur qui n'est pas revenu depuis 7 jours (réglable) | Un joueur qui dort n'a pas abandonné |
| Hébergement | Programme `se_creator` à part, fichiers lisibles, ou routes ajoutées au portail si son dossier contient `createurs/` | Le créateur reste maître des données ; un portail déjà en ligne ne change pas |
| Jeton du créateur | Dans le dossier de l'utilisateur, jamais dans le `.seproj`, masqué dans le journal IA | Un projet partagé n'ouvre pas le tableau de bord |
| Serveur d'essai | Port 7950 de `127.0.0.1`, relancé tout seul à la lecture des chiffres | Essayer sans rien publier |
| Parties en ligne | Compte sans e-mail, relié à un autre PC par un code de huit lettres valable dix minutes et une seule fois ; code saisi à l'écran lettre par lettre | Aucune donnée personnelle ; marche à la manette |
| Conflit | Rien n'est écrasé : garder celle de ce PC, celle en ligne, ou les deux | Le joueur seul sait laquelle compte |
| Contenu d'une partie | Toute la scène et l'état des scripts, au tick suivant l'appel | L'état vit dans l'ECS : rien à lister pour un débutant |
| Multijoueur | `save.*` refusé sur un serveur et en ligne ; l'accord est demandé aussi en rejoignant une partie, et la réponse vaut pour le solo ; `/vieprivee` dans le chat rouvre l'écran ; ni robot, ni casque VR | Les personnages y sont gardés par la persistance du serveur ; un jeu en ligne n'a pas toujours de menu de pause |

## Parcours d'un débutant (décembre 2026)

| Sujet | Décision | Raison |
|---|---|---|
| Changement de scène | Au début du tick suivant, entités à garder données par le script | Les scripts du tick finissent sur la scène qu'ils connaissent ; aucun état caché |
| En ligne | `scene.load` et `scene.restart` refusés | Tous les joueurs partagent la scène du serveur |
| Fichier manquant | Dessin rose vif et une seule erreur, au lieu d'une image noire | Une faute de frappe ne doit pas cacher le reste du jeu |
| Paramètre inconnu | L'outil MCP s'exécute et le signale | Refuser casserait les clients qui envoient des champs en plus |
| Texte sombre | Bords renforcés (`1 - (1 - a)^2,2`) quand l'encre est sombre | Le mélange se fait en lumière linéaire : sans cela, le noir sur clair pâlit et maigrit |
| Règles en ligne | `read_script` et `write_script` acceptent `resources/<nom>/server/…` dans l'éditeur | Le serveur recharge ces fichiers à chaud ; un seul outil à connaître |
| Export | Un script qui appelle `scene.load` fait garder toutes les scènes | Le nom du niveau est souvent calculé |
| Nom d'une entité à la place de son numéro | Accepté s'il est unique ; sinon l'erreur donne les numéros | On pense à « Boulangerie », pas à « 27 » ; choisir au hasard entre deux serait pire que refuser |
| Nom inconnu dans un script | Signalé, le script est quand même écrit et chargé ; rien n'est dit dans le doute | Une fausse alerte ferait perdre confiance, et un nom peut venir d'un mod |
| Couleur en toutes lettres | Convertie à la lecture du composant, en lumière linéaire sauf `UiLabel` et `MapMarker` ; la liste de nombres reste le format gardé | La couleur vue est celle du code donné, et les fichiers enregistrés ne changent pas |
| Jeu solo passé en ligne | Une scène à part, sans héros, caméra ni scripts, et des règles serveur à compléter ; les scripts solo sont listés, pas traduits | Le serveur décide de tout : un script qui lit le clavier n'y a pas de sens, et le traduire à moitié tromperait |
| Jeu compilé passé en ligne | Rejoint le serveur directement ; `keep_solo` garde la partie solo derrière un bouton `online` | Sans bouton à l'écran, un débutant ne trouverait pas sa partie en ligne |
| Ordre des images 2D | `Sprite.layer`, entier, puis ordre de la scène ; une tilemap est au plan 0 | L'ordre de création seul obligeait à recréer les objets |
| Recherche par nom | `world.find` rend la première entité, `world.find_all` accepte un numéro à la fin du nom | C'est ainsi que l'éditeur nomme les copies |
| Composant inconnu | Liste complète jusqu'à 100 noms, puis noms proches et renvoi à `describe_component` | Au-delà, le nom utile se noie |
| Jeton de session | Jamais affiché | Il suffit pour prendre la place d'un joueur, et une console se filme |
| Étoiles | Première à 5° sous l'horizon, toutes à 14° | C'est ce qu'on voit à l'œil nu : elles étaient là avant le coucher du soleil |

## Joueur modifié qui envoie sans arrêt (chasse aux bugs) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Voix | 55 trames par seconde et par orateur, une demi-seconde d'avance ; le reste est oublié et compté (`flooded`) | Chaque trame part vers tous ceux qui entendent : 7 000 trames par seconde arrivaient chez le voisin |
| Tir refusé | Réponse au seul tireur | Diffusé sur le canal fiable, il remplissait celui des voisins jusqu'à les déconnecter |
| Messages fiables | 64 lus par tick et par joueur, 16 tirs ; les suivants attendent dans son canal | La mémoire du canal est bornée : seul celui qui inonde est déconnecté |
| Signalements | 5 par joueur en 5 minutes, 2 000 gardés | Un joueur ne doit pas enterrer les signalements des autres |
| Joueur muet | Son micro est coupé aussi | Une sanction qui se contourne par la voix ne sert à rien |
| Appel vocal | Il sonne 30 secondes ; la ligne ne s'ouvre que si l'autre rappelle (`/call`), `/hangup` refuse ; un bot décroche seul | Personne ne doit entendre un joueur qui n'a pas répondu |
| Journal des joueurs partagé | Verrou de fichier (`players.lock`) ; un second serveur dans le même dossier s'arrête avec un message | Chacun réécrivait le fichier de l'autre |
| Donnée de joueur illisible | Rendue telle quelle à la sauvegarde, tant que le jeu n'en écrit pas une nouvelle | Un composant changé par une mise à jour ne doit pas vider les poches |
| Journal du serveur | 40 lignes par joueur toutes les 10 secondes, sans caractère de contrôle | Sinon il remplit le disque ou fabrique de fausses lignes |

## Tests de main non refaits quand le contenu est déjà testé — 2026-12-22

| Sujet | Choix | Raison |
|---|---|---|
| Fusion d'un lot dans `main` | « Clippy et tests » sauté si `main` a le même arbre git que la PR d'intégration, dont la CI est réussie | Même contenu, même machine : 30 minutes de PC fixe pour le même résultat |
| En cas de doute | La CI complète tourne (contenu différent, `main` avancé entre-temps, autre branche, dépôt dérivé, API muette) | Un contrôle qui se trompe doit coûter du temps, jamais laisser passer un défaut |
| Toujours refaits | Format, audit des failles, client navigateur | Courts, et une faille peut être publiée entre-temps |

## Heure du jeu et foules — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Une seule heure | Quand la scène a un ciel (`Environment`), `DayCycle` suit son heure et sa durée du jour ; `survival.set_time` règle les deux. Sans ciel (2D), `DayCycle` tourne seul | Deux horloges se contredisaient à l'écran |
| Soleil figé (`day_length` 0) | L'heure reste, les jours passent quand même (un jour toutes les `DayCycle.day_length` secondes) | Une alerte ou un deuil comptés en heures doivent finir |
| `crowd_spawn` | Les clips de repos, marche et course sont reconnus à leur nom (français ou anglais) ; sans clip de marche, le PNJ reste une figurine teintée | Aucun réglage à faire pour un modèle importé |
| `crowd_spawn_unique` | Avec un navmesh : `NavAgent` et `NavWander` ; sans navmesh : boucles `Stroll`, comme avant | Une foule de décor marche tout de suite, une vraie ville a des passants qui contournent les murs |

## Motos et engins terrestres (phase 167) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Moto et vélo | L'inclinaison est un vrai angle de chute : le pilote contre-braque pour la tenir. La direction du clavier demande un virage, pas un angle de guidon | Une moto dont on tourne le guidon tombe de l'autre côté ; aucun débutant ne la conduirait |
| Angle à 15 m/s sur 30 m | 37,4° pour la ligne qui va du sol au centre de gravité de l'ensemble ; le cadre penche de 1 à 3° de plus (largeur du pneu), moins si le pilote se déhanche | C'est ce que l'on mesure sur une vraie moto |
| Remorque | Articulée au crochet, un angle et une vitesse par remorque ; stabilité calculée par linéarisation, retrouvée par la simulation | La vitesse où elle se met à osciller est annoncée avant l'essai |
| Remorques et murs | Une remorque bute contre les murs et retient le véhicule qui la tire. Contact résolu tour à tour avec les attelages (8 passes), seulement quand un mur est à portée ; disques de la largeur de la remorque, plus un petit à chaque coin | Mesuré : au plus 9 cm dans un mur à 108 km/h, 5 cm en coupant un angle avec une semi-remorque. Sans mur, le calcul est le même qu'avant |
| Butée d'attelage | L'attelage bute à 25° en montant ou en descendant, par un ressort amorti ; rien ne change en dessous | Sans butée, un choc à 108 km/h pliait l'ensemble en V et laissait la voiture debout sur le nez pendant dix secondes. La norme des boules demande 20° au moins |
| Train | Une abscisse et une vitesse sur la voie pour toute la rame ; attelages rigides ; freinage limité par l'adhérence acier sur acier (0,15) et par la propagation de l'air dans la conduite | La distance d'arrêt d'un train vient de là, pas du jeu des attelages |
| Voie | `RailTrack` : une suite de points, lissée ; un train créé loin de toute voie reçoit un ovale | Une phrase suffit pour voir rouler un train |
| Aiguillages | Trouvés par la forme : un bout de voie posé dans l'alignement d'une autre s'y raccorde. Le conducteur choisit en braquant, sinon le train suit l'aiguille posée. Quatre aiguillages au plus sous un même train quand il recule ; prise en talon, l'aiguille laisse passer sans se déplacer | Rien à relier à la main ; le choix du conducteur est prédit chez lui comme au serveur |
| Envoi des voies | Marqueur `Everywhere` : connu de tous les joueurs, quelle que soit la distance | Le premier point d'une ligne peut être à 2 km du train |
| Engins de chantier | Vérins à force constante (pression maximale fois surface) ; la charge maximale et le basculement en découlent | Un vérin cale quand le poids dépasse sa force, et l'engin peut basculer avant |
| Puissance des vérins | La somme des pressions fois débits reste sous 80 % de la puissance du moteur (pompe et pertes) : chargés ou menés ensemble, les vérins ralentissent. Sans moteur, les clapets tiennent la pose. Le réseau de `se_gas` n'est pas utilisé : l'huile ne se comprime presque pas, son circuit se résout en une division | C'est le limiteur de puissance des vraies pelles ; un débit fixe leur donnait 380 kW de vérins pour 118 kW de moteur |
| Creuser | Effort de coupe de Reece et McKyes, enfoncement selon la portance théorique : trop profond, le vérin cale. La terre passe du terrain (`TerrainWear`, phase 161) au godet ou devant la lame, puis revient au sol, au volume près ; même masse volumique (1 650 kg/m³) pour tous les sols dans le godet, sans foisonnement. Roche et route ne se creusent pas ; il faut un terrain, pas un simple sol plat | Le conducteur prédit sa charge avec la même fonction que le serveur : aucune correction. Vidée hors d'un terrain (sur un toit, un camion), la terre disparaît |
| Outil au bout du bras | Réglage `tool` de la pièce `arm` : 0 rien, 1 godet, 2 lame ; volume tiré des dimensions, sens d'ouverture tiré de la pose | Rien d'autre à régler pour un débutant |
| Parties mobiles | Remorques, wagons, tourelle et bras sont dessinés par chaque programme depuis l'état du véhicule : aucune entité envoyée en plus | Un train de 20 wagons ne coûte que deux nombres par tick |
| État du conducteur | Paquet porté de 255 à 512 octets | Remorques et bras s'y ajoutent sans être tronqués |
| Vent | Poussée de face et de travers sur les deux-roues ; le pilote se penche contre le vent | Une rafale de travers déporte une moto bien avant un camion |
| Vent sur les remorques et les trains | L'air de la marche et le vent s'ajoutent, et poussent au milieu du flanc : la remorque penche, se met de biais, puis se couche ; un wagon verse quand vent et force centrifuge l'emportent sur son poids fois la demi-voie. Vent moyen du lieu, sans rafales, comme pour les autres véhicules. `vehicle_trailers` annonce le vent qui les couche (`overturn_wind_kmh`) | Un fourgon vide se couche par un vent qu'un fourgon chargé ne sent pas ; la formule annoncée et la simulation concordent à 4 % près pour les trains |

## Lumière optimisée à fond (phase 151) — 2026-12-22

| Sujet | Choix | Raison |
|---|---|---|
| Mesure | Banc `banc_ecart_lumiere` : écart à la référence à l'arrêt, écart à l'arrivée d'un trajet de 32 images, grain entre deux trajets, temps GPU par passe | Une caméra immobile ne montre ni traînée ni scintillement |
| Images de référence | 4096 tirages au moins | Avec 1024, le grain de la référence cache des écarts de 0,002 |
| Éclairage ordinaire en ultra | Coupé quand les rayons connaissent toute la scène, remis dès qu'un personnage, de l'herbe, de l'eau ou une particule apparaît | Chacun de ses pixels serait remplacé |
| Tirages | Suite de Sobol mélangée par arbre (Owen, Burley 2020), un rang par pixel et par tirage réellement fait | Sans ce rang, un pixel éclairé une image sur deux ne verrait que la moitié des directions |
| Cache de lumière | Table de hachage du monde (Binder 2019, Gautron 2020), lue à partir du deuxième rebond (le premier, lu dans le cache, faussait les murs : une case oublie d'où elle est regardée), sur les surfaces rugueuses non métalliques et loin du point précédent ; un chemin sur huit continue pour la tenir à jour ; un quart de la table est rangé à chaque image | Un chemin s'arrête sur une moyenne déjà connue : moins de rayons et moins de grain |
| Pixels à tour de rôle | Un pixel n'est sauté que si sa moyenne a au moins 8 tirages et un grain relatif sous 60 % | Sauter la moitié des pixels sans condition augmentait l'écart en mouvement ; un seuil de 12 % ne saute presque rien et rendait la rue de nuit deux fois plus lente ; à 35 %, la rue et la salle des lampes coûtent 5 ms de plus pour 0,001 à 0,002 d'écart en moins en mouvement |
| Ombre d'un objet qui bouge | Quand un objet bouge, la moyenne gardée est ramenée dans ce que permettent les 25 tirages voisins de l'image, puis pèse 6 tirages au plus | Le sol, lui, ne bouge pas : l'ombre y restait plusieurs images. Rien à payer dans une scène immobile |
| Historique en mouvement | Relu avec les poids de Catmull-Rom, borné aux quatre pixels voisins | La moyenne simple de quatre pixels floutait un peu plus ombres et reflets à chaque image |
| Tirage des sources | Arbre de boîtes descendu selon puissance / distance² (Conty Estevez et Kulla 2018), pour les objets lumineux et, au-delà de 64, pour les lampes | Tirée au hasard parmi des centaines, une lampe est presque toujours trop loin pour compter |
| Filtre spatial | 25 voisins aux deux premiers passages, 9 aux trois suivants ; un pixel au grain sous 2 % n'est plus lissé | Presque deux fois moins de lectures, écart à la référence inchangé |
| Réemploi des tirages (`path_reuse`) | Écrit (réservoirs, Bitterli 2020, Ouyang 2021), mais coupé par défaut | La moyenne reste juste, mais des pixels voisins qui partagent le même point ont le même grain : le débruitage ne sait plus l'effacer. Sur RTX, écart identique et coût de −12 % à +13 % |
| Réglages | `path_skip_covered`, `path_stratified`, `path_adaptive`, `path_cache`, `path_guided` et `path_reuse` dans `ray_tracing`, tous actifs par défaut sauf le dernier | Chaque technique se coupe seule pour mesurer son gain |

## Bateaux et sous-marins (phase 168) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Flottaison | La coque est un maillage fermé ; la pression de l'eau est sommée sur chaque triangle mouillé, coupé par la surface | Tirant d'eau, stabilité et chavirement en sortent sans réglage |
| Résistance | Frottement (ligne ITTC 1957) et vagues selon la vitesse rapportée à la longueur | Une coque courte bute sur sa propre vague, comme en vrai |
| Compartiments | Six au plus pour tout le véhicule ; l'eau entre par la loi de Torricelli et court du côté bas | Tient dans l'état envoyé au conducteur ; l'eau libre fait chavirer |
| Moteur noyé | Il s'arrête quand l'eau embarquée dépasse 60 % du volume de la coque | Pas de circuit d'admission à décrire |
| Air comprimé | Chasser l'eau en coûte plus en profondeur (Boyle et Mariotte) ; les petites corrections passent par la pompe | Un sous-marin qui plonge et remonte sans cesse finit à court d'air |
| Rupture de coque | Pression de flambage d'un tube raidi, d'après l'épaisseur, la matière et l'écart des couples | La profondeur limite est connue avant de plonger |
| Sillage | Ondes stationnaires de Kelvin, calculées une fois dans une table de huit tailles, puis posées derrière chaque bateau et courbées avec sa route | Le bon angle sans simuler la mer ; le serveur et l'image lisent la même hauteur |
| Coque rapide | Au-delà d'un nombre de Froude de 0,5, l'eau porte le fond de la coque (pente de portance tirée des essais de Savitsky) : elle se soulève, se mouille moins et va plus vite | Un hors-bord de 150 ch atteint 96 km/h, comme en vrai ; sans portance, un bateau puissant se retournait |
| Dérapage de côté | La même portance soulève le fond en V d'une coque qui part en travers, abordée ou en tête-à-queue | Un bateau de 6 m abordé à l'arrêt gîte de 31° au plus et se redresse ; sans elle, il trébuchait sur son flanc et se retournait dès 8 m/s. De plein fouet à vitesse de course, ou poussé longtemps par le travers les deux moteurs à fond, il chavire toujours |
| Hélice marine | Poussée limitée à 60 kPa par surface de disque (cavitation) ; une vitesse demandée trop haute agrandit d'abord l'hélice | La puissance seule ne donne pas n'importe quelle vitesse |
| Aide à la barre | Elle lève le pied quand le nez monte trop, et limite un virage à 0,8 g | Un débutant ne se retourne pas en eau calme ; à 200 km/h dans le clapot, un virage serré reste dangereux |
| Coût d'une coque | Faces calculées par paquets de huit, voiles réglées une fois par pas, coques sautées quand on n'essaie que les commandes. 100 véhicules dans la houle, par tick, dans un conteneur : 5,4 ms pour des bateaux, 9,4 pour des voiliers, 12,4 pour des sous-marins (19 à 38 avant ce travail) | Après 10 000 ticks, la hauteur sur l'eau est la même à 0,03 mm près |
| Limite du sillage | Huit dessinés par étendue d'eau, les plus proches de la caméra ; eau profonde seulement | Coût borné ; près du bord, l'angle réel s'ouvre davantage |
| Eau qui coule (161) | Un sillage n'y est pas dessiné | Cette eau fait déjà ses propres vagues autour des corps |
| Sonar | Équation du sonar, à la demande, sans composant répliqué ; le relief du fond cache, pas les autres coques | Rien ne coûte tant que personne n'écoute |
| Sonar hors de l'eau | Réponse vide avec `under_water: false`, et non une erreur | Un script qui écoute à chaque tick ne remplit pas la console |

## Demandes de débutant pour les courses et les véhicules (chasse aux bugs) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Demande impossible | Le jeu est créé quand même, et `notes` dit ce qui n'est pas suivi | Un débutant croit que sa demande est faite si rien ne le contredit |
| « Une voiture rouge » dans une course | Décrit la voiture du joueur, ne fixe pas la grille à une voiture | Le nombre se dit en chiffre, au pluriel ou en adversaires |
| Places en ligne | Jamais plus que de voitures ; un joueur annoncé ajoute la sienne | Sans voiture, il restait à pied |
| Changement de mode | Adversaires ajoutés s'il n'y en avait pas, police pour une poursuite ; un modèle du projet reste | Une course sans adversaires n'est pas ce qui est demandé |
| Titre donné d'office | Suit le mode et le paysage ; un titre choisi ne bouge pas | « Grand Prix de l'île » dans une ville |
| Couleur d'un véhicule assemblé | Champ `color` du plan, absent du fichier s'il est vide | Les fichiers existants ne changent pas |
| Chaleur d'un grand pneu | Surface à l'air et masse de gomme suivent le carré du rayon au-delà de 0,36 m ; les voitures ne changent pas | Avec les valeurs d'un pneu de voiture, 10 tonnes par roue le faisaient éclater en 20 s |
| Rejoindre une course | Route, décor, sol et sons fabriqués sur un autre fil ; le compteur et les sons attendent la route ; une course retouchée en direct garde l'ancienne route jusque-là | Tout tenait dans une seule image, figée environ une seconde |
| Image figée | 250 ms de silence comptées au plus par image ; un serveur vraiment muet est vu en 3 s | Le gel vient de la machine du joueur, pas du serveur |

## Courses de motos et de bateaux — 2026-12-22
| Sujet | Décision | Raison |
|---|---|---|
| Physique | Motos de la phase 167 et bateaux de la phase 168, sans modèle simplifié pour la course | Ce que l'on apprend dans la course vaut dans tout le moteur |
| Grille mélangée | Motos et voitures ensemble ; les bateaux entre eux | Une route et un plan d'eau ne se partagent pas |
| Passer de la terre à l'eau | Tous les véhicules suivent celui du joueur ; le tracé est gardé s'il reste praticable, sinon refait | « Finalement, des bateaux » doit suffire |
| Circuit sur l'eau | 26 m de large, bouées rouges à gauche et vertes à droite, boudin flottant si les barrières sont demandées | Un bateau dérape et réagit tard ; les couleurs sont celles du balisage vu en remontant un chenal |
| Freinage en virage | La part de freinage et d'accélération baisse avec l'inclinaison (ABS et antipatinage de virage) | Au clavier, freiner est tout ou rien : toute moto se couchait en une seconde |
| Pilotes | À moto et en bateau, chacun garde son côté de la grille et laisse plus de marge ; un bateau garde les gaz en virage | Une moto touchée tombe ; un choc de côté retourne un hors-bord ; sans hélice qui pousse, il ne tourne plus |
| Bateau retourné | Remis à flot au bout de 2 s, pour le joueur comme pour l'IA | Il ne se redresse pas tout seul |
| Moto tombée | Se relève d'un coup de gaz ; l'écran le dit | Le joueur garde la main, sans touche à apprendre |
| Voilier, camion, avion | Pas dans les courses ; `notes` le dit et le jeu prend le plus proche | Régate à la voile et course en l'air demandent d'autres règles |

## Démarrage et ombres (décembre 2026)

| Sujet | Choix | Pourquoi |
|---|---|---|
| Pipelines de la première image | Les plus longs (matières, captures de sondes, foules, liquides) se créent à leur première utilisation (`Later`) ; ceux qu'elle n'a pas demandés suivent sur un quart des cœurs, 4 au plus | La première image attendait 141 pipelines, dont 24 variantes de matières qui prenaient 80 % du temps |
| Objet d'un genre nouveau dans les premières secondes | L'image attend son pipeline s'il n'est pas encore prêt, et le profil compte la saccade | Un écran de chargement qui veut l'éviter appelle `prepare_pipelines` |
| Cache de pipelines sur disque | Non : `create_pipeline_cache` est `unsafe` dans wgpu, et le pilote garde déjà les siens | L'interdiction d'`unsafe` vaut plus que ce gain |
| Barre d'attente | Aussi sur ordinateur (elle était réservée aux téléphones) | Une fenêtre figée passe pour un jeu planté |
| Marge des ombres du soleil | Chaque échantillon est comparé au plan de la surface ; il ne reste que 1 cm de marge, plus un décalage qui suit l'inclinaison | L'ancienne marge, en texels, décollait l'ombre des pieds. Le plan ne sert que du côté qui remonte vers le soleil : prolongé de l'autre côté, il passait sous le sol et noircissait le bas des murs |
| Tranches des murs du kit de ville | 3 cm derrière la façade, sous les languettes qui ferment la jointure | À 2 mm, la profondeur ne les séparait plus de la façade à 50 m |
| Modèles du kit de ville déjà écrits dans un projet | Gardés tels quels ; les supprimer pour recevoir les nouveaux murs | Un créateur a pu les retoucher |

## Effondrement et fracture réels (phase 160) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Calcul d'un bâtiment | Chaque élément est découpé en blocs rigides reliés par la raideur réelle de la matière (Kawai, 1978) ; l'équilibre est résolu exactement, puis ce qui dépasse sa limite cède et l'effort passe aux voisins | Une poutre suit la théorie des poutres : elle casse à la charge de la formule, sans points de vie |
| Ce que porte une section | Matière fragile : `M = f·I/c` ; métal : moment plastique puis rotation ; béton armé : armatures en flexion, cisaillement de l'ACI 318, rotation limitée par l'EN 1992-1-1 ; poteau : flambement d'Euler et de Rankine | Formules publiées, une par façon de céder |
| Appui perdu d'un coup | L'effort dépasse le nouvel équilibre de 85 % | Une charge lâchée d'un coup compte presque double ; 2 sans amortissement, ici 5 % |
| Immeuble par défaut | Poteaux, poutres et dalles préfabriqués, peu liés (`tie`) ; `cast: true` pour un béton coulé d'un seul tenant | Un immeuble coulé retient une bonne part de ses étages quand deux poteaux manquent ; le préfabriqué montre un effondrement local net |
| Découpe | Verre : éclats en rayons ; bois : échardes le long des fibres ; béton, pierre, brique : blocs ; métal : il plie, puis se rompt en tronçons | Chaque matière se reconnaît à sa cassure |
| Explosions | Un seul outil, `gas_blast` (phase 156) : son onde pousse chaque face selon l'angle et la distance, en tenant compte de la durée du choc et de la période de l'élément | Deux outils d'explosion auraient donné deux résultats |
| Souffle et inertie | Pendant l'onde, chaque masse résiste aussi par son inertie (`m·(2π/3T)²`), et un appui posé ne glisse que si l'élan reçu l'emporte sur le frottement. Le souffle reste appliqué jusqu'à ce que l'équilibre soit trouvé | Traité comme une poussée continue d'un tick, il renversait un abri avec 1 kg de TNT et l'épargnait avec 10 |
| Feu | La résistance d'un élément est multipliée par `Heat.strength` (phase 154) | Un poteau d'acier de 4 cm porté à 1 000 °C lâche sa dalle quand la chaleur a gagné le cœur, en moins d'une minute |
| Véhicules | Un corps qui heurte un élément passe par le choc de la phase 119 ; la matière dit s'il tient, plie ou casse | Rien de propre aux voitures : un rocher ou un avion fait de même |
| Élan d'une voiture | Ce que l'élément absorbe avant de céder est rendu au véhicule (`Physics3d::give_reaction`), qui frappe avec la masse de son modèle | Une voiture traversait un poteau sans ralentir, et un camion pesait autant qu'une berline |
| Voiture contre des débris | La physique pousse les morceaux comme si la voiture avait une masse infinie ; `se_vehicle::recoil` en déduit la masse mise en route et partage l'élan (choc mou) | Un muret de 1,9 t arrêtait net une berline à 70 km/h ; elle en garde la moitié |
| Énergie d'un choc pour la tôle | `Recoil::energy` : énergie dissipée contre les objets poussés. Celle qui a plié ou brisé le décor n'y est pas ; `Reaction::point` donne le milieu des contacts | La déformation des voitures ne doit rien compter deux fois |
| Barre de métal creuse | Une barre creuse garde sa section entière, et sa rotule se forme au plus faible de l'attache et de la barre | Une lisse de glissière comptait comme de l'acier plein et freinait six fois trop |
| Air | Chaque morceau est freiné par l'air selon sa surface et sa masse (`Shard::drag`), au serveur comme dans la prévision du client ; au-delà de 127 m de son objet, il disparaît | Des échardes de clôture volaient à plus de 150 m, au-delà de ce que le réseau sait décrire : les joueurs les voyaient ailleurs |
| Débris | Un morceau coincé dans un tas ne peut pas partir à plus de 3 fois sa vitesse d'arrivée | Le moteur physique éjectait parfois un éclat à 24 m/s |
| Poids d'un tas | Un corps au repos ne pousse pas plus fort que son poids et celui de ce qui repose sur lui, avec une marge de 1,5 (`burden.rs`) ; une articulation lève la limite | Un débris coincé entre le sol et une poutre la poussait avec 23 fois son poids et faisait tomber la travée voisine |
| Fin d'un effondrement | Plus un morceau remue lentement et longtemps, plus la place où il compte pour posé s'élargit (6 mm, puis 5 cm au plus en 7 s) | Le calcul laisse ramper sans fin un angle pincé ; 2 morceaux remuent encore après 14 s, contre 50, et le débit tombe à 3,4 Ko/s |
| Voisins touchés | Un chaînage voisin, qui ne porte rien, peut casser sous une dalle qui lui tombe dessus ; le critère l'accepte et compte ces cas (2 au plus) | C'est un vrai choc : 10 m/s, 33 kJ |
| Navigation | Les débris posés sont des obstacles pour les PNJ, relus deux fois par seconde | Un tas barre une rue, un mur tombé ouvre un passage, déblayer le rend |
| Sauvegarde | La ruine est enregistrée morceau par morceau ; au redémarrage, ce qui était au repos est reposé fixe et ne bouge que si son appui part | Recalculer le tas le faisait s'affaisser de 52 cm ; il reste maintenant à moins de 2 cm |
| Réseau | Le client recalcule la découpe, seules les poses voyagent ; pendant un effondrement, les morceaux attendent que les éléments entiers soient passés | 17,8 Ko/s au plus fort par joueur, 10 joueurs |
| Constructions des joueurs | Porteuses sur demande (`structure_object` avec `kind: "pieces"`), puis toute pièce posée contre une pièce porteuse l'est aussi. Les portes ne portent rien | Un jeu de construction existant ne doit pas s'effondrer après une mise à jour |
| Limites connues | Une pièce qui tombe ne pousse pas encore les gaz ni l'eau ; un élément porteur doit être une boîte | Fluides en phase 161 |
| Objets creux | Leur masse est celle des parois (masse volumique moyenne posée à la création) ; leurs éclats gardent celle de la matière | Une caisse pesait 200 kg et cassait sous deux autres |
| Beaucoup d'objets cassés au même tick | Le budget de débris est partagé entre les objets soufflés (16 morceaux au moins chacun) et appliqué avant le pas de physique | 19 murs : 3 800 morceaux créés pour en garder 800, 600 ms ; 87 ms ensuite |
| Annonce d'une cassure | `on_break` une fois par objet, de nouveau après réparation ; un objet brisé porte `Rubble`, plus `Breakable` | Un script compte des objets, pas des coups ; `world.query("Rubble")` retrouve les brisés |

## Petits jeux 2D : menus, pause et parties enregistrées (chasse aux bugs) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Pause | Demandée par l'écran (`"pause": true`), en solo seulement ; les scripts reçoivent encore les boutons, pas `on_tick` ni les minuteries | Un débutant n'a rien à écrire, et un joueur n'arrête jamais une partie en ligne |
| Affichage de jeu | `"hud": true`, ou écran sans aucun bouton : les commandes restent au jeu | Un score ne doit pas prendre le clavier |
| Touches d'un menu | Muettes pour le jeu jusqu'à ce qu'elles soient relâchées | « Valider » avec Espace faisait sauter le héros |
| « Retour » sur un écran seul | Un bouton le ferme toujours ; Échap ne ferme qu'une superposition | Échap ne doit pas laisser un menu principal vide |
| Changement de scène | Gravité et contexte d'entrées du projet remis ; les réglages du joueur (volume, touches) restent | Chaque niveau démarre comme si on lançait le jeu dessus |
| Numéros des entités | Gardés à la reprise d'une partie, refaits à l'ouverture d'une scène | Les scripts rangent des numéros dans `Data` |
| Écrans en ligne | Chargés chez le joueur dès la connexion, aucun ouvert d'office ; la scène ne change que sur le serveur | Un script client doit pouvoir ouvrir un menu dès `on_start` |
| `--project` avec `--connect` | Donne aussi les images et le filtre du projet ; `--assets` et `--filter` passent avant | Le jeu en cours de création s'affichait avec les images du moteur |

## Biens des joueurs en ligne et numéros d'entité (chasse aux bugs) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Joueur qui revient | Il reprend son `EntityId`, rangé dans sa sauvegarde sous `@ids` | Maison, clés, enchères et souvenirs des habitants le désignent par ce numéro |
| Monde sauvegardé par un serveur | Les entités gardent leur numéro, et ce qui cite un joueur absent reste écrit | Avant, ces liens étaient vidés à chaque redémarrage |
| Serveur qui plante | Un numéro donné après la dernière sauvegarde du monde ne compte plus | Il a pu être redonné : un joueur hériterait des biens d'un autre |
| Véhicule sans nouvelles de son conducteur | Il continue sans commande après 0,5 s ; les commandes en retard rattrapent ces pas au lieu de s'y ajouter | Figé en l'air pour les autres joueurs ; se taire exprès ne doit pas faire gagner de temps |

## Jouer, arrêter, annuler et modifier à plusieurs (chasse aux bugs) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Arrêter une partie | L'horloge, les numéros d'objets et les caches de physique reviennent aussi à leur état d'avant | La partie suivante dépendait de la précédente : un défaut n'était pas reproductible |
| Jouer dans une scène partagée | La scène partagée continue de recevoir le travail des autres à côté de la partie, et revient à l'arrêt | Ce que les autres faisaient pendant la partie était perdu pour celui qui jouait |
| Place d'un objet attaché | Aucune place locale gardée si le parent n'a pas de placement du même genre (2D ou 3D) | Une place cachée réapparaissait plus tard, et différait d'un éditeur à l'autre |
| Objet attaché qui a une place 2D et une place 3D | La place 3D compte seule ; si sa position locale ne convient plus, l'attache se refait sur place | Le résultat dépendait d'une mémoire interne absente chez les autres éditeurs |
| Annuler sur un objet attaché | Une seule commande, `RestorePlacement`, remet le lien et la place de l'objet et de ses enfants | Remettre les composants un par un recalculait des places déjà changées |
| Parent supprimé par un autre éditeur | L'enfant reste, sans son lien | Mieux vaut un objet détaché qu'un objet perdu |
| Protocole de collaboration | Version 3 | Nouvelle commande `restore_placement` |
| Index des ID | Tenu à jour à chaque ID posé ou retiré, au lieu d'être refait quand un ID manque ; `EntityId` ne se modifie plus sur place | Vérifier qu'un ID est libre parcourait toute la scène, pour chaque objet recréé |
| Outils de mesure de l'IA | `audio_record`, `check_flashes`, `perf_baseline`, `perf_check`, `replay_record`, `session_record` et `brain_record_demo` rendent la scène éditée juste après | Mesurer faisait avancer le jeu : les objets tombaient sans annulation possible |
| Registre de matériaux | Créé avec la première dépense ou le premier gain, dans la même annulation | Il était créé dans la scène dès la première lecture, sans annulation possible |
| Lecture par l'IA | Un service de lecture ne change jamais la scène ; les scripts gardent la création du registre au premier appel | Demander l'heure ajoutait un objet |
| Fichiers écrits par l'IA | Scripts, traductions et guide de style passent par `WriteFile` ; captures et contenus générés restent hors de l'historique | Un texte écrit à la main ne se refait pas, un modèle généré se refait avec la même graine |

## Du projet au jeu publié (défauts relevés à la lecture) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Jeu à déployer | Le projet ouvert, donné par `--game` : son `.seserver` (`server`, `serveur`, sinon le seul présent), ses ressources, son `admin.toml` | Les modèles, écrits en français, créent `serveur.seserver` ; le déploiement envoyait la démo du moteur |
| Console d'administration en Docker | Ouverte sur toutes les interfaces du conteneur, publiée sur `127.0.0.1` de l'hôte seulement, et si le jeu a un `admin.toml` | Écouter sur `127.0.0.1` dans un conteneur la rend injoignable ; l'ouvrir à Internet serait un risque |
| Scripts hors ressources | Autorisés partout, serveur compris : ceux que la scène nomme, dans `assets/scripts/` | Le débutant garde ses scripts en ajoutant une ressource, et son jeu marche pareil en ligne |
| Jeton MCP | Un seul par personne, pour tous les projets ouverts dans l'éditeur | On branche son IA une fois. Un projet téléchargé ne peut plus imposer un jeton connu d'un autre |
| Cinématique dans le jeu | Un composant, `CinePlayback` ; `cine.play` ne fait que le poser | L'état reste dans l'ECS, un script rechargé ne l'interrompt pas |
| Cinématique en ligne | Le serveur anime les objets, sans toucher à la caméra des joueurs | Aucun message réseau de plus ; chaque client peut jouer la sienne |
| Licences | `LICENCES.txt` écrit par le build, sans réglage pour l'enlever | La mention est obligatoire |
| Écrans `main.seui` et `servers.seui` | Leurs textes d'exemple restent | Ce sont des écrans de démonstration, remplacés par ceux du jeu |

| Écrans d'options livrés | Le moteur applique lui-même son, graphismes et commandes, et garde les choix dans `options_user.json` (dossier du joueur) | Un débutant importe l'écran et il marche ; un script peut toujours régler un bus après |
| Volumes avant tout choix | Ceux écrits dans l'écran audio du projet | Le curseur affichait 55 % pendant que la musique jouait à fond |
| Graphismes avant tout choix | Ceux du jeu et de la machine ; l'écran montre l'état réel | Importer un menu ne doit pas passer le jeu en plein écran |
| Distance d'affichage | Allonge ou raccourcit les niveaux de détail, sans couper le décor | Un paysage de montagne coupé à 300 m n'est plus le jeu du créateur |
| Plein écran | Toujours sans bordure ; la taille choisie vaut pour la fenêtre | Aucun changement de mode de l'écran, retour au bureau immédiat |

**Pas encore :** les touches changées par le joueur valent en solo et dans les courses en ligne ; les autres parties en ligne gardent les touches du moteur. La carte son ne se choisit pas (« Par défaut »).

**Manque connu, non traité :** Relief (terrain volumique, `.serelief`) n'a ni outil MCP, ni fonction Luau, ni bouton dans l'éditeur.

## Version navigateur (chasse aux bugs) — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Dessin des composants | Un paquet partagé, `se_look`, pour le PC et le navigateur | Une copie dans chaque client avait laissé lampes, feux et sons hors du navigateur |
| Taille du téléchargement | Profil `web` (`opt-level = "s"`, LTO complète, noms retirés) : 12,1 Mo au lieu de 18,9, 4 Mo compressés | Le premier chargement décide si un joueur reste |
| Coupure | Reprise automatique pendant 120 s, comme sur PC, en alternant WebTransport et WebSocket ; la dernière image reste affichée | Beaucoup de réseaux bloquent l'UDP, et un serveur redémarré change son certificat |
| Jeton de la partie | Gardé dans la mémoire de l'onglet, pas du navigateur | Deux onglets sont deux joueurs |
| 3D sans WebGPU | Vue simplifiée et message au joueur | WebGL2 n'a pas les tampons dont la 3D a besoin ; il créait le rendu puis laissait l'écran vide |
| Sons | `AudioEmitter` par Web Audio, après le premier geste du joueur | Les navigateurs interdisent le son avant |
| Écrans du jeu | Les mêmes `.seui`, dessinés par `se_ui` ; les scripts client ne tournent pas dans la page, ce sont ceux du serveur qui ouvrent et remplissent les écrans | Un seul rendu à tenir, et les règles restent chez le serveur. Luau ne se compile pas pour la page sans C++ |
| `Data` d'un joueur | Jamais envoyé : le serveur donne ce qu'il veut montrer avec `ui.set` | Une donnée de jeu peut être secrète |
| Taille de la page | 14,2 Mo au lieu de 12,1 avec les écrans et leurs polices | Le chinois, le japonais et le coréen pèsent le plus ; à séparer si le premier chargement gêne |
| Reporté (chantiers non commencés) | Dessin du terrain, eau, voix, minimap et grande carte dans les écrans, saisie de texte `.seui` au clavier d'un téléphone, manette, sous-titres | Fin des travaux en cours demandée le 2026-12-22 |
| Écran d'options étroit | À 900 points de large, l'écran d'options du moteur déborde à gauche et à droite | Il est composé pour 1280 points et plus, sur PC aussi |
| Pas encore dans le navigateur | Voix, scripts côté client, personnages composés, dessin du terrain, eau, drapeaux, panneaux, véhicules de l'atelier, bruit du vent, tir à la souris ; en 2D, grilles de tuiles, lumières et décors à défilement | Chacun demande son propre chantier ; le jeu continue sans eux |
| Mesure à refaire | Première image d'un jeu 3D en WebGPU sur une vraie carte graphique | Le conteneur n'a pas de carte : 40 s de préparation en rendu logiciel, sans valeur pour un joueur. Programme prêt : exemple `mesure_navigateur` de `se_web` |

## Voûte, ciel moins cher (phase 106) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Forme et lumière des nuages | Forme inchangée : la Voûte décide où et quand le calcul est refait. Leur lumière est ensuite corrigée par les rebonds de la phase 159 | Voir « Nuages et météo vivants » |
| Lumière de l'air | Une table par angle avec le soleil et hauteur du regard, refaite quand le soleil bouge ; les fonctions de phase restent calculées par pixel | Le tour du soleil reste net avec une petite table |
| Nuages | Un pixel par bloc de 16 recalculé à chaque image, le reste repris là où le nuage se trouvait (distance du nuage, caméra, vent) | Même image une fois au repos, avec moins de grain |
| Éclairs | Leur lumière est calculée à part, par les rayons de l'image, puis étendue à la forme nette du nuage ; le nuage, lui, continue d'être repris | Tout recalculer demandait seize fois plus de rayons en « moyen » : sur le PC fixe, l'image passait de 4 à 37 ms sous une averse, à chaque éclair |
| Ce qui a changé trop vite | Tout est recalculé sur l'image : saut du soleil, de la caméra ou du zoom, grande rotation | Aucune traînée ; ces images coûtent plus cher, comme avant |
| Résolution par défaut | Pleine résolution en moyen, haut et ultra, moitié en bas | À moitié, le bord des nuages est un peu plus flou |
| Nuages et pluie devant le décor | Un pixel sur quatre, ramené à l'écran en suivant la profondeur | Le bord des immeubles et des arbres reste net |
| Captures | Calcul complet, réglage ignoré | Une image isolée n'a pas de précédente, et doit être la même à chaque fois |
| Vaisseaux (phase 170) | Même mélange vers la planète et le ciel noir qu'en calcul complet ; les nuages ne sont plus calculés une fois invisibles | Vérifié à trois altitudes |
| Reflets dans l'eau | Une seconde couche, vue par l'image de la caméra dans l'eau, avec un champ 1,4 fois plus large ; au-delà, l'eau calcule le ciel elle-même | Demande du mainteneur (« gérer proprement les optimisations »). Un plan d'eau calme reste net, et les vagues trouvent presque toujours leur reflet dans la couche |
| Quand préparer les reflets | Seulement si une étendue d'eau est à l'écran, vue du dessus | Une cuve ou une goutte ne vaut pas une couche entière |

## Cartes des modèles glTF — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Données en plus | Un second tampon de 16 octets par sommet (tangente, couleur, second jeu d'UV), seulement pour les maillages qui en ont besoin | Un modèle sans carte garde sa mémoire, son shader et son image |
| Tangentes | Celles du fichier, sinon calculées à la façon de MikkTSpace ; un sommet partagé par deux moitiés en miroir est dédoublé | Blender ne les écrit pas par défaut ; sans dédoublement, une couture apparaît au milieu d'un visage |
| Occlusion | Réunie à la carte de rugosité à la lecture quand les deux images sont posées pareil ; sinon ignorée, et dit | Une image de moins à lire par pixel, et la limite de 16 textures des navigateurs |
| Vernis et transmission | Valeurs uniques ; leurs images sont ignorées, et c'est dit | Rare dans un export Blender, une image de plus par pixel pour tous |
| Verre d'un modèle | Rendu par notre verre (phase 121). Son ombre laisse passer tout le soleil, sans teinte, hors du préréglage « ultra » | Une vitre qui fait une ombre noire est pire ; l'ombre teintée demande les rayons |
| Personnage animé proche | Dessiné comme un objet, avec toutes ses cartes, à moins de 20 m et pour les 24 plus proches ; la foule le reprend au-delà | La foule réduit les images à 256 pixels sans relief : invisible de loin, laid au premier plan. Ceux que la foule habille (pièces, couleurs propres) y restent |
| 16 textures par pixel | La dernière cascade du soleil n'est plus liée une seconde fois : Maille la lit dans le tableau des cascades. Un essai compte les textures du verre | Limite des téléphones et des navigateurs ; la relever sur PC cacherait le défaut |
| Reflets, Lueur, foules, décor lointain | Moyenne des cartes, ou lecture par point pour Lueur ; le rendu de référence lit toutes les cartes | Assez juste à ces tailles, sans texture dans les rayons |
| Émission seule ou métal sans carte dans les reflets hybrides | Valeur de la matière, plus la valeur maximale | Un objet au facteur 1 sans carte y paraissait tout en métal ou allumé |
| Bibliothèque `image` | Décodage JPEG activé (décodeur `zune-jpeg`, en Rust) ; il lit aussi les fichiers `.glb` d'autres logiciels | Blender écrit ses photos en JPEG |

## Jeu exporté, essayé hors du moteur (chasse aux bugs) — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Images d'un jeu en ligne | Ni planche ni KTX2 : noms et formats du projet gardés, comme pour un jeu moddable | Le serveur désigne les images par leur nom d'origine ; le paquet est un peu plus gros, mais rien ne manque |
| Assets cités par le serveur seul | Embarqués dans le jeu ; ses scripts et réglages restent chez lui | Une pièce créée par un script du serveur doit s'afficher, sans révéler les règles |
| Passage du solo à la partie en ligne | Même taille, même place, même plein écran | Le joueur ne doit pas voir une autre application s'ouvrir |

## Bruit des moteurs — 2026-12-22

- **Calculé, pas enregistré.** Aucun son tiers et aucun fichier : chaque cylindre envoie sa détente dans l'échappement, à l'angle que donnent le nombre de cylindres et leur disposition. Le caractère vient de là, pas d'un filtre posé sur une boucle.
- **Un caractère par défaut pour tout véhicule**, déduit de sa puissance, de son régime et de son poids, ou de son nom de type (« muscle », « sportive »…). Le composant `EngineSound` le remplace.
- **Le son se décide chez celui qui écoute.** Rien ne passe sur le réseau, sauf un `EngineSound` choisi à la main. La voiture conduite suit sa physique prédite ; pour celles des autres, régime et rapport sont déduits de la vitesse affichée. Le rapport entendu peut donc différer d'un cran de celui du conducteur, et hors d'une course la voiture arrêtée d'un autre joueur se tait après six secondes, même s'il est resté au volant.
- **La physique d'une voiture réaliste commande** : régime, rapport, temps de passage et glissement des roues viennent de `CarState`. La conduite facile n'a pas de boîte ; `EarGearbox` en donne une au son seulement.
- **24 moteurs calculés au plus**, les plus proches : les suivants se perdent dans le bruit des premiers. À plus de 35 m, un échantillon calculé sur deux, l'air ayant déjà mangé les aigus.
- **Sans son pour l'instant** : rotors, réacteurs, propulseurs de vaisseau et sabots.

## Vaisseaux spatiaux (phase 170)

| Sujet | Décision | Raison |
|---|---|---|
| Trajectoires | Solution exacte de Kepler à chaque pas, les autres astres et la poussée ajoutés par-dessus | Une orbite ne dérive pas, même avec un temps mille fois plus rapide |
| Marcher en vol | Les passagers marchent dans une copie immobile de la cabine, à l'écart du monde (Y = −50 000 m) ; seul l'affichage les replace dans le vaisseau | Physique, prédiction et réseau restent ceux de la marche au sol : rien ne peut trembler, quels que soient la vitesse et le cap |
| Vue des passagers | Le serveur envoie à un passager ce qui entoure sa cabine et ce qui entoure son vaisseau | Il voit les autres passagers et regarde par le hublot |
| Pilotage en ligne | Le client n'envoie que ses touches, dans les entrées de déplacement existantes ; le serveur vérifie à chaque tick que le pilote est à bord (`Helm`, `HelmKeys` sur le vaisseau) | Protocole inchangé, et un client modifié ne peut rien faire de plus que tenir des touches |
| Réponse aux commandes en ligne | Pas de prédiction chez le pilote : il voit le vol du serveur, comme tous | Un vaisseau est lourd, un aller-retour réseau s'y sent peu ; aucune correction visible |
| Touche F et vaisseaux | Au pied : monter, aux commandes si elles sont libres. Aux commandes : les quitter. Près de la porte d'un vaisseau posé : descendre. Ailleurs à bord : piloter | Un débutant part et revient avec une seule touche ; `cabin.open = false` la désactive |
| Pilote qui part | Un but de l'ordinateur de bord continue. Sinon, la navette tient l'altitude, une orbite se garde, et une fusée en vol va se poser | Quitter, tomber en panne de réseau ou descendre ne fait jamais chuter le vaisseau. Sans nouvelle depuis 0,5 s, les touches sont relâchées, la place est gardée |
| Navette près du sol, en ligne | Sous 60 m elle se redresse quand on ne la tourne pas, et sa descente est limitée à 0,3 m/s par mètre de hauteur | Se poser à la main sans réglage. Les fusées gardent les vraies lois : G les pose |
| Origine d'un vaisseau | Son nez, où se trouve l'amarre | Larguer un étage ne déplace pas l'entité |
| Vaisseaux en réseau | Le client calcule leur place d'après leur trajectoire, sans recevoir de positions à chaque tick | 7,7 km/s font 380 m par tick : des positions interpolées trembleraient |
| Temps accéléré | Refusé dès qu'il y a deux joueurs | Le temps est commun à tous |
| Retour au sol | L'ordinateur de bord essaie la descente d'avance avec les mêmes lois que le vol, un essai par tick, puis corrige sa chute hors de l'air | Revient à moins de 100 m du but sans jamais être téléporté. Limite : l'orbite doit passer au-dessus du lieu visé |
| Vaisseau de science-fiction | Il suit la vitesse demandée près du sol, garde son élan en orbite, et reprend les vraies lois (sans consommer) dès que l'ordinateur de bord pilote | Facile à la main, et un seul ordinateur de bord pour tous les vaisseaux |
| Planète vue de l'espace | Celle qui paraît la plus grande est calculée au pixel dans le ciel ; les autres sont des globes dessinés plus près et plus petits dans la même proportion | Net à toute altitude, et pas de plan lointain à des millions de mètres |
| Origine de l'image | Elle monte aussi avec la caméra au-dessus de 8 km | À 400 km de haut, la profondeur manquait de précision et des pièces se traversaient |
| Exposition dans l'espace | Jamais plus forte qu'en plein jour | Le ciel noir faisait paraître la Terre toute blanche |

## Démos du site dans le navigateur — 2026-12-22

- **La simulation tourne dans la page**, sans serveur : rien à héberger que des fichiers, et aucune
  charge sur le serveur de jeu. Le crate `se_demos` prend `se_web` et `se_destruction` sans leur
  feature `online` (par défaut).
- **`web-time` 1.1** (déjà dans l'arbre par `winit`) remplace `std::time::Instant` dans `core`,
  `physics`, `nav` et `wind` : l'horloge standard arrête un programme WebAssembly. Sur PC, c'est la
  même horloge.
- **`se_audio` se compile pour le navigateur** : `kira` n'y lit pas la musique au fur et à mesure,
  elle est lue d'un coup. Les démos sont muettes pour l'instant.
- **La 3D demande WebGPU** ; sans lui, la page le dit avant de télécharger et propose le
  casse-briques, qui marche en WebGL2.
- **Qualité** : base « basse » avec de meilleures ombres, puis moins de pixels si l'image
  passe sous 38 images par seconde. Les effets, eux, ne changent pas en cours de partie : cela
  refait les calculs de la carte graphique et fige l'image. Mesuré sur une RTX 5070 Ti (Edge 159) : 174 à 180 images par seconde.
- **Pipelines créés à leur première utilisation** dans le navigateur (`three/pipelines.rs`). Il
  compile les shaders l'un après l'autre et l'image attend tous ceux demandés avant elle : le moteur
  en créait 114 d'avance, une scène en utilise 27 à 51. De l'ouverture à la première image de la
  démolition, même machine : 7,8 s au lieu de 40,9 s à la première visite, 1,3 s au lieu de 26,7 s
  ensuite. Aucun n'est créé en cours de partie dans les démos ; un jeu qui montre plus tard une
  matière nouvelle (premier objet en verre) aura une image plus longue à ce moment-là. Il reste
  surtout les matières : 2,7 à 2,9 s par variante du shader PBR.
- **Caisses de la démolition** : résistance multipliée par quatre. Au réglage d'origine, une caisse
  en pin de 2 cm casse sous le poids de celles posées dessus dès les premiers ticks.

## Créateur de matières (phase 172, Patine)

| Sujet | Décision | Raison |
|---|---|---|
| Material Maker | Ses nœuds (MIT) et son format sont repris ; le moteur qui les calcule est écrit en Rust pour SE. L'application Godot n'est pas embarquée | Création directe dans l'éditeur et par MCP, sans second logiciel ; règle « tout en Rust » |
| Calcul | GLSL généré par matière, traduit par `naga` et lancé par `wgpu` | Même résultat que Material Maker, sur toutes nos cartes |
| Nœuds laissés | Maillage, peinture et quelques effets ; code dont la licence interdit l'usage commercial. Un graphe qui s'en sert s'ouvre, et le manque est dit | Hors sujet ici, ou incompatible avec un jeu vendu |
| Où vit la matière | Un champ `patine` de `Material3d`, pas un composant de plus | Annulation, réseau, sauvegarde et scripts marchent sans code en plus |
| Pose | En mètres, face par face, par défaut ; coordonnées du modèle au choix | Une brique garde sa taille partout, et un cube étiré ne déforme rien |
| Affichage | L'objet habillé est un modèle à part, aux échelles arrondies à 5 % ; les images sont partagées | Le rendu ordinaire n'a rien de plus à calculer |
| Réglages pendant la partie | Dix pas par réglage, calculés sur un autre fil ; l'image précédente reste affichée | Une pluie qui monte ne fait calculer que quelques images |
| Images sur disque | PNG à côté du fichier, refaites si le graphe change, compressées à l'export | Lisibles partout, même sans carte graphique |
| Limites | Navigateur, éclats d'objets brisés et foules : pas encore habillés | Notées dans la phase |

## Collisions des véhicules à la forme du modèle — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Forme d'un véhicule | 7 à 12 contours convexes empilés, tirés de la tôle du `.glb`, réunis en aussi peu de morceaux que la caisse le permet (souvent deux : bas de caisse et cabine) | Épouse capot, pare-brise et toit à 3 cm près pour quelques microsecondes par choc ; la caisse entière en triangles coûterait bien plus et accrocherait les arêtes. Une tranche par contour pinçait les gravats entrés dans un pare-chocs : la voiture s'arrêtait |
| Roues et rétroviseurs | Hors de la forme (sauf les roues d'une moto) | Les roues ont leur propre contact avec le sol ; un rétroviseur plie sans arrêter la voiture |
| Creux à une même hauteur | Remplis (espace entre la cabine et la caisse d'un camion) | Un contour convexe se teste vite et ne coince jamais deux voitures |
| Envoi aux joueurs | Le serveur envoie la forme (`VehicleHull`) avec le véhicule | Le joueur prédit avec la même forme, même s'il n'a pas encore le modèle |
| Décor de course | Contours calculés du modèle entre 15 cm et 1,35 m, feuillage exclu | C'est la hauteur d'une caisse : on passe sous les branches et sous une arche |
| Autres voitures en ligne | Avancées jusqu'à l'instant où le serveur jugera nos entrées, 0,35 s au plus, seulement quand on conduit | On voit le choc là où il a lieu ; au-delà, on inventerait leur route |
| Voir les collisions | Touche F9 et outil `physics_show`, jamais enregistré dans la scène | C'est un outil de vérification, pas un réglage du jeu |

## Course à pied et allure des joueurs — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Réglages | `sprint_speed`, `acceleration`, `braking`, `stamina`, `stamina_recovery` dans `CharacterConfig`, neutres par défaut | Un jeu existant garde exactement sa marche ; joueurs, PNJ et prédiction partagent la même règle |
| Vitesse de course | Un multiple de la marche, touche Maj (même bit que le sprint d'un véhicule) | Aucun nouveau bouton à envoyer ; changer `player_speed` garde les proportions |
| État envoyé | Élan, endurance et essoufflement dans un second octet de `WalkState`, présent seulement s'il sert | Les huit bits du premier sont pris ; un jeu sans course n'envoie rien de plus |
| Essoufflement | On recourt après avoir retrouvé 30 % de l'endurance | Sinon le joueur alterne course et marche à chaque pas |
| Réglage en cours de partie | `walk_settings` change l'allure, pas la taille du corps ; `previous` annule | Une capsule qui grandit pendant la partie coincerait un joueur dans un mur |
| Anti-triche | Vitesse admise : marche × `sprint_speed` | Le serveur calcule déjà la course ; il ne doit pas la prendre pour une triche |
| Animations des joueurs | Paramètres `walk.*` et `drive.*` écrits par le serveur, seulement s'ils sont déclarés par le graphe, arrondis au dixième | Noms à part : aucun graphe existant ne change ; une vitesse qui tremble ne part pas à chaque tick |

## Roues et suspensions à l'écran — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Voitures des autres joueurs | Plongée et roulis déduits de leur mouvement, avec les ressorts de leur voiture | Rien de plus sur le réseau ; l'angle retombe sur la loi du poids reporté |
| Conduite simple | La caisse penche à l'écran seulement (`body_lean`), la conduite ne change pas | Un débutant voit une voiture vivante sans perdre une conduite facile |
| Roues | Chacune est posée sur le sol réel sous elle ; la caisse penche sans elles | Une roue ne quitte pas la route parce que la caisse roule |
| Garde au sol | La caisse d'un modèle est posée à la hauteur de ses propres roues | Un modèle de Blender n'a pas toujours la garde au sol simulée : il flottait de 5 cm |
| Grosse américaine | Ressorts à 1,25 et 1,35 Hz, barres plus fines : 3,6° de roulis à fond | Elle penchait autant qu'une berline |
| Réglage simple | `suspension` souple, normale ou ferme : raideur × 0,62, 1 ou 1,7 | Un mot suffit ; chaque ressort reste réglable un par un |
| Distance | Roues animées jusqu'à 70 m, 24 voitures au plus | Au-delà, le mouvement ne se voit plus et la voiture reste un seul modèle |

## Volant, compteurs et feux — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Qui décide | Le serveur tient `VehicleLights` (phares, clignotants, contact, frein, recul) ; l'affichage regarde le soleil pour les phares automatiques | Tous voient les mêmes feux, et rien n'est envoyé tant que rien ne change |
| Touches | Boutons du palonnier et des volets, inutilisés sur une voiture : A et E, C ; en course L, A et E | Protocole inchangé ; C change déjà la vue en course |
| Ordre des phares | Automatiques, pleins phares, éteints, croisement | Chaque appui se voit, de jour comme de nuit |
| Voiture garée | Contact coupé : phares automatiques et tableau de bord éteints | Un parking ne s'allume pas à la nuit |
| Feux du modèle | Le fichier donne la couleur allumée ; `MaterialOverride::glow` la multiplie (0 éteint) | Ni texture ni matériau en plus, et la peinture posée sur la voiture ne couvre pas ses feux |
| Forme du faisceau | Répartition calculée, coupée au-dessus de l'horizon en croisement, 24 000 et 50 000 candelas au plus fort | Un simple cône brûlait la route devant les roues et n'éclairait rien au loin |
| Nombre de lampes | Deux faisceaux pour les 3 voitures les plus proches, un seul pour les 9 suivantes ; ombres pour la plus proche | Le coût reste borné avec cent voitures |
| De loin | Une petite boule lumineuse par feu, de taille constante à l'image, jusqu'à 400 m | Un phare lointain ferait moins d'un pixel, alors qu'un vrai éblouit |
| Compte-tours des autres | Régime déduit de la vitesse et de la boîte de leur voiture | Rien de plus sur le réseau |
| Niveaux de détail | Calculés pour chaque pièce découpée, hors du fil d'affichage | Les pièces séparées n'en avaient pas : une voiture proche restait à pleine finesse jusqu'à 70 m |

## Mécanique visible et piste d'essai — 2026-12-24

| Sujet | Décision | Raison |
|---|---|---|
| Mouvement des pièces | Calculé à l'affichage d'après les noms du modèle, sans simulation des pièces une par une | Un pignon tourne exactement au régime de la physique, et cent pièces ne coûtent presque rien |
| `VehicleEquipment` | Un seul composant répliqué, absent par défaut | Une voiture sans équipement n'envoie rien et se conduit comme avant |
| Ralenti | L'image de la mécanique seulement | La voiture garde sa conduite, et la partie en ligne son horloge |
| Boîte manuelle | Rapport imposé par le jeu ; l'embrayage patine seul au démarrage | Conduire sans pédale d'embrayage reste possible au clavier |
| Lecture du sol | Deux sondes de plus par roue et par pas ; une vingtaine de points seulement si le sol est bosselé | Une route plate coûte comme avant |
| Caméra dans un panneau | 480 lignes, vingt images par seconde, sans rayons ni flou | Assez pour un écran de bord, sans dessiner la scène deux fois à pleine taille |
| Lumière de cette caméra | Celle que l'image du joueur a déjà calculée (Lueur, sondes) ; une capture isolée la recalcule | Tout recommencer à chaque image coûtait 150 ms sur une RTX 5070 Ti ; la caméra de recul est toujours près du joueur |
| Jours de carrosserie | Chant des tôles en noir mat, à part de la peinture | Peint, il renvoyait le ciel en pointillés |
| Voiture de la démo | Ligne, nom et logo inventés | Le dépôt est public : aucune marque |
| Collines de la piste | Un modèle à part du sol | La carte du jeu écarte un décor immense, et garde la piste |

## Refonte de l'éditeur — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Deux affichages | Simple au premier lancement (6 panneaux, textes plus grands), Complet à un clic (tous les panneaux, densité d'avant) | Un débutant trouve l'essentiel tout de suite, un habitué garde tout |
| Noms des panneaux | Objets, Scène, Fichiers, Messages ; « Jouer », « Arrêter », « Exporter » | Des mots de tous les jours. `--detach` et MCP acceptent encore les anciens titres |
| Noms des composants | Titre français dans `names.rs`, nom technique au survol et dans la recherche | Les scènes, scripts et outils MCP ne changent pas |
| Réglages | Champs déduits de la valeur du composant | Un composant ajouté au moteur a ses champs sans code dans l'éditeur |
| Texte JSON | Replié ; en affichage simple, seulement si un réglage n'a pas de champ | Rien n'est perdu, rien n'effraie |
| Couleurs | Fonctions `theme::color::…` qui suivent le thème, plus de constantes | Le clair et le fondu de l'un à l'autre viennent sans toucher aux panneaux |
| Icônes | Traits vectoriels dans le code | Nettes en 4K, de la couleur du texte, aucune dépendance |
| Vignettes | Dessinées par le processeur, sur un fil à part | Le GPU reste à la scène, et l'image est la même partout |
| Préférences | `affichage.json`, à côté des projets récents | Ouvrir le projet d'un autre ne change pas votre éditeur |
| Animations | Courtes (0,1 à 0,3 s), coupées d'un seul réglage | Elles montrent ce qui change sans faire attendre |

## Brancher une IA et guides de l'éditeur — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Réglages des logiciels d'IA | Une commande, `editor --mcp-lien <logiciel>`, et aucun jeton | Ces fichiers se partagent et se copient. Le jeton reste dans le `mcp.toml` de l'utilisateur, que lui seul peut lire |
| Trouver l'éditeur | Chaque éditeur ouvert écrit son port, sans jeton, dans le dossier de données de l'utilisateur | Le branchement marche quel que soit le projet, le port et l'ordre de lancement |
| Projet ouvert directement | Il garde ses propres clients et accepte aussi ceux de l'utilisateur | Sans cela, le même logiciel était refusé après un double-clic sur un `.seproj` |
| Écriture chez un autre logiciel | Texte montré, case à cocher, puis copie de l'ancien fichier. Impossible par MCP | Une IA ne doit pas s'ouvrir l'accès elle-même |
| Tests et parcours rejoués | Ils voient un ordinateur imaginaire (`Machine::sandbox`) | Un parcours lancé par une IA ne peut pas toucher les vrais réglages |
| Outils listés | Une trentaine, puis `tool_help` et `use_tool`. Liste complète pour Claude Code, qui les charge à la demande | Plusieurs logiciels et les modèles locaux débordent avec plus de 500 outils |
| Dépendances | `ureq` dans `se_mcp` et `toml` dans l'éditeur, déjà dans le workspace | Appeler l'éditeur ouvert, et modifier les réglages de Codex |
| Parcours guidés | Même règle que le tutoriel : ils regardent, sans agir | Les gestes appris servent ensuite |

## Voiture retournée et réglages fins en course — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Remettre sur ses roues | R tenue une seconde, décidée par le serveur, sur place et à l'arrêt ; sans effet sur une voiture debout ou qui roule | Une pression par erreur ne change rien, et personne ne s'en sert pour avancer |
| Commande | Même bouton que le moteur des aéronefs (`BUTTON_RIGHTING`) | Une voiture n'en faisait rien ; protocole inchangé |
| Réglages d'une voiture de course | `CarSpec.tuning`, posé sur le style, avec les noms de `RealCarParams` | Le style reste le point de départ ; un nom inconnu est refusé avec la liste |
| Fichier `.sevehicle` en course | `race_cars` copie ses réglages et son modèle dans la scène | La course reste complète sans le fichier, et tout s'annule |

### Conducteur et passagers (lot 8)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Réseau | Seule la place occupée est envoyée ; chaque écran calcule la même pose à partir du véhicule affiché | Rien de plus sur le réseau, et le corps ne glisse pas dans la voiture |
| Tête et toit | Le corps se tasse, puis incline le dossier, jusqu'à 3 cm sous le toit | Un grand gabarit tient dans une voiture basse sans traverser le pavillon |
| Volant trop loin | Le siège avance de 18 cm au plus, puis le buste se penche | C'est ce que fait un vrai conducteur |
| Éjection | Perte de vitesse de 13 m/s en voiture, 5 m/s à moto et à cheval, 11 m/s en bateau ; en voiture, seulement les places avant et sur un choc de face | On sort par le pare-brise ; un choc latéral garde les occupants à bord |
| Pendant la chute | Le joueur ne marche pas tant qu'il n'est pas relevé | Un corps à terre ne se déplace pas |

## Micro du joueur en ligne (2026-12-22)

| Sujet | Décision | Raison |
|---|---|---|
| Ouverture | Micro fermé par défaut, ouvert quand le joueur tient la touche, refermé 3 s après | Vie privée d'abord ; la phrase suivante part sans attendre le pilote |
| Touches | T : autour de soi et téléphone. B : radio et canal. Stick gauche enfoncé à la manette | Libres dans la partie en ligne ; la radio ne s'allume pas par erreur |
| Activation vocale | Au choix du joueur seulement, seuil de niveau et 0,4 s de maintien | Un micro toujours ouvert ne doit jamais être une surprise |
| Capture | `cpal`, déjà utilisé pour la sortie ; rééchantillonnage maison vers 16 kHz | Aucune dépendance de plus |
| MCP | Aucun outil n'ouvre le micro du joueur ; `voice_stats` au serveur montre qui parle | Une IA ne doit pas pouvoir écouter une pièce |
| Limites | Téléphone (autorisation Android à demander en jeu) et navigateur : à faire | Demandent chacun leur propre accès au micro |

## Pixels cachés et rayons d'ombre — 2026-12-22

| Sujet | Décision | Pourquoi |
|---|---|---|
| Profondeur d'abord | Les objets opaques sont dessinés une première fois en profondeur seule (`Culling::depth_first`), la lumière ensuite | Sur la course de Dernier Virage, chaque pixel du décor était éclairé environ deux fois. Trier les objets du plus proche au plus lointain ne gagnait rien et changeait les faces superposées |
| Ce qui n'y passe pas | Objets animés par des os, à formes mélangées, découpés, teintés transparents, ou à shader de matériau | Leur profondeur ou leurs pixels dépendent du dessin complet |
| Verre (Vitrail) | Un carré de 2 × 2 pixels entièrement caché est jeté avant le calcul de la lumière | Le test se faisait après. Jeter par carré entier garde les dérivées, donc la même image |
| Mélange du verre | Les fragments d'un pixel sont pris quatre par quatre, du plus proche au plus lointain, sans tableau trié | Un tableau est mis à zéro pour chaque pixel de l'écran, même sans rien de transparent |
| Fil de rendu en ligne | Retard d'affichage seulement si la logique seule dépasse la moitié de la durée habituelle d'une image | La mesure comprenait l'attente de la carte graphique : le mode s'entretenait seul, sans une image de plus |
| Sol vu de près | Grain calculé en mètres dans le repère du modèle, sur les matières de sol écrites par le moteur ou marquées `se_ground` | Le groupe de textures du shader est plein (16) ; une image plus fine sur 1 km pèserait des centaines de Mo ; chaque taille de grain s'efface avant de scintiller |
| Rayon d'ombre | Objets opaques et transparents cherchés ensemble ; le détail n'est demandé que si le premier obstacle est du verre | Une surface au soleil, le cas courant, coûte un parcours au lieu de deux |

## Optimisations du lot 8 — 2026-12-22

Mesures dans un conteneur de 4 cœurs sans carte graphique, où un même programme varie de 50 % d'une heure à l'autre : avant et après sont toujours lancés à la suite.

| Sujet | Avant | Après | Décision |
|---|---|---|---|
| Ville 3D, 1000 joueurs simulés, 27 000 objets (`bandwidth_city`) | 168 à 181 ms par tick | 42 à 70 ms | Gardé. Une centaine de composants sont répliqués, un objet en porte cinq : seuls ceux qu'il porte sont cherchés. La relecture se partage entre les cœurs, et le message d'apparition s'écrit hors du verrou commun |
| Vue de l'éditeur, 100 000 objets 2D (`grand_projet`) | 14,5 ms | 9,9 ms | Gardé. La scène est lue en une requête, et un sprite hors de la vue n'est pas envoyé à la carte graphique |
| Démarrage du client sans fenêtre | 128 ms | 100 ms | Gardé. Les 24 fichiers de matières embarqués sont lus sur quatre fils, ajoutés dans le même ordre |

La ville tient dans les 50 ms d'un tick quand le conteneur est calme, pas toujours sinon ; le PC de référence reste à mesurer.

| Vu, pas fait | Raison |
|---|---|
| Messages d'apparition gardés d'un tick à l'autre | Prochain gain probable du serveur ; demande de savoir quand les jeter |
| Navigation : environ 1 000 allocations par tick dans la grande ville | Le tick entier y prend 2,8 ms, rien à gagner de visible |
| Interface de l'éditeur (7 ms avec 100 000 objets) | La recherche de la sélection parcourt toute la liste ; à reprendre avec la nouvelle interface |
| Scripts Luau, sons, chargement | Déjà dans leur budget |
| Taille des jeux exportés, mémoire vidéo | Non mesurées ici |

## CI finale plus courte — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Tests chronométrés | Passage à part, en dernier ; plusieurs à la fois, deux cœurs réservés chacun ; les plus lourds restent seuls | 634 s un par un, 156 s par quatre : ils attendent l'horloge. Le PC n'a besoin d'être au calme que pour eux |
| Test raté pendant la CI | Rejoué une fois, seul ; rouge s'il rate encore, avertissement visible s'il réussit ; pas de seconde chance au-delà de dix ratés | Un test gêné par ses voisins coûtait 30 minutes de CI ; l'avertissement garde la trace d'un défaut intermittent |
| Seuils de ces tests | Inchangés | Aller plus vite ne doit pas laisser passer une régression |
| Cache des builds de distribution et Android | Écrit par `main` à chaque fusion, dépendances seulement | Une PR ne voit pas le cache d'une autre PR : tout était recompilé à chaque lot |
| Serveur dédié OVH | Pas de machine d'exécution dessus pour l'instant | Linux sans carte graphique : il ne remplace ni les tests Windows ni ceux de la RTX, et il héberge des services en ligne |

## Brancher une IA et guides de l'éditeur — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Réglages des logiciels d'IA | Une commande, `editor --mcp-lien <logiciel>`, et aucun jeton | Ces fichiers se partagent et se copient. Le jeton reste dans le `mcp.toml` de l'utilisateur, que lui seul peut lire |
| Trouver l'éditeur | Chaque éditeur ouvert écrit son port, sans jeton, dans le dossier de données de l'utilisateur | Le branchement marche quel que soit le projet, le port et l'ordre de lancement |
| Projet ouvert directement | Il garde ses propres clients et accepte aussi ceux de l'utilisateur | Sans cela, le même logiciel était refusé après un double-clic sur un `.seproj` |
| Écriture chez un autre logiciel | Texte montré, case à cocher, puis copie de l'ancien fichier. Impossible par MCP | Une IA ne doit pas s'ouvrir l'accès elle-même |
| Tests et parcours rejoués | Ils voient un ordinateur imaginaire (`Machine::sandbox`) | Un parcours lancé par une IA ne peut pas toucher les vrais réglages |
| Outils listés | Une trentaine, puis `tool_help` et `use_tool`. Liste complète pour Claude Code, qui les charge à la demande | Plusieurs logiciels et les modèles locaux débordent avec plus de 500 outils |
| Dépendances | `ureq` dans `se_mcp` et `toml` dans l'éditeur, déjà dans le workspace | Appeler l'éditeur ouvert, et modifier les réglages de Codex |
| Parcours guidés | Même règle que le tutoriel : ils regardent, sans agir | Les gestes appris servent ensuite |

## Déformation des véhicules — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Forme pliée | Le serveur envoie une courte liste de coups (`VehicleDamage`) ; chaque programme plie le modèle avec la même fonction (`damage::bent`) | Même épave chez tous pour quelques octets ; envoyer des sommets coûterait mille fois plus |
| Profondeur d'un pli | Raideur par mètre de largeur, croissante avec l'enfoncement, tirée des essais de choc (modèle de Campbell) | Loi connue et mesurée, un calcul par choc au lieu d'éléments finis |
| Obstacle étroit | Il engage au moins 0,7 m de caisse (`BEAM`) | Les longerons et la traverse répartissent l'effort : sans cela, un poteau à 45 km/h entrait de 1,1 m |
| Vitres et phares | Un seuil de déformation et un seuil de secousse par sorte ; le pare-brise feuilleté se fissure, les autres éclatent | C'est ce que font les vrais verres |
| Décor qui casse, objets poussés | La moitié de l'énergie perdue va dans la tôle (`SHEET_SHARE`) | Le partage exact demande les deux raideurs ; la moitié vaut pour deux corps comparables |
| Explosions | Elles touchent aussi les véhicules, par le même choc que le reste | Une seule règle de casse |
| Pièces tombées | 80 au plus dans le monde, les plus anciennes disparaissent | Coût borné quand 200 voitures se heurtent |
| Voitures affichées cassées | Pliage hors de l'image, voitures à moins de 70 m, 24 au plus | Aucune saccade au moment du choc |

Pour plus tard :

- la liste des coups d'une voiture repart en entier à chaque choc (7,7 Ko/s au pire) : n'envoyer que le nouveau coup ;
- un événement Luau `on_vehicle_damage` ; aujourd'hui, le message `vehicle_damage` reçu par `message.on` ;
- le temps déjà brûlé d'un moteur en feu n'est pas gardé dans la sauvegarde ;
- la forme de collision raccourcit avec l'avant et l'arrière écrasés, mais ne se creuse pas localement (trace d'un poteau, flanc enfoncé) ;
- les véhicules de l'atelier plient, mais n'ont pas de portières ni de pare-chocs à perdre ;
- coût d'affichage à mesurer sur une vraie carte graphique ;
- `longue_route::every_vehicle_drives_for_hours` échoue aussi sans la déformation (trains et voilier immobiles).

## Hélices et rotors à l'écran — 2026-12-22

| Sujet | Choix | Raison |
|---|---|---|
| Découpage | Même chemin que les roues : l'objet est séparé du modèle d'après son nom | Un seul mécanisme pour tout ce qui tourne sur un véhicule |
| Régime | Lu dans l'état du véhicule quand ce programme le connaît (rotor, gaz, moteur coupé, accident) ; sinon, un pilote à bord ou un engin qui bouge | Aucune donnée de plus sur le réseau |
| Vitesse dessinée | 200 m/s au bout des pales, au plus 40 rad/s à l'écran | Au-delà, deux images de suite montrent des pales arrêtées ou qui reculent |
| Haut régime | Pales qui s'effacent et disque transparent, qui ne jette qu'une ombre légère | L'œil voit un disque, pas des pales |
| Distance | 400 m pour un avion ou un hélicoptère, 70 m pour un bateau | Un rotor de 10 m se voit de loin |

Un modèle à squelette tourne avec ses propres clips. Le navigateur tourne les pales d'un modèle `.glb` avec les mêmes règles (`se_core::blades`) ; il ne connaît pas l'état du moteur et se fie au pilote à bord et au mouvement. Les engins sans modèle, dessinés par l'atelier, n'y sont pas encore affichés.

## Caméra du joueur — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Où elle vit | Crate `se_camera` (calcul pur) et composant `PlayerCamera` dans `se_ecs` ; branchée dans la course, le client en ligne et un système du solo | Une seule caméra à régler et à corriger, au lieu d'une par mode |
| Scène sans `PlayerCamera` | Rien ne change (caméra fixe en ligne, caméra de la scène en solo), sauf en course, qui l'utilise toujours | Les jeux et les tests existants gardent leur image |
| Priorité | Script client, puis ville, puis course, puis `PlayerCamera` | Un script qui prend la caméra la garde, comme avant |
| Souplesse | Solution exacte d'un ressort amorti pour une cible qui avance droit | Le même mouvement à 30 et à 240 images par seconde |
| Marcher vers le regard | `MoveInput.turn`, un octet (1/256 de tour) ; les deux axes tiennent dans un seul, le paquet garde sa taille | Huit directions fixes ne suffisent pas quand la caméra tourne librement ; le serveur calcule toujours le déplacement |
| Accident au ralenti | Seule l'image de sa propre voiture est retardée (`ShownPose`) ; la simulation et le réseau n'en savent rien | Le serveur reste seul juge, et l'image rattrape avant la fin de la vue |
| Ce qui arrête la caméra | Décor fixe et mobile piloté ; ni personnages, ni véhicules, ni objets qui roulent, ni troncs fins | Un objet qui passe ferait bondir l'image |
| Vue intérieure | Sa voiture n'est pas dessinée, sauf si `cabin` dit que le modèle a un habitacle | Les vitres d'un modèle sont opaques dans le moteur ; la vue marche ainsi avec toutes les voitures |
| Champ choisi par le joueur | Horizontal, en 16:9, de 60 à 100° | C'est l'habitude des réglages de jeu |
| Touche C en aéronef | Reste aux volets ; V change toujours de vue | La touche servait déjà |

## Défauts relevés en construisant l'aérodrome de démonstration — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Taille d'un modèle `.glb` au serveur | Lue dans l'en-tête du fichier (bornes de chaque objet), gardée en mémoire, relue si le fichier change | Le serveur n'a besoin ni des sommets ni des images ; un en-tête pèse quelques Ko |
| Distance de vue d'un grand modèle | Coin le plus éloigné × échelle, en plus de la distance habituelle | Même règle que les collisions et les formes de base ; `NetReach` reste prioritaire |
| Erreurs des scripts d'un joueur | Envoyées au serveur, 50 différentes au plus, la même une fois par minute | Un joueur malveillant ou un script en boucle ne doit pas remplir le journal |
| Passage du son | 600 points explorés au plus par recherche (40 avant) et 120 par mise à jour ; au-delà, un passage déjà connu attend | 340 suffisent pour 25 pièces meublées sans plafond, et l'image ne doit pas sauter |
| Avion avec aide | Inclinaison limitée à ce que l'aile porte à cette vitesse (marge de 20 %) ; manche et palonnier retenus près du décrochage, incidence tenue sous 11,5° | C'est ce que fait une protection de domaine de vol ; sans aide, rien ne change |
| Lampes sur les plantes | Surface mate, mêmes grappes et cartes d'ombre que les objets ; une lampe ombrée par rayons les éclaire sans ombre | Un rayon par feuille coûterait trop ; à revoir si un arbre éclairé à travers un mur gêne |

## Grande carte en ligne, à l'arrêt — 2026-12-22

| Sujet | Décision | Raison |
|---|---|---|
| Objets reçus à comparer | Le passage de contrôle (une image sur 16) ne relit que les composants écrits depuis le précédent, d'après les marques de changement de l'ECS | Un script qui change un objet reçu est toujours corrigé, et un décor immobile ne coûte rien |
| Tissus simulés et budget de mémoire vidéo | Leur modèle est dynamique : toujours en mémoire vidéo, hors du streaming | La simulation écrit dans son tampon ; un modèle en attente n'en a pas |
| Image déjà montrée | Le fil de rendu attend l'état suivant au lieu de la redessiner | La redessiner retarde la prochaine et gonfle le compteur |

## Lampes d'un grand décor en plein jour — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Projecteurs et panneaux | Rangés seulement dans les grappes que leur faisceau peut toucher (`Beam`), au lieu de toute la boule de leur portée | Gain exact : l'image est la même au point près |
| Lampe couverte par le soleil | Pas de coupure automatique | À 8 m sous un lampadaire de 6 500 lumens, sa lumière vaut encore environ un dixième du soleil du moteur, et davantage à l'ombre : la couper se verrait. La portée reste au créateur du jeu |

## Ouverture d'un jeu 3D — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Modèles d'un jeu dans une fenêtre | Lus et préparés sur d'autres fils, un quart des cœurs pendant la partie ; l'objet apparaît quand son modèle est prêt | Figée plus de 3 s, la fenêtre perdait sa connexion et recevait tout le monde à nouveau. Une capture attend toujours tout |
| Images lointaines des personnages de foule | Un seul moteur 3D les photographie toutes, sur un autre fil ; en attendant, le personnage passe par le rendu ordinaire | Deux moteurs complets étaient créés par modèle. Images identiques à l'octet (essai) |
| Shaders | L'écran d'attente compile ensemble ce que la scène montre ; les autres variantes des matières se créent pendant le jeu, sur un quart des cœurs. Un objet qui en demande une avant l'heure la fait passer devant et apparaît quand elle est prête ; s'il lui manque ses couches ou son style, il se montre d'abord sans eux. Hors écran, tout est compilé d'abord (au téléphone aussi jusqu'au 2026-12-26, voir la phase 147) | Une cinquantaine de variantes du même shader faisaient 85 % des 290 s de calcul, pour quelques-unes montrées. Le cache du pilote ne suffit pas : sur le PC de mesure (NVIDIA, cache d'un gibioctet plein), rien n'était repris au deuxième lancement |
| Tracés des reflets et des vitres | Compilés à côté dès que le moteur 3D est créé, pendant la lecture des modèles ; seulement en réserve si la qualité s'en passe. Demandés en jeu avant d'être prêts, l'image se dessine sans eux | Créés l'un après l'autre avec le moteur, ils prenaient environ 6 s et 3,5 s sur 10 s de création (RTX, pilote sans cache) |
| Liquides | L'écran d'attente ne compile que ceux que la scène montre ; un liquide apparu avant l'heure se montre quand il est prêt | Eau, écoulement et cuves prennent 5 à 7 s chacun (RTX, pilote sans cache). Mesuré ensuite : l'attente ne raccourcit pas |
| Changement de qualité avant la fin | L'ancien réglage d'ombres par rayons et de MSAA reste jusqu'à ce que les pipelines du nouveau sachent dessiner le décor | Sinon l'image s'arrêterait plusieurs secondes |
| Shaders et modèles | La compilation commence dès que les réglages de la scène sont là (1 s d'attente au plus), sur la moitié des cœurs, pendant que les modèles se lisent | L'une attendait l'autre sans raison |
| Shaders préparés à côté du jeu (2026-12-24) | Pour les réglages en cours : les variantes des modèles chargés, un verre simple, et les liquides dès que la scène en montre un. Le reste (couches, style, verre animé, reflets tracés, autre MSAA, autre sorte d'ombres) se compile quand un objet ou un réglage le demande ; l'ancien réglage reste jusqu'à ce que tout ce que montre la scène soit prêt. Un rendu hors écran compile encore tout | Avec les ombres par rayons, huit variantes des matières prennent 6,5 à 6,8 s chacune (RTX 5070 Ti, « haut », pilote sans cache), et une image de 21 à 33 ms revient pendant qu'elles se compilent. Contrepartie, au premier lancement : ce qui apparaît pour la première fois arrive quelques secondes plus tard (une première eau : 2 s) ; un objet mouillé ou enneigé se montre d'abord sec. Mesuré (RTX 5070 Ti, 1080p, sans cache, pire image des 25 premières secondes, médiane) : averse « haut » 28,2 → 15,3 ms, orage « haut » 24,3 → 17,9 ms, averse « moyen » 21,5 → 8,7 ms. Des images isolées de 26 à 28 ms restent, et un gel de 263 ms, 1 fois sur 8 sous l'orage, n'a pas de cause connue |
| Tombée de la nuit et aube (2026-12-25) | Une image garde les matières de la précédente, avec ou sans ombres par rayons, jusqu'à ce que celles qu'il lui faut soient prêtes pour tout ce que montre la scène | Sans ombre du soleil ni d'une lampe, le dessin se passe des rayons et demande d'autres pipelines : le jeu gelait 2,4 s (RTX, première version de la règle ci-dessus). Mesuré ensuite, sans cache : pire image de 33 à 34 ms à la tombée de la nuit, de 13 à 21 ms à l'aube. Contrepartie acceptée, au premier lancement : dans une scène ouverte de nuit, l'ombre d'un verre n'apparaît qu'environ 7 s après l'aube ou l'allumage d'une lampe |
| Durée de la barre d'attente | Elle suit la scène : 20 s au plus par étape, 3 images de préparation au plus | Un monde qui ne cesse d'arriver se joue quand même |
| Champs de plantes | Un modèle préparé une fois par espèce et partagé (`FieldModel`) ; en jeu, les champs se créent en 3 ms par image environ, une capture les a tous | Chaque petit champ refaisait ses niveaux de détail et son image lointaine : 0,6 s d'affilée. Images identiques à l'octet (essai) |
| Fusion du décor lointain (HLOD) | Une fenêtre n'attend jamais une fusion ; un rendu hors écran l'attend au bout de 8 images | L'attente figeait l'image jusqu'à 1,6 s sur un petit processeur. Les objets séparés restent affichés en attendant |
| Cache de shaders du moteur (`PipelineCache`) | Pas ajouté | Vulkan seulement et une fonction `unsafe`. Les pilotes ont le leur, qui peut être plein : à revoir si l'ouverture reste trop longue |

## Dix essais de physique de référence (phase 179) — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Place dans la feuille de route | Phase 179, feuille de route 3, à part de la phase 174 | Demande du mainteneur. Le banc sert au solveur actuel comme au futur, et ne doit pas attendre celui-ci |
| Fichiers de référence | Dans le dépôt, `docs/reference-physique/` : README du mainteneur inchangé, dix CSV et dix vidéos (environ 9 Mo) | Les tests ont besoin des CSV, et un contributeur doit pouvoir comparer à l'œil sans demander les vidéos |
| Ce qui fait foi | Les CSV ; les vidéos ne servent qu'au contrôle visuel | Écrit dans le README fourni |
| Air et ailes | Paramètres imposés pendant l'essai seulement ; les lois du moteur ne changent pas | La référence prend un coefficient fixe et 1,225 kg/m³. Le moteur calcule la traînée d'une boule selon sa vitesse, avec l'air à 20 °C |
| Décollage (09) | On juge la vitesse à laquelle les roues quittent le sol | Dans le CSV, l'avion quitte le sol à 30,0 m/s, mais la portance seule ne dépasse le poids qu'à 30,7 m/s : la traction, inclinée, porte le reste |
| Flottaison (08) | On laisse l'objet se calmer au-delà de la fin du CSV avant de juger la part immergée | À la dernière image, la glace oscille encore (88 % immergés pour 92 % au repos) |

## Écrans de chargement (phase 180) — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Format | Un écran `.seui` ordinaire, relié à l'avancement réel | Thèmes, traductions, éditeur et outils `ui_*` existent déjà ; aucun nouveau format |
| Part de chaque étape dans la barre | Durées mesurées au lancement précédent sur la même machine | Le nombre de fichiers ou de shaders ne dit rien du temps : au PC de mesure, un seul shader de reflets prenait 6 s |
| Attente ajoutée exprès | Possible, coupée par défaut | Elle sert à laisser lire une astuce, mais le joueur ne doit pas attendre sans que le créateur l'ait voulu |

## Corps et voiture de référence (phases 181 à 183) — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Découpage | Trois phases : corps (181), comportement de la voiture (182), mécanique visible (183) | Une phase est une tâche. Le banc de la voiture ne doit pas attendre les pièces du moteur |
| Vidéos | Copies allégées dans `docs/reference-corps-voiture/` (720p, sans son, environ 13 Mo) ; les originaux restent hors du dépôt | Les originaux pèsent plus de 100 Mo, et ces vidéos ne servent qu'à l'œil |
| Doublons | Les douze séquences de la voiture sont dans la vidéo longue, seule gardée. La vidéo de physique reprend les dix essais de la phase 179 : rien d'ajouté | Vérifié sur les durées et les images |
| Valeurs | Lues sur les panneaux affichés et mises en tableau dans le README | Aucun fichier de mesures n'accompagne ces vidéos |
| Tolérances | 15 % sur les charges de la voiture, 30 % sur la force d'une chute | Les charges affichées ne donnent pas toutes le même centre de gravité ; un maximum lu sur des images espacées peut être trop bas |
| Son du moteur | Pas de référence sonore | Le son de la vidéo n'a pas pu être écouté. La phase 183 compare la fréquence calculée à celle des combustions |
| Chair | De l'image, calculée par chaque client ; la chute reste au serveur | Le résultat du jeu ne doit pas dépendre d'un détail visuel, et le réseau n'y gagne rien |

## Simulation à détail variable (phases 184 et 185) — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| But des phases 181 à 185 | Coller au vrai comportement, avec un coût en millisecondes à tenir dans chaque critère | Demande du mainteneur : le plus réaliste possible, et très optimisé par nos propres techniques |
| Socle commun | Une phase à part (184), faite avant les corps, la voiture et les liquides | Sinon chaque système réinvente ses niveaux de détail et se dispute le temps de calcul |
| Ce qui règle le détail | L'erreur commise, à l'écran pour l'image et en unités physiques pour ce qui touche | La seule distance laisse un choc lointain faux et un détail caché trop cher |
| Serveur | Seuils physiques seulement, jamais la caméra ni la puissance d'une machine | Le résultat doit rester le même pour tous, et déterministe |
| Rapport avec la phase 99 | Elle reste : fréquence par objet entier. La 184 agit à l'intérieur d'un objet | Les deux gains s'ajoutent |
| Budgets chiffrés | Objectifs, pas mesures ; les coûts actuels des liquides viennent du PC fixe, le 2026-12-23 | À confirmer au début de chaque phase, dans la même séance que la mesure de départ |
| Origine des techniques | Les nôtres ou des articles cités, aucun code repris | Règle du mainteneur |
| Premier système branché | Les objets mous de la phase 119, dans la part « jeu » : le budget compte un coût de référence, pas le temps mesuré | Le serveur doit donner le même résultat sur toutes les machines |
| Marge des objets mous | 0,06, 0,03, 0,0075 ou 0 (calcul complet) ; 0,0075 d'office pour un objet de 60 cm, 0,03 pour un objet de 30 cm | À 0,015, sur 96 chutes d'un bloc de 60 cm sur un autre, celui du haut finissait en moyenne 10 mm plus loin qu'au calcul complet, contre 4 mm à 0,0075, dans le bruit de la mesure. Cela coûte 14 % de plus sur un bloc et 25 % sur un tas. Pour deux blocs de 30 cm, l'écart moyen est de 5 mm en haut et de 1 mm en bas |
| Juger un tas | Écart comparé à celui du calcul complet lâché 0,1 mm plus haut | Un tas est chaotique : le calcul complet lui-même ne retrouve pas sa place |
| Juger un bloc posé sur un autre | Moyenne de 24 chutes décalées de quelques millionièmes de mètre, comparée à celle du calcul complet : 6 mm pour le bloc du bas, la moitié de l'écart du calcul complet avec lui-même pour celui du haut | Un bloc tombé à plat ne penche d'aucun côté et l'arrondi décide : le calcul complet seul finit à 12 ou à 20 mm selon ce décalage, ou selon le système. Une seule chute passait sous Linux et échouait sous Windows |
| Cadence des objets mous calmes | Inchangée : quatre calculs par sous-pas, même au repos | À trois ou à deux, une balle finissait 20 à 90 cm plus loin, pour un gain d'un quart au plus |
| Partage entre les fils | Un objet mou isolé est résolu en entier par un seul fil | À quatre fils, près de la moitié du temps se perdait à s'attendre entre deux étapes |
| Temps d'une image | Un seul réglage pour le rendu et les simulations ; tiré de l'écran d'office, et un tick entier y est compté | Deux budgets séparés se disputeraient la même image |
| Limite impossible | Appliquée au mieux, et la réponse dit ce que coûte le calcul le plus grossier | La refuser laisserait sans limite ; la promettre serait faux |
| Vue des zones | Une boîte par zone, du bleu (grossier) au vert (au plus fin) ; rouge quand la limite fait dépasser l'erreur permise | Se lit sans légende, et le rouge ne sert qu'aux vrais défauts |
| Objets mous sous un budget trop court (phase 184) | Deux niveaux de secours de plus : moins de sous-pas pendant un choc, forces plus approchées. Le coût prévu compte 2,5 fois un vol pour un objet posé, 4,3 fois pour un choc | Un choc coûte cinq fois un vol et le budget l'ignorait. Mesuré : pires pointes divisées par 2,6 ; ces niveaux ne servent que si une limite l'exige |
| Un objet mou en plein choc (phase 184) | Les personnages et les objets rigides se calculent pendant ce temps, sur les autres cœurs, au lieu d'attendre qu'il ait fini | Un choc coûte cinq fois un vol et un seul cœur le calcule. Les deux parts ne partagent rien de mobile : même résultat au bit près, un pas de jeu de la scène complète passe de 38,1 à 35,3 ms sur les 4 cœurs du conteneur |
| Charge qui double d'un coup (phase 184) | Quatre images de suite à plus de 1,2 fois le temps visé font baisser aussitôt la qualité, d'un palier par cinquième de temps à rendre ; au-delà de 3 fois, c'est un incident, ignoré | L'attente d'une demi-seconde puis d'une seconde par palier mettait plusieurs secondes à revenir sous le budget ; la phase demande 0,25 s. La remontée reste lente |
| Banc de la ville (phase 184) | Le budget est le temps d'image de la ville elle-même, sans aucune marge, puis 16,6 ms ; la cadence d'une image plus courte que le budget est celle du budget | C'est le cas le plus dur : avec de la marge, doubler un système ne coûterait rien et l'essai ne prouverait rien |
| Mesures sur le PC fixe, 28 décembre 2026 (phase 184) | **La phase reste ouverte.** Tenu : 10 000 zones en 0,089 ms (but 0,2). Manqué : objets mous, liquides, tissus et chair ensemble 4,2 à 4,3 ms de processeur par image (but 4) ; objets mous 2,2 à 6,5 fois plus rapides selon la scène (but 3 partout) | Ryzen 7 9800X3D et RTX 5070 Ti, 1080p « haute ». Dans la scène, le processeur limite, et le budget n'allège presque que l'image. Ville : incendies doublés, 11 à 13 % de cadence perdue sans budget, rien avec ; foule, voitures et pluie doublées n'y coûtent rien de mesurable, donc ne prouvent rien. Caméra, sur 8 s au lieu de 30 : 0,9 % des pixels au plus s'écartent du calcul complet. Charge doublée d'un coup : pas encore jugée, voir plus bas |
| Après ces mesures (phase 184) | Dessin allégé : surface d'un objet mou écrite comme un polynôme (0,1 ms puis 0,033 par objet), peau des gouttes répartie entre les cœurs (18 000 gouttes, 84 ms puis 23, maillage identique à l'octet près). Banc de la ville porté à 1 500 piétons, 400 voitures (350 depuis) et 50 mm/h ; caméra de 30 s en 640x360 | Mesuré dans un conteneur de 4 cœurs, pas encore sur le PC fixe : rien ne dit que le but de 4 ms est tenu |
| Cellules des objets mous calculées par quatre (phase 184) | Essayé, retiré | Aucun gain au-delà du bruit sur trois scènes : le temps est réparti entre une vingtaine d'étapes, aucune ne domine |
| Charge doublée d'un coup, façon de mesurer (phase 184) | Le banc `banc_scene --mode surge` ouvre une vraie fenêtre, joue en temps réel et relève le temps entre deux images montrées. Les chiffres du 28 décembre (retour en plus de 2 s, image la plus longue de 2,3 à 4,4 fois le budget) sont écartés | L'ancien banc, hors écran, calculait le tick puis l'image, l'un après l'autre. Le jeu dessine sur son propre fil pendant le tick depuis la phase 122 : ces chiffres ne le décrivaient pas. À refaire sur le PC fixe |
| Secondes mesures sur le PC fixe, 28 décembre 2026, 778b4e79e (phase 184) | **La phase reste ouverte.** Objets mous, liquides, tissus et chair ensemble : 4,54, 4,19 et 4,25 ms par image (but 4) ; 3,78 ms avec un budget de 8,3 ms. Un système doublé, sans budget, coûte 3,5 % de cadence (tissus) à 21 % (personnages) pour un but de 5. Charge doublée d'un coup, budget de 5,73 ms : moyenne de 4,70 à 5,10 ms, donc tenue ; retour en 0,60 à 3,97 s et jamais pour les liquides (but 0,25), image la plus longue de 2,0 à 4,9 fois le budget (but 2) | La moyenne tient, ce sont des images isolées qui dépassent. Le banc ne disait pas si elles existaient déjà avant le double : il le dit maintenant. Non mesurés : feux et objets mous doublés d'un coup (carte graphique perdue), caméra de 30 s (coupée à 12 minutes), voitures, pluie et incendies de la ville (rues trop pleines pour 800 voitures, ramenées à 700) |
| Carte graphique perdue pendant ces mesures (phase 184) | Un maillage déformé change de version : la structure de rayons qui le contient est refaite avec lui | wgpu refusait l'image entière quand un objet mou se déformait sans changer de place (« Blas is newer than the containing Tlas »), et les structures de cette image passaient pour construites. Reproduit et corrigé dans un essai ; que ce soit la cause de la perte n'est pas prouvé, le prochain passage sur le PC fixe le dira |
| Liquides sur leurs propres fils (phase 184) | Quatre fils réservés à partir de seize fils de calcul, aucun en dessous ; `se_core::set_beside_threads` pour changer | PC fixe, liquides doublés d'un coup, deux passages, image la plus longue : 20,95 et 24,88 ms sans fils à part, 14,50 et 13,67 avec quatre (1,9 et 1,8 fois le budget, but 2), 12,58 et 11,64 avec huit. Huit restent plus souvent au-dessus du budget (62 et 48 % du temps, contre 18 et 42 sans, 7 et 28 avec quatre). Tick : 11,0 à 11,3 ms dans les trois cas ; rien de clair pour les autres systèmes. Sur les 4 cœurs du conteneur, un fil réservé allonge de rares images (13 à 24 ms au lieu de 4). Entre 5 et 15 fils : pas mesuré, donc éteint |
| Troisièmes mesures sur le PC fixe, 29 décembre 2026, 9ce112c9b (phase 184) | **La phase reste ouverte.** Tenu : ville, 0 % de cadence perdue quand la foule, les voitures, la pluie ou les incendies doublent (but 5). Manqué : charge doublée d'un coup, budget de 7,48 à 7,62 ms, image la plus longue de 1,4 à 3,3 fois le budget (but 2) ; retour en 2,03 s au mieux (but 0,25) et aucun retour dans 5 cas sur 42, dont 4 pour les personnages | Aucune perte ni erreur de la carte graphique. Des images de 11 à 23 ms existent déjà avant le double, et le temps de retour date souvent ce dernier à-coup ordinaire. L'image de la scène prend 7,2 à 7,6 ms avant le double, contre 4,7 à 5,1 la veille : voir la ligne suivante. Pas refaits : le but de 4 ms ensemble, la caméra de 30 s |
| Temps d'image du 28 décembre 2026 (phase 184) | Écartés, ceux de 778b4e79e comme la moyenne « tenue » sous budget ; les 4,2 à 4,5 ms des systèmes à détail variable ensemble sont à remesurer | Trois versions alternées, quatre passages chacune (`scripts/compare-image-scene.ps1`) : 778b4e79e prend 5,8 ms par image mais la carte en refuse 61 à 65 % ; avec le seul correctif des rayons, 7,8 ms et aucun refus ; la version du 29 décembre, 7,5 ms, aucun refus, et un tick de 12,5 ms au lieu de 17,2 à 17,8. Une image refusée ne coûte presque rien : la scène paraissait plus légère qu'elle ne l'est |
| Hausse modeste de la charge (phase 184) | La qualité automatique compare au budget la durée de l'image, au plus 1,08 fois le temps de la carte ; 0,12 s d'images de suite à plus de 1,08 fois le budget retirent un palier | La carte seule était comparée au budget, alors qu'une image dure 0,5 ms de plus sur le PC fixe (7,46 ms pour 6,96) : la carte pouvait tenir le budget et l'image jamais. Entre 1,05 et 1,2 fois le budget, il fallait 0,5 s, puis 1,5 s par palier. Sur une charge simulée de 1,15 à 2 fois, retour en 0,25 s au plus ; voir la ligne suivante pour le PC fixe. Une image retenue par le processeur ne baisse toujours pas la qualité |
| Quatrièmes mesures sur le PC fixe, 29 décembre 2026, e94c7118b (phase 184) | **La phase reste ouverte.** Objets mous, liquides, tissus et chair ensemble : 4,07 et 4,13 ms de processeur par image (but 4), 3,83 avec un budget de 8,3 ms. Charge doublée d'un coup : retour en 0,25 s dans 2 mesures sur 14, image la plus longue jusqu'à 3,2 fois le budget ; ces deux relevés sont écartés, voir la ligne suivante | Aucune erreur de la carte. L'essai a joué sur un écran à 59 images/s : pendant un tick, une image ne sortait que toutes les 12,7 ms, au-delà du budget de 7,3 ms quoi que fasse le moteur. Avec des images de 7,0 ms autour, une seule porte la moyenne de six images à 7,95 ms, pour un seuil de 7,62. Le banc joue désormais au moins au rythme d'un écran à 180 images/s et dit si les images longues tombent pendant un tick, juste après ou entre deux. La qualité avait aussi déjà baissé avant le double (5,9 à 7,0 ms pour un budget de 7,3) |
| Cinquièmes mesures sur le PC fixe, 29 décembre 2026, avec (0f202aec8) et sans (d70e1681a) le changement de la qualité automatique (phase 184) | **La phase reste ouverte.** Le changement est gardé, sans gain annoncé. Charge doublée d'un coup, budget de 7,25 à 7,32 ms : retour en 0,25 s dans 4 cas sur 14 avec, 1 sur 14 sans (but : tous) ; image la plus longue sous 2 fois le budget sauf pour tout doublé (3,2 à 3,4) et les tissus (2,4 à 2,8), avec comme sans | Deux passages alternés par version (`scripts/compare-charge-doublee.ps1`), très variables. Temps au-dessus du budget après le double : tout 8 et 32 % avec, 29 et 35 sans ; liquides 6 et 8 avec, 13 et 21 sans ; personnages 48 et 9 avec, 50 et 0 sans. Pour les voitures, les tissus, les feux et les objets mous, ce temps est à peu près le même avant et après : le retour y date surtout un à-coup ordinaire de la scène. Trois cas partaient d'une image à 5,7 ms au lieu de 7 et reviennent tous aussitôt ; cause non mesurée |
| Pic quand la charge double (phase 184) | Un tissu au vent reprend la coupe d'un tissu de mêmes réglages déjà posé | Une coupe prend 5,6 ms dans le conteneur, et chaque drapeau refaisait la sienne : quatre posés d'un coup en prenaient environ 22 dans une seule image. Le pic de 18 à 21 ms mesuré sur le PC fixe est du même ordre ; que ce soit toute sa cause reste à mesurer. Un tissu vraiment nouveau paie encore sa coupe |
| Sixièmes mesures sur le PC fixe (phase 184) | 29 décembre, 809722a7d puis 363e502bb, un tour complet, le second interrompu. Tout doublé : image la plus longue de 23,7 à 13,6 ms (1,9 fois le budget) ; tissus : 18,0 à 12,0 ms. Systèmes à détail variable ensemble : 4,05 puis 4,04 ms pour un but de 4 | La coupe partagée supprime le pic des tissus sur cet essai, à confirmer. La surface des objets mous sur plusieurs cœurs ne change rien de visible : le bruit du banc (0,3 ms sur la chair) dépasse l'écart cherché. Le retour en 0,25 s est manqué partout. Une image isolée d'environ 20 ms existe avec et sans, cause inconnue. La phase reste ouverte |
| Septièmes mesures sur le PC fixe (phase 184) | 29 décembre, 809722a7d et 353cae177, deux passages chacun, alternés. Tout doublé, image la plus longue : 29,7 et 27,4 ms sans la coupe partagée, 17,7 et 17,0 avec (2,3 à 2,4 fois le budget, but de 2 manqué). Tissus : l'image de 22 à 25 ms à la pose disparaît | Le pic de création des tissus est réglé et confirmé. Le relevé des sixièmes mesures (1,9 fois) était un bon passage, pas la règle. Les images ordinaires de 11 à 13 ms sont surtout une attente de la surface, 4 à 8 ms : la carte finit les images d'avant ; ce n'est pas du calcul de l'image. Il reste, dans les deux versions, de rares images isolées de 20 à 24 ms : l'une est une attente de la surface de 17,6 ms, une autre passe 15 ms hors de l'image, cause inconnue. Retour en 0,25 s : manqué dans presque tous les cas |
| Qualité automatique sans à-coup (phase 184) | Elle réagit dès 3 % de trop pendant un dixième de seconde (8 % avant), vise 5 % sous le budget, et redemande une baisse deux fois plus vite si la première ne suffit pas. Les textures du nouveau palier (cibles, cartes d'ombre, rayons) sont créées et rendues sur un autre fil ; l'image garde l'ancien palier une ou deux images de plus | Entre 3 et 8 % de trop, la règle d'avant attendait une demi-seconde, puis une seconde. Le changement figeait aussi une image, au pire moment : jusqu'à 11 ms de processeur de plus en 1080p dans le conteneur ; avec les textures prêtes, 0,1 à 0,7 ms de plus. |
| Huitièmes mesures sur le PC fixe (phase 184) | 30 décembre, 344702014 et b6b11f4fa, deux passages chacun, alternés. Tout doublé : palier 2 atteint après 0,66 et 0,36 s sans, 0,07 et 0,23 s avec ; moyenne d'une demi-seconde sous le budget dès 0,58 et 0,28 s, puis 0,07 et 0,20 s. Rendu dans l'image du changement : 10,0 et 8,3 ms de processeur, puis 4,1 et 5,2. Image la plus longue : 19,1 et 14,2 ms, puis 14,8 et 19,1 (2,1 à 2,9 fois le budget) | La réaction est plus rapide ; l'image la plus longue ne baisse pas nettement, but de 2 manqué. Retour en 0,25 s : 0 cas sur 14, puis 2 sur 14. Le palier 1 ne rend presque rien dans cette scène (carte à 6,0-6,3 ms avec ou sans) : il faut viser les passes qui coûtent vraiment. Des images isolées de 17 à 21 ms, dont 13 à 16 d'attente de la surface, existent dans les deux versions et avant le doublement ; c'est proche d'un rafraîchissement de l'écran à 59 images/s, hypothèse à vérifier. Une scène au ras du budget perd plus facilement un palier |
| Ce que retire chaque palier (phase 184) | Avec les rayons, le palier 1 rend 90 % des pixels par côté et la moitié des rayons (occlusion, rebonds, ombre du soleil, sondes de Lueur) ; le 2, encore 90 % ; le 3 coupe les reflets par rayons, le 5 les rebonds par pixel, le 6 tous les rayons de l'image. Sans rayons, rien ne change. Dès le palier 1, Lueur garde aussi son rythme calme (un voxel sur quatre) après un changement de la scène | En qualité haute, les rayons remplacent déjà SSR et SSAO : les couper au palier 1 ne rendait rien (huitièmes mesures). Le nombre de rayons par pixel tombe de plus de moitié au premier palier (essai `every_level_lightens_what_rays_cost`). Le gain réel, mesuré sur le PC fixe avec `banc_scene --mode levels`, est à la ligne suivante ; dans le conteneur, la carte simulée ne dit rien du prix sur une vraie. Non touché : l'éclairage complet par rayons de la qualité ultra |
| Neuvièmes mesures sur le PC fixe (phase 184) | 31 décembre, f1f43aef0 et cf45c3c58. Carte à chaque palier, de 1 à 6 : 0, -18, -25, -41, -53 et -46 % avant ; -16, -25, -37, -46, -58 et -58 % après (6,1 à 6,2 ms sans palier, 1 % d'écart entre deux passages). Tout doublé, deux passages chacun : temps au-dessus du budget 9 et 15 % avant, 3 et 2 % après ; image la plus longue 16,9 et 12,8 ms avant, 21,6 et 16,8 après (but : 13,1) ; retour en 0,94 et 3,96 s, puis 2,21 et 2,02 (but : 0,25). Un système ou tout doublé : retour en 0,25 s dans 2 cas sur 14 avant, 1 après ; image la plus longue sous 2 budgets dans 12 cas sur 14 avant, 11 après | Le premier palier allège enfin la carte et le budget est mieux tenu. L'image la plus longue ne baisse pas : elle est plus haute dans les deux passages, sans qu'on sache si c'est le hasard. Elle tombe à l'image du changement de palier et contient 4 à 11 ms d'envoi à la carte : c'est la prochaine piste. La passe la plus chère est la scène elle-même (2,4 ms sur 6,2), pas les rayons (0,4 de tracé, 0,3 de lissage). Au palier 6, le calcul des feux et fumées passe de 0,4 à 1,2-1,6 ms dans les deux versions, cause inconnue. La phase reste ouverte |
| Premier usage des textures d'un palier (phase 184) | Essayé et retiré : effacer les textures neuves sur le fil qui les crée, pour que le pilote leur donne leur place avant l'image qui s'en sert | Dixièmes mesures : l'image du changement de palier dure 8,4 ms en moyenne sans (16 cas) et 8,1 avec (14 cas), un écart qui ne se distingue pas du hasard |
| Dixièmes mesures sur le PC fixe (phase 184) | 31 décembre, 7f37d8f94 (main du lot 36 et nouveaux paliers) et 1bfa05daf (avec le premier usage à côté), toute la scène doublée 18 fois chacun, budget de 6,2 ms. Image la plus longue : médiane de 13,0 et 11,9 ms, au plus 27,2 et 18,4 ; sous 2 budgets dans 7 et 10 cas sur 18. Retour en 0,25 s : 4 et 1 cas sur 18. Carte aux paliers 1 à 6 : -5, -20, -32, -43, -56 et -51 % (5,1 ms sans palier, jusqu'à 8 % d'écart entre deux passages) | Aucune différence nette entre les deux versions, buts manqués. Le premier palier ne rend plus que 5 %, contre 16 aux neuvièmes mesures : le lot 36 a allégé la scène. L'image la plus longue n'est celle du changement de palier que dans 2 cas sur 36 : c'est le plus souvent une image plus tardive, avec 8 à 13 ms d'attente de la surface, et des images de 14 à 18 ms existent aussi avant le doublement. Prochaine piste : cette attente |
| Onzièmes mesures sur le PC fixe : l'attente de la surface (phase 184) | 31 décembre, 9197216a4, toute la scène sans doublement, écran à 59 Hz, 15 s par passage et deux passages par réglage. Synchronisation verticale : aucune image de plus de deux fois la médiane, au plus 20,4 ms pour 16,6. Immédiat : 4 à 9 images longues sur environ 2 500, au plus 18 à 30 ms ; les plus longues sont surtout parmi les quinze premières, puis viennent quelques images isolées de 12 à 22 ms, dont 8 à 18 d'attente de la surface et 2 de rendu. Synchronisation rapide : 120 images/s, une courte et une longue en alternance. 2 ou 3 images en attente : pas de différence | Les images longues isolées ne viennent ni du changement de palier ni du doublement : elles existent sans eux. Leur cause n'est pas prouvée, car la synchronisation verticale laisse plus de 10 ms de marge et peut les cacher, et ce banc ne donnait le temps de la carte que pour une image sur deux ou trois. Il suit maintenant chaque image sur la carte (`GpuImage`) et dit, autour de chaque image longue, si la carte travaillait ou attendait : à rejouer. Les réglages d'affichage du moteur ne changent pas, le but de deux fois le budget reste manqué en affichage immédiat |
| Douzièmes mesures sur le PC fixe : la carte autour des images longues (phase 184) | 31 décembre, e170c2e64, mêmes dix passages, toutes les images suivies sur la carte sauf 2 à 4 par passage. En affichage immédiat, 3 à 6 images longues sur environ 2 500. Autour de chaque image longue détaillée, le travail de la carte reste de 5 à 7 ms, comme d'habitude. Les plus longues (jusqu'à 30 ms) sont toutes parmi les quinze premières, souvent avec une pause de la carte de 4 à 22 ms. Ensuite, deux images à peine au-dessus de deux fois la médiane (12,6 et 13,1 ms), avec 7 à 8 ms dans l'envoi au pilote. Synchronisation verticale : toujours aucune | Sans charge doublée, aucune image longue ne vient d'un travail plus long de la carte : rien à alléger là. Les images isolées de 12 à 18 ms des onzièmes mesures ne sont pas revenues, leur cause reste ouverte. Reste à suivre la carte de la même façon quand la charge double, seul cas où le but est jugé |
| Treizièmes mesures sur le PC fixe : la carte pendant le doublement (phase 184) | 31 décembre, e170c2e64, toute la scène doublée 18 fois. Affichage immédiat, budget de 6,2 ms : retour en 0,25 s dans 4 cas sur 12, image la plus longue sous deux budgets dans 7 (1,7 à 2,9 fois). Synchronisation verticale, budget de 16,7 ms : 6 cas sur 6 pour les deux buts (1,2 à 1,4 fois), mais la carte n'y travaille que 5 à 13 ms. Les 4 retours réussis sont ceux où la qualité automatique a baissé de deux paliers (5,3 à 5,5 ms ensuite) ; dans les 8 autres elle n'en a baissé qu'un et l'image reste à 6,0 à 6,2 ms, collée au budget | Cause du retour manqué trouvée : le palier choisi, qui supposait 20 % rendus par palier quand le premier n'en rend que 5. Dans les images les plus longues, la carte garde un travail habituel (8 ms au plus) et de courtes pauses : elles attendent la surface |
| Choix du palier de la qualité automatique (phase 184) | Avec les rayons, le palier se choisit d'après la part du temps mesurée à chaque palier (100, 95, 80, 68, 57, 46 et 46 %), et non plus d'après 20 % par palier | Une hausse de quelques centièmes baisse donc de deux paliers au lieu d'un : l'image perd un peu plus de netteté, mais repasse sous le budget. Ces parts viennent d'une seule scène et d'une seule carte ; si elles sont fausses ailleurs, la réaction rapide suivante corrige. Sans les rayons, rien ne change. Mesuré ensuite : voir les quatorzièmes mesures |
| Quatorzièmes mesures sur le PC fixe : choix du palier (phase 184) | 31 décembre, e170c2e64 puis 1a745bf3d, alternés, toute la scène doublée 18 fois chacun, budget de 6,2 ms. Retour en 0,25 s : 3 cas sur 18, puis 8. Temps au-dessus du budget après le doublement : 1 à 16 %, puis 1 à 4 %, contre 0 à 24 % avant le doublement. Image moyenne ensuite : 5,4 à 6,2 ms, puis 4,5 à 5,6. Image la plus longue sous deux budgets : 13 cas sur 18, puis 11. Carte aux paliers 1 à 6, dans deux passages : -16 et -11, -24 et -19, -35 et -32, -46 et -42, -56 et -56, -53 et -49 % | Gardé : le premier palier seul (9 cas avant) laissait l'image au budget et ne revenait jamais ; il n'est plus choisi. Le retour est jugé sur la dernière suite de six images au-dessus du budget pendant tout l'essai : un à-coup ordinaire, qui existe aussi avant le doublement, suffit à le manquer. En moyenne sur une demi-seconde, les deux versions reviennent en 0,13 s au plus. L'image la plus longue ne s'améliore pas : 11 et 13 cas ne se distinguent pas. Buts laissés tels quels, non atteints. Le gain du premier palier varie de 5 à 16 % d'un passage à l'autre ; la part de 95 % retenue est la plus prudente |
| Calcul des objets mous, à résultat identique (phase 184) | Rapier et Parry modifiés : un contact dont la poussée ne change pas ne relit plus tout le corps (l'addition passait de 10 à 2 % du calcul d'un tas), les deux sens du frottement s'ajoutent en un passage, la matrice et son produit se calculent par colonnes entières avec AVX2, et les arêtes d'une surface qui se déforme sont numérotées une seule fois | Conteneur, un seul fil, médiane de cinq passages alternés : tas -17 %, objets épars -9 %, balle -16 %, bloc chargé -19 %, balle fine -19 %. Les écarts affichés au calcul complet (volume, places finales) sont les mêmes avant et après dans les cinq scènes. Le calcul complet accélère lui aussi : le rapport de trois demandé par la phase ne s'en déduit donc pas. Pas encore mesuré sur le PC fixe |
| Objets mous trois fois plus rapides qu'avant la phase (phase 184) | La matrice d'un objet n'est refaite qu'au-delà de 0,035 de déformation ou de rotation d'une cellule (0,025 avant) ; elle se résout particule par particule au lieu de ligne par ligne ; les paires de contact d'un objet mou sont distribuées une par une entre les fils, et non par lots de 64 ; la rotation d'une cellule s'arrête une étape plus tôt quand la précédente était minuscule | Conteneur, médiane de trois passages face à la version d'avant la phase (55c3e090c), à un puis quatre fils : balle 3,2 et 3,5 ; balle fine 4,8 et 4,2 ; bloc 7,0 et 6,7 ; tas 3,5 et 3,4 ; objets épars 2,8 et 2,8, donc encore sous 3. PC fixe : quinzièmes mesures ci-dessous. Le résultat change un peu : sur 384 chutes d'objets épars, l'écart moyen au calcul complet est de 15 mm (12 avec l'ancien seuil), l'écart de volume de 0,01 % au pire. À 0,075, un tas gagnait encore un cinquième mais l'écart montait à 22 mm : écarté |
| Nombre de fils d'un petit monde coûteux (phase 184) | Un fil de plus par milliseconde de tick au lieu de trois | PC fixe, 1er janvier 2027, seize objets mous épars, 10 s simulées, deux passages : 700 ms sur un fil, 409 sur deux, 311 sur quatre, 295 sur huit, mais 465 avec le choix automatique. L'objet mou étant devenu trois fois moins cher, son tick de 3,5 ms ne valait plus qu'un seul fil. Le seuil n'agit que sous 400 corps éveillés et ne change pas le résultat, identique quel que soit le nombre de fils. Un tick de moins de 2 ms reste sur un seul. Conteneur, 4 cœurs : aucune perte au-delà du bruit sur deux à seize corps. Confirmé sur le PC fixe (88aa226ce, deux passages alternés) : objets épars de 472 à 340 ms, tas de 781 à 569, balle fine et bloc inchangés, balle 4 % plus lente (91 puis 94 ms, cause non cherchée). Face à 55c3e090c : balle 3,8, balle fine 5,5, bloc 7,8, tas 4,6 et objets épars 3,4 ; le but de trois est tenu dans les cinq scènes |
| Fils gardés éveillés entre deux partages (phase 184) | Essayé, retiré | Conteneur : 8 % sur les objets épars, rien de net sur le tas, et des cœurs occupés pour rien à côté du rendu |
| Essais sans gain sur les objets mous (phase 184) | Retirés : calculer d'abord les objets les plus chers, guider la résolution approchée par la matrice déjà découpée | Aucun écart au-delà du bruit, ni en temps ni en précision |
| Quinzièmes mesures sur le PC fixe (phase 184) | 1er janvier 2027, a481edc7b (lot 39), « haute » 1080p. Objets mous face à 55c3e090c, un fil puis tous, moyenne de deux passages : balle 3,8 et 4,0 ; balle fine 5,6 et 5,6 ; bloc 7,9 et 8,1 ; tas 3,6 et 3,4 ; objets épars 3,3 et 2,4. Systèmes à détail variable ensemble, trois passages : 2,62 à 2,69 ms de processeur, 3,70 à 3,81 avec la carte graphique (but 4). Toute la scène doublée 18 fois, budget de 6,1 à 6,2 ms : retour en 0,25 s dans 9 cas, image la plus longue sous deux budgets dans 6 cas ; image moyenne sous le budget dans les 18. Caméra de 30 s en 640x360 : écart moyen de 0,161 sur 255 au calcul complet, 1,58 % des pixels au pire ; d'une image à la suivante, 1,23 % des pixels au plus changent de plus que dans le calcul complet | **La phase reste ouverte.** Tenu : les 4 ms. Manqué : objets épars sur tous les fils (3,3 sur un seul), retour en 0,25 s, image la plus longue. Dans 16 cas sur 18, une image dépassait déjà deux budgets avant le doublement : ces images isolées ne viennent donc pas toutes de la charge ajoutée. Les deux pires écarts de la caméra tombent sur les deux premières images ; le seuil de cet essai n'est pas encore fixé |
| Durée d'une image : au processeur et à l'écran (phase 184) | `banc_scene --mode surge` donne les deux. Au processeur : temps entre deux remises d'image. À l'écran : temps entre deux images finies par la carte, sans synchronisation verticale | Le processeur remet parfois deux images coup sur coup puis attend la surface 7 à 12 ms, alors que la carte les finit à un rythme régulier : cette attente ne se voit pas comme une image longue. Elle compte quand même, car l'instant du jeu montré par l'image est pris au processeur. Le but reste jugé sur les deux |
| Marge après une baisse de qualité (phase 184) | Une baisse vise 85 % du temps visé, au lieu de 95 % | Une charge doublée s'arrêtait souvent au palier 2, à 88 % du budget en moyenne, et les écarts ordinaires le dépassaient encore pendant 2 à 4 s. En échange, une hausse de 12 à 19 % descend au palier 3, qui n'a plus de reflets par rayons |
| Seizièmes mesures sur le PC fixe (phase 184) | 1er janvier 2027, toute la scène doublée, « haute » 1080p, budget de 5,7 à 5,8 ms. Marge de 5 % (142518fb0, 18 essais) puis de 15 % (f618f21c3, 17 essais, le dernier interrompu), passages alternés. Retour en 0,25 s au plus : 11 sur 18 puis 16 sur 17 au processeur, 17 sur 18 puis 16 sur 17 à l'écran. Image la plus longue sous deux budgets : 12 sur 18 puis 8 sur 17 au processeur, 18 sur 18 puis 16 sur 17 à l'écran. Après le double, 4,61 puis 4,16 ms par image | **La phase reste ouverte.** Le retour est presque toujours tenu. Une image de 31,4 ms, vue une fois avec la nouvelle marge, dépasse aussi à l'écran et fait manquer le retour de cet essai : voir « Fil de rendu gardé d'un tick à l'autre ». Une première mesure de 18 essais (82e71cc2e) ne vaut rien pour l'image la plus longue à l'écran : le banc y ajoutait à la première image les trois d'avant |
| Fil de rendu gardé d'un tick à l'autre (phase 184) | Le moteur de rendu est prêté à un fil permanent au lieu d'un fil créé puis attendu à chaque tick. À la fin du tick, le jeu le reprend aussitôt ; il n'attend que l'image en train de se dessiner | PC fixe, journaux des seizièmes mesures : cinq images de 21 à 31 ms dans le même essai, dont quatre passées pour 20 à 23 ms à attendre la fin de ce fil, tick fini et sans image en cours. La même attente ajoutait 1 à 6 ms à d'autres images longues ; elle y est maintenant nulle partout (dix-septièmes mesures) |
| Dix-septièmes mesures sur le PC fixe (phase 184) | 1er janvier 2027, toute la scène doublée, « haute » 1080p, budget de 5,7 à 5,8 ms, passages alternés, 18 essais par version : fil créé à chaque tick (f618f21c3), puis fil gardé (54e31bb99). Retour en 0,25 s au plus : 15 puis 16 au processeur, 17 puis 17 à l'écran. Image la plus longue sous deux budgets : 11 puis 13 au processeur, 17 puis 18 à l'écran. Plus longue image de tous les essais : 15,6 puis 13,0 ms au processeur, 13,2 puis 10,4 à l'écran. Attente du fil après un tick, sur les images de plus de 11 ms : 1,5 ms en médiane puis 0 | **La phase reste ouverte.** L'attente a disparu, mais un ou deux essais d'écart sur 18 ne prouvent pas de gain sur les deux buts. À l'écran, tous les essais tiennent les deux budgets ; au processeur, il reste l'envoi à la carte (5,4 ms au pire) et l'attente de la surface (8,4). Les images de plus de 20 ms des seizièmes mesures ne sont pas revenues, avec l'ancien fil non plus. Un passage refait : la mémoire de la carte avait baissé sa fréquence au démarrage |
| Seuil de l'essai de la caméra (phase 184) | L'écart moyen au calcul complet reste sous 0,5 sur 255, et les pires images ne s'écartent pas plus que deux calculs complets entre eux (`--mode sway` : objets mous, tissus et liquides décalés de 0,1 mm) | En dessous d'un demi-niveau, un écran 8 bits ne montre rien en moyenne. PC fixe, 640x360 : deux calculs complets diffèrent de 0,113 en moyenne sur 10 s, 1,58 % des pixels au pire et 1,23 % d'une image à la suivante, exactement les pires valeurs du détail variable sur 30 s. Elles tombent sur les deux premières images, où le rendu n'a pas encore de passé. Après la première demi-seconde, sur 10 s (54e31bb99) : écart moyen de 0,168, tenu ; d'une image à la suivante 0,20 % des pixels dans les deux cas, tenu ; au pire 0,62 % des pixels contre 0,32 entre deux calculs complets, **manqué**. L'essai n'est donc pas déclaré tenu |
| Limite atteinte pour la balle, le semis et le tas (phase 184) | Mesure du 28 décembre 2026, dépassée par les quinzièmes mesures ci-dessus : 2,9 fois plus rapides pour la balle, 2,2 à 2,7 pour le semis et le tas ; le but de 3 n'y est pas tenu, et la tolérance n'est pas relâchée pour l'atteindre | Leur temps se répartit sur une vingtaine d'étapes sans qu'aucune domine. Une tolérance double coûterait moins (14 à 25 % selon la scène), mais un bloc posé sur un autre finissait 10 mm trop loin |
| Limite impossible à tenir | La tolérance s'arrête là où plus rien ne s'allège, et la limite manquée est annoncée | Tolérer davantage ne ferait rien gagner et retarderait le retour au détail normal |

## Scripts en ligne — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Actions d'`input.toml` en ligne | Lues dans tous les jeux, plus seulement les courses | Un clic ou une manette ne faisait rien dans un jeu en ligne fait par un débutant |
| Sons demandés par un script de joueur | Joués par le moteur audio de la partie en ligne | Ils restaient en file sans que personne les lise |
| Journal des scripts du serveur | Écrit dans la console : 20 lignes par seconde au plus, une même erreur une fois par minute | Une erreur à chaque tick était invisible, et ne doit pas devenir illisible |
| `ui.set` | Vaut pour tous les écrans ouverts, et pour ceux qui ne le sont pas encore | Un score sous un menu perdait ses valeurs |
| Souris dans un script 2D | Un point du monde, `nil` en 3D ; `MousePoint` entre dans les parties rejouables | Un pixel ne sert à rien sans la caméra. En 3D, `on_click` et la visée au centre suffisent |
| Noms en 2D | Affichés d'office comme en 3D, au-dessus de l'image quelle que soit l'unité du jeu ; joueurs seulement, pas les robots | Le serveur ne connaît le nom que des joueurs ; `names = false` les retire |
| `xkbcommon-dl` dans `se_starter` (Linux) | Cherche la bibliothèque de clavier avant `winit` | `winit` panique sans elle ; la dépendance est déjà dans l'arbre par lui |
| Lignes du chat | Effacées après 15 secondes, de retour pendant la saisie | Elles cachaient le bas de l'écran toute la partie |

## Parcours d'un débutant pour la 0.2.1 — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Jouer, Exporter et le script ouvert | Enregistrés d'office avant de lancer, sans question | Le moteur lit les fichiers : un débutant voyait son ancien script tourner sans explication |
| Script changé ailleurs pendant qu'on le modifie | Rien n'est écrasé, un message le dit | L'IA et l'utilisateur peuvent écrire le même fichier |
| Version dont l'éditeur est ouvert | Renommée avant d'être remplacée ou retirée ; refus si le système l'interdit | Windows garde les programmes ouverts : l'effacement s'arrêtait au milieu |
| Raccourci refusé par le système | Un avertissement, pas un échec | Le moteur est installé et se lance |
| Raccourci absent | Le hub propose de le recréer, sans le faire d'office | Il a pu être retiré exprès |
| Mise à jour du hub | Livré dans `bin/` de chaque version ; posé par la mise à jour, ou par l'éditeur à son lancement | Les hubs déjà installés ne savent pas se remplacer : seul l'éditeur neuf peut le faire |
| Désinstaller une copie d'un autre dossier | Raccourcis et registre laissés à l'installation qui les possède | Ils sont uniques pour toute la session Windows |
| Association `.seproj` sous Linux | Par `shared-mime-info` et `xdg-mime`, pour l'utilisateur seulement | Même geste que sous Windows, sans droit administrateur |
| « Tout voir » en 2D | Au moins 10 m de haut, comme la vue d'un jeu sans caméra | Un premier carré de 1 m remplissait l'écran |

## Annotations des outils MCP — 2026-12-23

| Sujet | Décision | Raison |
|---|---|---|
| Où elles sont écrites | Champ obligatoire `hints` à côté de chaque outil ; table `WRITES` pour les services de gameplay | Un outil sans annotations ne compile pas, ou fait échouer un test |
| « Destructif » | Supprime ou écrase un contenu entier, même annulable, ou agit sans retour. Ajouter ou régler une valeur ne compte pas | Si tout était destructif, l'IA demanderait confirmation à chaque geste et l'annotation ne dirait plus rien |
| Outil à plusieurs modes | Le mode le plus risqué compte ; `use_tool` porte donc le pire cas | Le logiciel d'IA décide avant de voir les arguments |
| « Tourné vers l'extérieur » | Internet, Steam, serveur distant, joueurs connectés et textes qu'ils écrivent | Ce qui en revient n'est pas sûr, ce qui y part ne se reprend pas |
| Permissions | Inchangées | Les annotations informent, les permissions bloquent |

## Accueil au lancement — 2026-12-24

Demande de Thomas : un installeur animé qui soit la première page au lancement du moteur, dise s'il y a une mise à jour, et évite d'avoir deux raccourcis.

| Sujet | Décision | Raison |
|---|---|---|
| Programme | Le même binaire installe, puis sert d'accueil | Un seul raccourci, un seul programme à tenir à jour |
| Mise à jour | Proposée, jamais installée toute seule ; l'ancienne version reste | Un projet en cours ne change pas de moteur sans qu'on l'ait choisi |
| Vérification | À chaque lancement, dix secondes au plus, sans bloquer « Ouvrir » | Le moteur s'ouvre aussi vite sans Internet |
| Double-clic sur un `.seproj` | Va droit à l'éditeur | On a déjà choisi quoi ouvrir |
| Nom du fichier | Reste `SimpleEngine Setup.exe` | Les versions 0.2.x, le registre et l'association `.seproj` le cherchent sous ce nom |
| Raccourcis retirés par l'utilisateur | Pas recréés à la reprise | C'était son choix ; un lien de la page des versions les remet |
| Fermeture de l'accueil | Au signal de l'éditeur après sa première image (`SE_READY_FILE`) | L'écran ne reste jamais vide, et un éditeur qui plante est signalé |
| Animations | Rendu logiciel, sans dépendance nouvelle ; un interrupteur les coupe | Marche sans pilote graphique ; certaines personnes ne les supportent pas |

## Références calculées de la feuille de route 3 — 2026-12-24

| Sujet | Décision | Raison |
|---|---|---|
| Où elles vont | Phases 186 à 191, et critères ajoutés aux phases 182 et 183. Les phases 121, 176 et 177 ne changent pas | Le mainteneur les réserve à la feuille de route 3 |
| Fichiers du dépôt | Fiches, CSV utiles aux critères et réglages JSON. Vidéos, images EXR, sons et scènes dans la bibliothèque du projet | Le dépôt est public et doit rester léger à cloner |
| Valeur qui fait foi | La mesure ou la loi publiée, puis le CSV, puis la vidéo | Plusieurs calculs sont moins justes que les mesures : voiture trop molle, tas de sable à 30° au lieu de 34° |
| Tissu | Cibles gardées, avec des tolérances larges et la mention « sans mesure en face » | Aucun essai réel ne correspond à ce drapeau ni à ce vêtement |
| Liquides | La phase 185 ne change pas | Aucune vidéo de liquide dans ce lot |
| But de la feuille de route 3 | Fidélité aux références, coût presque nul et bon résultat sans réglage : trois critères par phase, tenus ensemble | Demande du mainteneur : du réalisme pour les débutants, dans un moteur fidèle et fiable |

## Feuille de route 3, phases 192 à 218 — 2026-12-24

| Sujet | Décision | Raison |
|---|---|---|
| Vingt-quatre idées validées | Vingt-deux phases, 196 à 217. Le budget commun complète la phase 184, les orages rejoignent la pluie en phase 194 | La phase 184 avait déjà un budget partagé, et `se_sky` a déjà éclairs et tonnerre : pas de doublon |
| Pneus | Phase 207 à part, et non dans la 182 | La 182 juge la voiture roue par roue ; chaleur, usure et éclatement demandent un banc de pneu seul |
| Premier travail | Phase 192, puis 184 | Sans tableau, une optimisation peut abîmer le réalisme sans qu'on le voie |
| Petite IA | Trois essais seulement : chair, plis, lumière. Les autres candidats attendent une feuille de route 3.1 ou 3.2 | Choix du mainteneur, selon les résultats des essais |
| Ce que la petite IA ne fait jamais | Rien qui décide du jeu, aucune loi simple | Même résultat pour tous les joueurs, et la formule est déjà exacte |
| Valeurs sans source confirmée | Écrites « à relever », sans nombre | Une cible inventée tromperait le tableau de fidélité |
| Coûts et tolérances | Choix de départ, à revoir après la première mesure sur le PC fixe | Aucun de ces systèmes n'existe encore |
| Hébergement des jeux et relais entre amis | Décidés par le mainteneur avant l'ouverture des phases 214 et 215 | Coût, modération et responsabilité lui reviennent |
| Indépendance vis-à-vis de `bevy_ecs` (phase 218) | Porte unique `se_ecs`, puis notre copie améliorée dans `vendor/`. Pas d'ECS écrit de zéro. README, wiki et site changent quand la copie est en place ; la licence et les auteurs de Bevy restent cités | Choix du mainteneur : l'indépendance avant la vitesse, sans récrire la partie la plus délicate du moteur |
| Dérivations | Les nôtres, dès l'étape 1 | Celles de Bevy cherchent `bevy_ecs` dans les dépendances de chaque crate : réexporter ne suffit pas |
| Forme de la porte | Mêmes noms de modules que l'ECS d'origine (`se_ecs::world`, `se_ecs::query`…), dans un seul fichier, `crates/ecs/src/door.rs` | Une branche en cours s'adapte par un simple remplacement ; l'étape 3 ne changera que ce fichier |
| Portée des dérivations | Seulement ce que le moteur utilise ; les autres (`Bundle`, `SystemParam`, `QueryData`…) refusent avec un message qui dit quoi écrire | Moins de code à maintenir, et jamais d'erreur sur un crate introuvable |
| Nom d'erreur | `se_ecs::error::SystemError` au lieu de `BevyError` | Le nom d'origine ne sort pas de `se_ecs` |
| Dépendances de `se_ecs_derive` | `syn`, `quote`, `proc-macro2` | Outils habituels des dérivations, déjà compilés par `serde` ; rien n'entre dans les programmes livrés |
| Banc de l'ECS (étape 2) | `banc_ecs`, à part de `banc_cpu` ; un processus par nombre de fils | `banc_cpu` mesure des règles du jeu ; le nombre de fils ne se choisit qu'une fois par processus |
| Part de l'ECS dans le tick | Relevée au profileur, en temps de calcul de tous les fils, pas en durée du tick | Le code de l'ECS est fondu dans les systèmes par le compilateur : un chronomètre par étape ne le voit pas |
| Ordre des améliorations de l'étape 3 | D'abord le lancement des systèmes en parallèle, puis la suppression et l'ajout ou le retrait de composants à un million d'objets | Ce que le premier relevé désigne ; à confirmer sur le PC fixe |

Choix de l'étape 3 (copie dans `vendor/bevy_ecs`), le 25 décembre 2026 :

| Sujet | Choix | Raison |
|---|---|---|
| Branchement | Dépendance par chemin dans `crates/ecs`, sans `[patch.crates-io]` | Seul `se_ecs` en dépend ; le `Cargo.toml` principal ne cite pas Bevy |
| Ce qui est copié | `bevy_ecs` seul ; `bevy_ptr`, `bevy_utils`, `bevy_platform`, `bevy_tasks` et `bevy_ecs_macros` restent ceux de crates.io | Rien à y améliorer pour l'instant, donc rien à maintenir |
| Réduction | Réflexion et dépendances inutiles retirées ; le code désactivé reste en place | La comparaison avec une nouvelle version de l'original reste simple |
| Répartiteur | Le fil appelant travaille lui-même et n'appelle de l'aide que pour des systèmes longs (30 µs) ou beaucoup de petits (150 µs) | Réveiller un fil coûte cent fois plus qu'un petit système |
| Systèmes qui s'attendent entre eux | Non garantis, écrit dans le `LISEZ-MOI.md` | Aucun système du moteur ne le fait, et c'est ce qui permet de ne pas réveiller de fil pour rien |
| Part de l'ECS rendue par MCP | Temps passé autour des systèmes (lancement, conditions, commandes), mesuré un tick sur cent. Le parcours des objets reste compté dans les étapes | Le compilateur fond ce parcours dans chaque système : seul un profileur le sépare |
| Suppression en masse | Lectures demandées d'avance au-delà de 16 384 objets de même composition | En dessous, tout tient dans le cache |

Ce qui prenait du temps dans un tick de Ville RP (le lancement des systèmes n'y changeait rien), corrigé le même jour sans changer un bit de l'état du monde :

| Endroit | Choix |
|---|---|
| Piétons près des voitures | Seules les cases où une voiture peut toucher le piéton sont lues, une à quatre au lieu de neuf |
| Grilles de la ville et de la circulation | `CellMap` (`se_core`) au lieu du hachage par défaut de Rust, qui protège contre des clés venues d'un attaquant : ici elles viennent des positions |
| Portée des objets qui bougent (`update_reach`) | Remesurée seulement si l'échelle change, et une fois toutes les 100 ticks pour suivre un modèle refait pendant la partie |
| Envoi aux joueurs | Seul le composant écrit est comparé au dernier envoi. L'avance d'une animation, écrite à chaque tick mais jamais envoyée, faisait remettre tout l'objet en JSON |

Mesure sur la machine de 4 cœurs, trois passages alternés de 250 ticks, 1 500 piétons et 400 voitures, sans joueur : tick médian de 8,0 à 6,1 ms. À confirmer sur le PC fixe. Ce qui reste se répartit entre la navigation (1,9 ms), les véhicules, la circulation et la ville (environ 0,5 ms chacun) et l'envoi aux joueurs.

Preuve sur le PC fixe, le 28 décembre 2026 (`scripts/mesures-ecs.ps1`, commit a700f6279 ; chiffres dans `vendor/bevy_ecs/LISEZ-MOI.md`) : compilation à égalité, même état à chaque tick à 1, 4 et 16 fils sous Windows, lancement des systèmes 71 à 85 % plus rapide sur plusieurs fils, et 41 lignes sur 42 sous la limite de +2 %. La dernière, lire un million d'objets au hasard, était à +4,0 % ; la lecture faite sur place, elle est à -4,6 % sur 100 lancements de chaque moteur (commit 3d546143e), avec une règle fixée avant la mesure. Compilation, rejeux et ticks de jeu n'ont pas été refaits sur ce second commit, qui ne change que l'endroit où le compilateur place cette lecture et ce que le lot 32 apportait.

| Sujet | Choix | Raison |
|---|---|---|
| Relevé de la part de l'ECS | Un tick sur cent, et une boucle à part pour les ticks relevés | Un tick sur dix ajoutait 17 % au lancement de systèmes vides sur un fil |
| Confirmer une ligne de l'ECS trop lente | 40 lancements de chaque moteur, alternés, médianes comparées ; la règle est écrite avant la mesure | Avec cinq ou dix lancements, la lecture au hasard passait de -4 % à +17 % selon le calcul choisi |

Premier relevé de l'étape 2, le 25 décembre 2026, sur une machine de 4 cœurs dans le nuage (indicatif ; les mesures qui comptent se font sur le PC fixe) :

| Opération, 1 fil | 100 000 objets | 1 000 000 d'objets |
|---|---|---|
| Créer un par un, par objet | 78 ns | 86 ns |
| Créer par lot | 44 ns | 46 ns |
| Supprimer dans le désordre | 171 ns | 409 ns |
| Parcourir en lecture | 1,4 ns | 3,5 ns |
| Accès au hasard | 13 ns | 53 ns |
| Ajouter puis retirer un composant | 209 ns | 577 ns |
| Trouver ce qui a changé | 0,5 ns | 0,5 ns |

Lancer un système vide coûte environ 50 ns sur un fil, et 5 à 6 µs avec l'exécuteur parallèle : 100 systèmes prennent alors 0,6 ms par tick.

| Partie mesurée | Part de l'ECS | Le reste |
|---|---|---|
| `banc_cpu`, ville de 1,06 million d'objets, 1 fil | 3,4 % | Navigation 93 % |
| `banc_cpu`, foule de 20 000 marcheurs, 1 fil | 4,0 % | Navigation 87 % |
| Ville RP sans joueur, partie lancée | 26 % | Ville vivante 22 %, circulation 16 % |

Dans Ville RP, le quart des 26 % vient d'un seul endroit de notre code : `assign_ids` interroge à chaque tick tous les composants connus pour chaque objet sans identifiant, dont les ressources. La première carte du vent, calculée d'un bloc au deuxième tick, bloquait la partie environ deux secondes ; elle est exclue de ce relevé.

Corrigé le même jour, sans changer un seul bit de l'état du monde (Ville RP, Dernier Virage et neuf parties enregistrées avant) :

| Endroit | Choix | Effet sur la machine de 4 cœurs |
|---|---|---|
| Carte du vent | Cases rangées en damier : une couleur ne dépend que de l'autre, donc plusieurs fils et calcul par paquets sans changer l'ordre des additions. Tous les cœurs seulement quand la partie attend la carte | 2,35 s à 0,53 s ; 0,81 s sur un seul fil. Ouverture de Ville RP : 2,7 s à 1,1 s |
| Mémoire de travail du vent | Environ dix nombres par case au lieu de sept pendant le calcul, toujours en un seul bloc rendu à la fin | Le prix du damier : environ 20 Mo de plus pendant le calcul de la plus grande carte |
| Voisins dans une foule | Recopiés case par case, tri par comptage, table de hachage pour les files | 4 à 14 % de la navigation selon la scène et la séance |
| Numérotation des objets | On part des composants de l'objet, une poignée, et non des centaines que connaît le registre | Dans le bruit de mesure sur le tick de Ville RP |
| Essai non gardé | Parcourir les agents case par case au lieu de l'ordre des identifiants | Aucun gain mesurable |

Mesures sur le PC fixe (Ryzen 7 9800X3D, Windows 11), le même jour, entre le moteur d'avant la phase (096850ef) et celui-ci (302f6b60). Médiane de cinq passages alternés pour `banc_cpu`, de trois pour Ville RP :

| Mesure | Avant | Après | Écart |
|---|---|---|---|
| `banc_cpu`, ville, 1 fil | 1,97 ms | 1,68 ms | -15 % |
| `banc_cpu`, ville, 16 fils | 0,79 ms | 0,69 ms | -13 % |
| `banc_cpu`, 20 000 piétons, 1 fil | 3,84 ms | 3,08 ms | -20 % |
| `banc_cpu`, 20 000 piétons, 16 fils | 2,35 ms | 1,88 ms | -20 % |
| Ville RP sans joueur, tick 600 | 3,35 ms | 3,19 ms | -5 % |
| Ouverture de Ville RP et quatre ticks | 1,61 s | 0,77 s | deux fois moins |
| Compilation du serveur, une seule mesure | 316 s | 320 s | +1,5 % |

Rejeu sous Windows : neuf parties enregistrées avec le moteur d'avant, identiques sur 200 ticks à 1, 4 et 16 fils ; Ville RP identique sur 400 ticks.

| ECS seul, PC fixe | 100 000 objets | 1 000 000 d'objets |
|---|---|---|
| Créer un par un, par objet | 54 ns | 46 ns |
| Supprimer dans le désordre | 69 ns | 139 ns |
| Parcourir en lecture | 0,4 ns | 0,4 ns |
| Lire un objet par son entité | 5,9 ns | 8,4 ns |
| Ajouter puis retirer un composant | 10,5 ns | 11 ns |

Lancer 100 systèmes vides prend 0,05 ms sur un fil et 1,44 ms sur quatre fils ou plus, soit 29 fois plus. C'est la première chose à améliorer dans l'étape 3. L'ajout et le retrait de composants, lents sur la machine du nuage, ne le sont pas ici : ils passent après la suppression.

## Licences des briques embarquées — 2026-12-24

| Sujet | Décision | Raison |
|---|---|---|
| Contenu de `LICENCES.txt` | Toutes les briques du programme livré, avec leurs textes, et une liste par programme et par système | MIT, Apache, BSD et les autres demandent de joindre leur mention à chaque copie, donc à chaque jeu vendu |
| D'où vient la liste | `cargo tree` par programme, dans un test, sans `cargo-about` ; liste générée versionnée dans le dépôt | Aucun outil de plus, et l'éditeur installé construit un jeu sans les sources |
| Licence au choix | La première acceptée dont le texte est fourni, MIT d'abord | Moins de texte à livrer, et les auteurs restent nommés |
| Licences acceptées | Celles qui vont avec la GPL v3 et avec un jeu fermé et payant ; la MPL 2.0 en fait partie, avec l'adresse des sources | Un créateur ne doit jamais découvrir une obligation cachée |
| Protocoles Wayland de KDE | Gardés et cités : leurs fichiers sont en LGPL 2.1, mais seules leurs interfaces entrent dans le programme Linux | La LGPL permet cet usage ; rien à changer pour le jeu |
| Valeurs des matériaux | Sources citées une à une dans `LICENCES.txt` | Certaines tables demandent de nommer leurs auteurs |

### Lampe dans une ampoule (24 décembre 2026)

| Sujet | Décision | Raison |
|---|---|---|
| Lampe placée dans un objet opaque | Une coque qui l'entoure à moins de 30 cm ne l'arrête pas, en ultra et dans l'image de référence | Un débutant met une boule brillante autour de sa lampe ; les cartes d'ombre faisaient déjà ainsi. Une caisse plus grande garde la lumière |
| Lumière ultra pas encore compilée | La partie commence avec la lumière de la haute qualité, puis passe en ultra toute seule | Au tout premier lancement, le pilote y passe plus d'une minute sur un seul cœur ; une image juste mais plus simple vaut mieux qu'une attente |

### Reflets en mouvement, ultra (24 décembre 2026)

| Sujet | Décision | Raison |
|---|---|---|
| Suivre un reflet d'une image à l'autre | Par la profondeur de l'image reflétée : distance pesée par la lumière, rapprochée par la courbure de la surface (mesurée sur les normales voisines), jusqu'à une rugosité de 0,8 | Suivi comme un dessin posé sur la surface, un reflet s'étale. La correction de profondeur selon la rugosité a été essayée et retirée : elle décalait les reflets de 1,5 pixel sur un sol, où l'éclat reste dans le plan de l'œil et de la lampe |
| Points très clairs dans l'anticrénelage temporel | Aucun rabais quand la lumière vient des rayons | Le rabais retirait 15 à 30 % du halo des lampes dès que la vue bougeait, et l'image changeait à l'arrêt. Le grain mesuré baisse aussi |

### Lumière ultra plus rapide, murs et chrome (24 décembre 2026)

| Sujet | Décision | Raison |
|---|---|---|
| Pixels laissés de côté par le plan | Un petit programme (`cs_surface`) retrouve leur surface et range les autres dans une liste ; le grand (`cs_light`) ne lance que la liste | Le grand programme coûtait 4 ms à lui seul sur une RTX 5070 Ti en 1080p, même sans rien éclairer |
| Ordre de la liste | Carré de 8 × 8 par carré | Dispersés, les rayons partaient en désordre : verre et métal ralentissaient jusqu'à un cinquième |
| Cadence en mouvement | Un pixel bien connu (12 tirages) est éclairé une image sur quatre ; une sur huit au-delà de 16 tirages si son grain est faible (`QUIET_GRAIN`), par carrés de 8 × 8 pour voir encore la lumière changer | Écart en mouvement monté de 0,002 au plus la première fois, de 0,001 la seconde, pour un cinquième de rayons en moins à chaque fois |
| Variance de la lumière diffuse dans le débruitage | Un quart au moins de la variance des voisins est gardé à chaque passage (`KEPT_GRAIN`) | Les voisins partagent une partie de leur grain : le lissage le croyait éteint trop tôt et laissait des taches larges. Les reflets, eux, y perdaient en netteté : ils gardent l'ancien calcul |
| Pixels par exécution dans la liste | Deux, comme sans liste | Avec un seul, une vue où 90 % des pixels sont à éclairer coûtait un tiers de rayons en plus. Mesuré sur RTX 5070 Ti : 8,2 → 7,1 ms de lumière en moyenne, image identique |
| Bord où le rayon et la scène tramée ne voient pas le même objet | Le rayon l'emporte si les deux objets sont connus des deux côtés dans les pixels voisins (`shared_edge`) | La scène tramée y restait et laissait des points clairs. Un objet absent des rayons (personnage, herbe) la garde |
| Reflet net sur une petite surface courbe | Deuxième mémoire de lumière, à cases huit puis trente-deux fois plus larges, sans l'éclairage direct (`CACHE_WIDE`, `CACHE_WIDER`) ; les autres cases ne sont lues qu'après 256 tirages ; toutes sont lues avec un décalage au hasard, la plus large au point même quand la lecture décalée tombe à côté de l'objet (sans décalage, ses cases se voyaient en carrés près de l'angle des murs) | Une boule de chrome montre des murs que rien d'autre ne visite : leurs cases fines ne se remplissaient jamais |
| Reflet net en mouvement | Sous une rugosité de 0,06, l'image d'avant est cherchée à la distance médiane que les pixels voisins trouvent dans cette image, et oubliée si elle montrait un objet à une autre distance ; le pixel est alors calculé à chaque image | La distance moyenne hésitait entre l'objet et le fond : traînée derrière chaque objet reflété. De 0,06 à 0,15 (sol mouillé), quatre tirages du passé restent, sinon le sol est granuleux. Écarté : la distance du seul pixel (un rayon isolé effaçait un bon passé) |
| Lumière diffuse gardée d'une image à l'autre | Sa part de soleil est remise au point de vue du moment, avec la formule de la matière (`relief.wgsl`, `seen_from_here`) | Une surface mate renvoie plus de soleil vers lui qu'à l'opposé : la moyenne gardait l'éclat vu d'ailleurs, et le sol changeait de luminosité en marchant (+3 niveaux sur 255 dans un sens, −2 dans l'autre) |
| Bord d'une ombre dans le lissage | Deux voisins ne se mélangent pas si le soleil atteint l'un et pas l'autre, et que leur lumière diffère de plus de 15 % du plein soleil (`SHADOW_EDGE`, `sun_part`) | Jugé sur le grain, le bord d'une ombre passait pour du bruit et s'éclaircissait ; jugé sur la seule lumière, un éclat de lampe passait pour une ombre et laissait des points clairs |
| Contours, vue immobile en ultra | Sur un contour, la moyenne des images ne prend que l'échantillon du pixel, pas ses voisins (`taa.wgsl`) ; ailleurs, elle garde le noyau | La gigue le promène déjà dans tout le pixel ; le noyau, plus large, faisait déborder le côté clair sur le côté sombre. Sur un mur uni, il efface du grain : sans lui, la salle des lampes passait de 0,050 à 0,057 |
| Lissage et tirages, vue immobile en ultra | Le lissage se resserre en 32 images là où le grain est très faible. Un pixel est éclairé à chaque image jusqu'à 24 tirages, puis une sur deux jusqu'à 48 (`STILL_DRAWS`) ou tant qu'il a du grain (`STILL_GRAIN`) | Le grain fin s'efface dans la moyenne, le lissage n'y enlevait plus que les ombres de contact ; le grain large, lui, restait en taches pâles |
| Passes de lissage | Trois en mouvement (1, 3 et 9 pixels), cinq à l'arrêt | Même justesse dehors et derrière une vitre, 0,001 à 0,002 d'écart de plus dans les pièces sombres et la rue (conteneur) |
| Bord d'un objet reflété, caméra en mouvement | Moyenne des neuf pixels, là seulement où un reflet net passe d'un objet à un autre, sauf autour d'une lampe (`soften_reflected_edge`) | Le reflet glisse sur sa surface : aucune image d'avant ne l'adoucit, et l'anticrénelage suit la surface, pas le reflet |
| Objet vu à travers une vitre ou dans un miroir | Son éclairage direct est toujours calculé ; seule la lumière qui rebondit est lue en mémoire, et dans des cases de taille normale derrière une vitre (`CACHE_PANE`) | Lue en entier, ou dans des cases huit fois plus larges, elle effaçait les ombres : 15 niveaux de trop derrière la vitre verte |
| Image dans une boule de verre en mouvement | Quatre tirages du passé au plus | Elle se déplace à sa façon ; une longue moyenne en gardait plusieurs copies décalées |
| Vitre vue par la caméra | Le reflet et la vue au travers sont suivis tous les deux ; la part opaque du verre reçoit le soleil à chaque tirage | Tirés au hasard, les rares reflets clairs mouchetaient la vitre |
| Points isolés dans les reflets par rayons (haut) | Ce qu'un pixel a de plus que ses voisins est partagé entre les neuf pixels autour de lui | Coupés, ils assombrissaient les longs reflets : écart 16,5 au lieu de 14,4 (sur 255) dans la rue mouillée ; partagés, 14,3 |
| Capture avec anticrénelage temporel | 16 images de la scène figée (`CAPTURE_FRAMES`) | Une image isolée n'a qu'un échantillon par pixel : lignes fines et nuages en pointillés, que le jeu ne montre pas |
| Moyenne d'un reflet net | Chaque nouveau tirage compte double (`SHARP_GROWTH`) | Les tirages des premières images, faits avant que la mémoire de lumière soit remplie, restaient en points clairs à l'arrêt |
| Départ des essais du banc | `--start game` commence comme un jeu | L'image isolée du départ (64 tirages sans mémoire de lumière) pesait dans la moyenne et cachait l'effet de ces réglages |

## Démos techniques dans le dépôt — 2026-12-24

| Sujet | Décision | Raison |
|---|---|---|
| Place des démos | Dans `main`, dossier `demos/`, et non dans un dépôt à part | Choix du mainteneur : ce sont des démos techniques, elles doivent suivre le moteur |
| `demos/` plutôt que `examples/` | L'installeur, l'image du serveur, les projets témoins et la liste des exemples de l'éditeur prennent tout `examples/` | Un débutant ne télécharge pas des centaines de mégaoctets pour rien |
| Images des modèles | Recompressées sans perte (`oxipng`), pixels vérifiés un à un | Dépôt plus léger, image identique |
| Modèles de voiture sans roues, et roues seules | Hors du dépôt | `blender/voitures.py` les refait ; aucune scène ne s'en sert |

## Marcher et courir comme une personne (phase 190) — 25 décembre 2026

| Sujet | Décision | Raison |
|---|---|---|
| Un nouveau composant, `Stride` | La foulée se calcule d'après le déplacement de l'entité ; les cycles d'une personne captée donnent le style | Un clip joué plus ou moins vite glisse dès que la vitesse, la taille ou la direction change |
| Départ du réglage `motion` | `nervous` | Les jeux existants ne changent pas, et une touche doit d'abord répondre |
| Élan du mode réaliste | 4,5 m/s², à ajuster | La fiche ne donne que l'arrêt (1,25 s, 1,60 m) ; ce choix atteint l'allure de marche en un quart de seconde |
| Virage | Le corps tourne à 150°/s au plus et ralentit à 0,55 m/s au-delà de 45° ; la hanche y ajoute 40 à 70°/s | Fiche `15_marche.md`, virage de 91° : 200°/s au plus au bassin |
| Essais de la marche | Arrêt, virage et escalier joués à douze moments du pas, sur cinq personnages | Un essai unique passait par chance : trois arrêts sur quatre glissaient de 1 à 3 cm |
| Dépassement d'une articulation | Signalé au-delà de 5° pendant un dixième de seconde, ou de 30° à tout instant | Un demi-tour en pleine foulée dépasse un instant la moyenne publiée, sans que l'œil le voie |
| Tirs sur un personnage à `Stride` | Tête, torse et bras jugés sur l'animation commune ; jambes jugées sur quatre moments du pas | Les pas naissent du chemin vu par chaque machine : serveur et tireur n'ont pas les mêmes au même instant. Tout le monde doit juger pareil |
| Demi-tour instantané du mode nerveux | Au-delà de 460°/s, le corps tourne d'un bloc, pieds compris ; ses appuis se lèvent de 3,5 cm pendant 0,12 s pour le suivre | Personne ne tourne aussi vite sur ses appuis : garder les pieds au sol croisait les jambes pendant une demi-seconde, et les faire pivoter au ras du sol traînait la semelle de 20 cm au départ de la course. Il reste en moyenne moins d'un vingtième de seconde, surtout en pleine course |
| Modèle qui regarde vers +Z (Mixamo) | Retourné par `Stride`, sauf assis ; rien ne change sans `Stride` | Le contrôleur, les PNJ et le réseau dirigent tous l'avant −Z : un personnage importé avançait à reculons. Limite : son geste pour se relever d'une chute physique n'est pas encore retourné |
| Course nerveuse à 6 m/s, changement de touche | Le glissement n'est pas jugé pendant l'instant où la vitesse saute (0,15 s) ; ailleurs, 2,5 cm au plus à 6 m/s, 1 cm à la marche | Passer de 6 m/s à zéro ou tourner de 90° en un pas de temps n'est faisable par aucune jambe. Un escalier pris à cette allure n'a pas de mesure humaine : la pointe d'un pied en l'air peut y traverser une marche un instant |
| Émote de tout le corps | Le personnage est debout quand elle s'efface | Deux écrans pouvaient reprendre la marche sur un pied différent |
| Réception d'un escalier | Moyenne des pics de la descente | La fiche donne une valeur pour l'essai entier, pas marche par marche |
| Taille | Même nombre de Froude : vitesses en racine de la longueur de jambe | Loi connue de la marche ; aucune animation à refaire |
| Limites d'articulation | Hanche en extension 23° partout ; pied fléchi à 40° et tourné de 25° à 45° quand il porte le corps, 20° et sans rotation pendant une chute | Valeurs publiées, citées dans `crates/anim/src/anatomy.rs` ; les anciennes coupaient une marche normale. Le poids du corps plie la cheville deux fois plus que ses muscles : laisser 40° à un corps qui tombe envoyait ses pieds dans les marches (24 défauts sur 3 600 chutes, 13 avec 20°) |
| Joueurs en ligne | `Stride` donné à l'arrivée, retiré si le jeu pose un `AnimGraph` ou `Allure` | Un débutant l'a sans réglage ; un jeu qui a ses propres animations les garde |
| Recherche du sol | Rien n'est cherché sur un sol plat, au loin ou pour un personnage assis | Le coût ne dépend que des pieds qui vont se poser |
| Mouvements captés dans le moteur | Trois cycles de la base CMU, 45 Ko, cités dans `LICENCES.txt` | Libres d'usage, y compris dans un jeu vendu ; seule la revente des données elles-mêmes est interdite |

## Chair, muscles et chutes de référence (phase 181) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Où la chair agit | Deux fois : des coussins amortis sur les os du ragdoll (serveur), et une nappe de cellules par membre pour l'image (client) | Le choc doit être juste pour tout le monde ; la forme de la peau n'est que de l'image et ne coûte rien au réseau |
| Calcul de la forme | Une grille par membre (8 × 6 à 24 × 16 cellules), volume rendu autour des appuis, et non les corps mous de `se_destruction` | Cent corps doivent tenir en quelques millisecondes ; le volume est gardé à 0,03 % près sur les sept chutes |
| Peau et décor | Le décor arrête aussi la peau au moment du dessin | Une cellule est trop large pour suivre une arête de marche. Au plus 0,5 mm dans le décor, contre 5 permis |
| Gonflement des muscles | Fait à l'envoi de la chair au GPU, d'après la tension | Aucun calcul de plus dans la nappe |
| Muscles sans ragdoll | Tension qu'il faut pour tenir la pose animée et suivre son mouvement | Un personnage qui marche n'a pas de couples physiques |
| Force au sol comparée à la vidéo | Moyenne sur 1/30 s | C'est ce qu'affiche la vidéo ; la pointe de l'instant est plus haute |
| Réglages des sept chutes | Départ choisi pour que les valeurs tiennent dans 16 directions, et non dans une seule | Une chute dépend des arrondis : un réglage juste dans une direction ne prouve rien |
| Départ du trébuchement | Aucun pied dans la poutre au lancement | Un pied déjà dedans éjectait le corps de 15 cm ou restait coincé |
| Départ de la réception roulée | 1,9 m/s vers l'avant et 1,8 vers le haut, au lieu de 2,6 et 1,0 | L'ancien départ finissait assis 3 fois sur 72, avec le bassin à +10 %. Le nouveau : 49 fois sur 72, bassin à +4 %, force à +2 % |
| Membre couché contre une marche | Deux rayons de côté cherchent la deuxième surface quand les trois sondes voient le même sol | Le bassin couché contre la poutre ne voyait que le sol : sa peau entrait de 9 mm dans le bois, 0,5 mm maintenant |
| Test de la chute à 100 km (proposé, remplace les bornes de la phase 113) | 40 chutes lointaines comparées à leur jumelle du centre, et à la même chute du centre dont la poussée change d'un millionième de m/s. Médianes : 0,2 mm au plus tant que les pieds appuient ; ensuite, moins de deux fois l'écart du centre | Une seule direction jugeait le hasard : après les nouvelles limites elle donnait 1,3 mm pour 1 permis au tick 15, et jusqu'à 1,4 m après deux secondes pour 0,6 permis. Mesuré : 0,04 mm au loin et au centre avant les chocs, 12,8 et 8,5 mm ensuite, 0,84 et 0,80 m à deux secondes. La distance n'ajoute presque rien aux chocs |
| Muscles du dessin | Plus larges que ceux du calcul (`FULL`) | Ils se touchent comme dans un corps ; la tension n'en dépend pas |
| Balayage de 1 200 chutes | 8 défauts permis au lieu de 5 | Sur 3 600 chutes, 16 défauts, tous un membre qui frôle un meuble ou une marche pendant une à trois images ; de 3 à 7 selon la série. À 5, l'essai jugeait le hasard des poussées. Avec la hanche de la phase 190 : 13. Les corps qui glissaient en se relevant ont, eux, été corrigés |
| Peau calculée une fois | Un calcul GPU range la peau finie de chaque corps à la suite des os ; ombres, image et vitesse la relisent | Chaque passe refaisait le calcul pour chaque sommet : 10 ms pour cent corps sur RTX 5070 Ti, pour 4 permises. Même image, sauf quelques bords d'un pixel (0,03 %) : la peau est rangée sur 16 octets par sommet. Sans shader de calcul, ou au-delà de 128 Mo de peaux, l'ancien chemin reste |
| Corps immobile | Ni sa chair, ni ses muscles, ni sa peau, ni son ombre ne sont refaits ; décor, muscles et finesse sont revérifiés toutes les 240 images, ou dès que sa pose change | Un objet qui touche un corps le fait bouger, ce qui le réveille aussitôt. Un décor qui s'approche sans le toucher peut attendre quatre secondes |
| Corps immobile sans chair visible | Il garde une clé, comme les autres, et donc son ombre | Sur cent corps au repos, cinq n'ont rien d'écrasé à montrer : le moteur les croyait en mouvement et redessinait toutes les ombres à chaque image |
| Coût sur RTX 5070 Ti, 1080p haute, 28 décembre 2026 (avec moins sans chair, toutes les ombres redessinées des deux côtés) | Dix corps en chute : 0,21 à 0,29 ms de processeur, 0,05 ms de carte graphique au plus ; cent : 2,05 à 2,12 et 0,31 au plus ; au repos, rien de mesurable avec le dessin, et 0,04 à 0,08 ms de processeur sans dessin pour cent corps | Permis : 2, 4 et 0,1 ms. Garder les ombres d'un côté seulement flatterait la chair. La marge au repos est mince : `banc_chair -- --bodies 100 --draw no` la remesure |
| Membre enfoncé dans un petit meuble qui bouge | Le corps et le meuble s'écartent, chacun selon son poids | Le bras devait plier le coude à l'envers pour en sortir : la butée l'y ramenait, et le poignet restait 2 cm dans un tabouret pendant trois ticks. Balayages de 1 200 chutes : 3 et 1 défauts au lieu de 5 et 4 |
| Corps de référence | MakeHuman / MPFB, CC0, préparé par `tools/corps/corps_reference.py` | Libre pour tous les jeux |

Écarts à la vidéo, relus avec la cheville de la phase 190 : le bassin est à 7 % près et la force à 19 % près, dans 16 directions. Après la réception roulée, le corps finit assis comme sur la vidéo dans deux départs sur trois (49 sur 72, vitesse de départ changée de 0,14 m/s au plus), sur le dos sinon ; après l'escalier, il finit sur le dos ou assis, genoux pliés, selon le départ.

## Tableau de fidélité (phase 192) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Place | Crate `se_fidelity`, sans carte graphique ; le client y ajoute les sondes de lumière | Les bancs de calcul tournent partout, et un jeu ne charge rien de tout cela |
| Tolérances | Celles des essais qui existaient déjà ; les fiches de référence pour les autres | Le tableau mesure, il ne règle rien |
| Ligne rouge | Hors tolérance, ou écart qui grandit de plus d'un quart de la tolérance face à la version la plus juste gardée | Comparer à la dernière version laisserait passer une dérive lente |
| Historique | Un fichier par machine, hors du dépôt ; une ligne rouge n'y entre pas | L'alerte reste jusqu'à la correction, ou jusqu'à ce que l'écart soit accepté exprès |
| « Proche » | Aucun écart au-delà de deux fois sa tolérance | Au-delà, c'est « à revoir » |
| Voiture, virage à la limite | 10 % autour de l'équilibre de Coulomb, 5 % pour le freinage | Aucun essai ne portait de seuil. Mesuré : 7 % et 2 % ; la loi ignore le roulis et la dérive des pneus |
| Courbe mesurée | La ligne porte le point le plus loin de sa loi | Une moyenne cacherait un instant faux |
| Bancs de lumière, d'images et de vitesse | Leur calcul passe dans `client::fidelity` ; les exemples et le test l'appellent | Une seule mesure : le tableau ne peut pas dire autre chose que le banc |
| Lumière en qualité basse, moyenne et haute | Suivie, sans tolérance promise : seule une hausse alerte | L'écart de 0,05 est l'objectif des phases 121 et 151, écrit pour l'ultra. La haute échange de la justesse contre de la vitesse : 0,05 à 0,16 mesuré sur RTX 5070 Ti le 25 décembre 2026 |
| Lumière mesurée comme en jeu | 1080p, joueur là depuis 60 images ; référence de 4 096 tirages en ultra, 512 ailleurs | Une image isolée ne montre pas ce qu'un joueur voit. À 2 048 tirages, le grain de la référence compte encore pour 0,028 face à une de 8 192 (relevé sur RTX 5070 Ti), plus de la moitié de l'écart permis |
| Images de référence de la lumière | Gardées dans `perf/references` ; refaites en mode complet, ou si la scène, le préréglage ou le path tracer change | Le tout premier mode court les dessine et dure plus longtemps ; les suivants ne mesurent que le moteur |
| Images clés | `golden_capture` garde aussi la scène ; le tableau redessine cette copie | Un changement de niveau n'est pas une perte de fidélité ; sans la scène, l'image ne se rejoue pas |
| Miel et eau versés ensemble | 16,7 ms par image et 1 % d'images en retard au plus, sur une vraie carte graphique seulement | C'est l'objectif de 60 images par seconde de `banc_ecoulement` |
| Défaut « lampe » | Lampes doublées dans la salle aux lampes seulement | Le défaut volontaire doit rougir ses lignes et aucune autre |
| Ralentissement | Jugé à 25 %, comme `scripts/perf-check` ; une hausse sous ce seuil n'alerte pas | Une durée varie d'un passage à l'autre, un écart de fidélité non |
| Mesures lancées par l'éditeur ou l'IA | Dans leur propre fil, avec leur propre moteur | Un calcul de plusieurs minutes gèlerait l'éditeur |
| Jeux distribués | Le tableau n'y est pas compilé | Il ne sert qu'à créer |

## Dix essais de physique de référence (phase 179) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Place du banc | Crate `se_trials`, au-dessus de la physique, du vent, des liquides et des véhicules | Les essais ont besoin des quatre ; `se_physics` ne peut dépendre d'aucun des trois autres |
| Vol d'un objet libre | Rapier modifié : quand ni contact ni articulation n'a changé la vitesse d'un corps pendant un sous-pas, sa position avance à la vitesse moyenne et non à la dernière | L'ancien calcul retardait le vol d'un demi-sous-pas interne : saut de Jupiter 3,4 % trop bas, pour 2 % permis. La parabole est exacte, et la correction de rebond de la phase 150 n'a plus à compenser ce retard. Les corps mous gardent leur calcul, et la 2D aussi |
| Frottement de départ et de glissement | `sliding_friction`, facultatif, sur `Collider3d` ; deux vrais matériaux gardent celui de leur couple | L'essai donne 0,4 puis 0,3 sans matière. Sans ce champ, un créateur devait trouver deux matériaux qui conviennent |
| Glissement compté comme de l'adhérence | Jusqu'à 1 cm/s | Le solveur laisse ce peu de jeu à un objet poussé d'un coup ; il lui faisait perdre son frottement de départ dès 92 % de la force |
| Objets creux | `hollow` ne change que l'inertie | Le poids reste celui de `density` : passer un objet de plein à creux ne change qu'une chose à la fois |
| Traînée, eau et aile des essais | Portées par les objets de l'essai (`ImposedDrag`, `PhysicsTrial`), eau à 1000 kg/m³ dans le projet | Le jeu garde ses lois : air à 1,204 kg/m³, traînée selon la forme et la vitesse, eau à 998,2 kg/m³ |
| Scène sans `Environment` | Toujours pas d'air, sauf si un objet porte `ImposedDrag` : l'air y est alors calme | Donner un coefficient de traînée et ne voir aucun effet serait un piège. Les dix scènes n'ont pas d'`Environment` : ni vent, ni brume, ni soleil de midi devant une caméra à 80 m |
| Poids d'un objet posé sans réglage | 100 kg/m³ dans l'éditeur et par MCP, ou la matière réelle de l'objet ; un fichier ou un script qui n'en dit rien garde 1 | Caisses et ballons des essais font 40 à 85 kg/m³. Changer la valeur des fichiers aurait alourdi cent fois les objets des jeux existants |
| Test d'effondrement d'un immeuble (phase 160) | Le chaînage voisin de la partie qui tombe peut casser ou non | Des gravats le frôlent : selon le tick de départ, il cassait déjà deux fois sur huit avant le changement du vol, trois fois sur huit après |
| Repos des gravats | Un morceau posé supporte qu'un appui rampe de 5 cm sous lui tant qu'il le touche sans s'y enfoncer de plus de 1 cm ; un morceau calé qui reste 3 s dans 5 cm et 10° est posé, même s'il tremble ; ce qui repose sur lui n'est pas un appui | Sur 32 effondrements (endroit et tick différents), des morceaux bougeaient encore à 40 s dans 20 tas (15 avant la phase 179), aucun désormais. Un plateau mû par le jeu libère toujours ce qu'il porte au bout de 1 cm |
| Choc qui réveille un gravat posé | Jugé à la vitesse qu'il lui donnerait en l'emportant (0,25 m/s), donc selon les deux masses, et non à la seule vitesse de ce qui le touche | Un éclat de 200 kg qui tremblait réveillait une dalle de plusieurs tonnes toutes les secondes, et le tas avec elle |
| Gravat enfoncé dans un voisin | Pas figé tant que ce voisin est mobile, 6 s au plus ; figé sans attendre si le voisin est déjà posé | Le calcul ne sait pas toujours les séparer : il tremblait sans fin contre un morceau qui ne bougerait plus |
| Poussée d'un gravat posé | Comptée au plus 1,5 fois son poids quand on juge si un élément tombé casse | Figé de travers dans un tas, il presse comme un coin : 25 kN pour 6 kN de poids. Une ruine cassait ainsi une poutre juste après un redémarrage |

**Coût.** Banc de la phase 117 (4000 corps, dont 1000 brassés, un seul fil), 14 mesures de chaque version en alternance : 19,5 ms par tick avant, 18,8 ms après, à 0,3 ms près. Pas de surcoût mesurable.

**Avion posé sans réglage.** Il quitte la piste à 28,3 m/s, et celui de l'atelier à 35,4 m/s ; l'essai 09 attend 30.

**Écarts expliqués.** La feuille A4 de l'essai 01 met 5,9 s dans l'air au lieu de 5,1 : la référence lui impose un balancement et une dérive ; à plat, avec la même traînée, la formule donne 5,9 s. Dans l'essai 06, les boules roulent après l'impact, alors que la référence les fige. Dans l'essai 07, le solveur de la référence est en 2D : seul le nombre de caisses emportées se compare.

## Voiture comparée à une référence (phase 182) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Berline de la vidéo | Nouveau modèle `propulsion` ; `berline` (traction) ne change pas | Les jeux existants gardent leur voiture |
| Volant moteur | Réglage `flywheel` : 1 pour cette berline, 0 ailleurs | L'inertie du moteur compte quand l'embrayage est fermé ; les autres voitures gardent leur comportement |
| Obstacles | Bosse de 80 cm sur 11 cm, passée à 14,5 km/h | La vidéo ne le dit pas : cherché une fois pour que les roues arrière décollent et que l'avant dépasse deux fois sa charge |
| Finesse du calcul | Choisie roue par roue avec `se_detail`, comparée au calcul le plus fin | Moins de 0,4 % d'écart sur chaque ligne, trois fois moins d'instructions |
| Coût mesuré sur le PC fixe | Cent voitures, tous les cœurs, avant et après dans la même séance : sol plat 0,408 à 0,116 ms par tick (3,5 fois plus rapide), collines 0,438 à 0,135 (3,2 fois), garées 0,312 à 0,013 | Même empreinte de 1 à 16 fils ; au plus 0,38 % d'écart avec le calcul le plus fin |
| Voiture garée | Endormie jusqu'à ce qu'on la conduise, la heurte ou change son sol | Un parking ne doit rien coûter |
| Relecture d'une voiture garée | Un pas entier toutes les deux secondes, au lieu d'une demi-seconde tant que le décor n'a pas changé | Vent, pluie et crue changent lentement ; un pont qui disparaît la réveille toujours dans la demi-seconde |
| Corps cinématiques seuls éveillés | Posés à leur place sans vrai pas de Rapier, s'ils n'approchent de rien qu'ils pourraient toucher et si rien d'autre ne bouge | Le vrai pas de cent voitures ne se partageait pas entre les cœurs. Mêmes places et mêmes signaux au bit près, vérifiés contre de vrais pas (`crates/physics/tests/glissade.rs`). Quand rien ne bouge, l'arbre des objets est entretenu comme par un vrai pas : sa forme décide de l'ordre des contacts, donc de la chute d'une pile |
| Couper les aides | Touche G en course ; coupe aussi le volant qui contre-braque tout seul | Sans cela, la voiture se rattrapait encore à la place du conducteur |
| Flèches de charge | Touche F4 | F9 montre déjà les collisions |
| Ralenti | Le jeu entier, en solo seulement ; les ticks restent identiques | En ligne, le serveur décide du temps |
| Mesures par roue | Relues dans l'état de la voiture quand on les demande | Rien de plus sur le réseau ni en mémoire |
| Sol de la démo | Quadrillage dessiné par un shader, fondu dans l'horizon selon l'inclinaison du regard | Une texture scintillait au loin |

## Soleil, lune et étoiles exacts (phase 211) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Place des astres | Séries et tables maison (`tools/ciel/ephemerides.py`), ajustées sur l'éphéméride DE423 du JPL | Aucune dépendance de plus. Écart au pire, sur cent lieux et dates de 1950 à 2100 : soleil 0,004°, lune 0,008°, planètes 0,046° ; levers et couchers à 4 s |
| Référence des essais | DE423 lue par Skyfield, et non le site Horizons | Horizons calcule avec la même famille d'éphémérides du JPL ; le site n'était pas joignable. La différence attendue est bien plus petite que la tolérance |
| Catalogue d'étoiles | Coordonnées, éclats et couleurs de Wikidata, en CC0 (`tools/ciel/etoiles.py`) | Un jeu fait avec SE doit pouvoir être vendu. Le Bright Star Catalogue interdit de redistribuer une version modifiée, Hipparcos et Gaia interdisent l'usage commercial, HYG impose sa licence |
| Tri du catalogue | 8 784 étoiles jusqu'à la magnitude 6,5 ; éclat déduit de Gaia ou de l'infrarouge s'il manque en visible, couleur déduite du type spectral ; amas et novas écartés ; une étoile double devient un seul point | Comparé à HYG sans rien en reprendre : 2 % des étoiles manquent, presque toutes plus faibles que 4,5, et 1,5 % ont plus de 0,3 magnitude d'écart |
| Calcul à chaque image | Oui, sans mémoire d'une seconde | Il prend une dizaine de microsecondes, et une capture ne dépend pas de l'image d'avant |
| Dessin des étoiles | Rangées dans les cases d'un cube et lues par le shader du ciel | Aucun appel de dessin de plus, rien le jour ; elles passent derrière les nuages et dans les reflets de l'eau |
| Étoiles et couche de nuages, second allègement | Cases d'étoiles plus petites, planètes essayées d'un coup ; les neuf rayons voisins de la couche sont lus une fois par bloc et non par pixel | Sur la Radeon 780M, la nuit étoilée coûtait encore 0,45 ms de plus (6,71 → 7,16 ms). Même image ; en rendu logiciel, le ciel est 9 à 16 % plus rapide, de jour comme de nuit |
| Machine de mesure du ciel allégé | PC fixe (RTX 5070 Ti) seulement | Choix du mainteneur (2026-12-26). La limite de 0,1 ms visait aussi la Radeon 780M : le dernier chiffre qu'on y a relevé est le dépassement de 0,45 ms la nuit étoilée, avant le second allègement. Elle n'a pas été remesurée depuis, et le chiffre de la RTX ne le remplace pas |
| Coût du ciel allégé sur le PC fixe | RTX 5070 Ti, 1920×1080, six passes par version en alternance : nuit étoilée 0,357 → 0,365 ms, clair de lune 1,161 → 1,152, lac agité mesuré seul 3,432 → 3,430, ciels de jour égaux ou un peu plus rapides | Limite de 0,1 ms tenue sur les 14 ciels au réglage par défaut (« 1 sur 1 par 16 »). En « 1 sur 1 par 4 », clair de lune et contre-jour sont à la limite (+0,10 ms) ; sans reprise d'une image à l'autre, le cumulus au soir la dépasse (+0,13 ms) |
| Astres calculés à un seul endroit par rayon (`heavens_light`) | Le shader de l'eau en portait trois copies par reflet, celui du ciel deux | Sur le PC fixe, l'essai du lac mettait 13 s à se lancer contre 4 avant la phase. En rendu logiciel, le lancement passe d'environ 34 à 32 s, autant qu'une eau sans étoiles. Même image. Pas encore remesuré sur le PC fixe |
| Image de référence `rue_nuit` | Refaite | Seul le ciel change : de vraies étoiles, plus fines, remplacent les points tirés au hasard |
| Voie lactée | Rangée sur le même cube que les étoiles, lue en une prise lissée ; en plein jour, le shader ne regarde que le disque du soleil | Sur la Radeon 780M, quatre lectures et la trigonométrie coûtaient 1 ms par image la nuit |
| Coût mesuré | RTX 5070 Ti, 1920×1080, médianes de six passes : nuit étoilée 0,36 → 0,39 ms, clair de lune et nuages 1,15 → 1,18 ms, ciels de jour +0,01 ms au plus | Limite de la phase : 0,1 ms. Le lac agité (3,13 → 3,28 ms) reste incertain : les passes des deux versions se chevauchent |
| Éclat à l'écran | Points et voie lactée renforcés, œil qui s'ouvre dans le noir | Un écran n'a ni le noir ni la finesse de l'œil : sans cela, Orion ne se reconnaît pas. Les rapports d'éclat entre étoiles restent les vrais |
| Bleu du crépuscule | Ajouté à la lumière de l'air quand un vrai ciel est choisi | Le calcul de l'air ne suit la lumière que sur un rebond : le ciel devenait brun dès le coucher |
| Éclipse totale | Le soleil garde 0,6 % de sa force, et la couronne apparaît | L'horizon reste clair autour de l'ombre, et l'œil s'habitue vite |
| Sans ville choisie | Les étoiles d'une nuit de juillet à 46° nord ; la lumière de nuit ne change pas | Les scènes existantes gardent leur image |
| Calendrier | Vrai calendrier avec un lieu réel, années de 365 jours sinon ; l'heure mène la date | Les saisons déjà en place ne bougent pas, et la lune ne saute pas à minuit |
| Heure d'été | Règles d'aujourd'hui, appliquées depuis 1980, pour les villes connues | Les règles anciennes changeaient presque chaque année ; `utc_offset` permet de les donner |
| Lunes inventées | Elles suivent le chemin du soleil, en retard selon leur âge | Une lune pleine se lève au coucher du soleil, comme la nôtre, sans réglage |

## Casser comme en laboratoire (phase 204) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Calcul de l'essai | Fissure cohésive dans une poutre à charnière fissurée ; courbe de Yun et Gardner et striction pour les métaux ; fibres empilées pour le bois | La courbe entière se calcule assez vite pour être refaite par chaque joueur, et retrouve quinze poutres publiées à 15 % près |
| Machine dans la scène | Un composant `TestBench` : l'essai demandé et son avancement. Serveur et clients refont la même courbe | Rien d'autre à envoyer ni à enregistrer |
| Chute brusque de la force | La machine n'avance que dans un sens : la force tombe sans course | C'est ce qu'enregistre une vraie machine quand le verre ou le bois rend son énergie |
| Verre trempé en jeu | Au plus `max_pieces` paquets dans la physique ; les dés sont dessinés dessus, puis en tas | Une vitre de 1 m² fait plus de 30 000 morceaux : le nombre compté est juste, sans autant de corps |
| Verre feuilleté | L'objet reste entier, avec sa fissure, tant que le film n'est pas percé (énergie d'un verre P2A, EN 356) | Le film tient les éclats : les simuler ne changerait rien à l'écran |
| Largeur d'une fissure | Dessinée environ dix fois plus large qu'une fissure naissante | Elle doit prévenir le joueur avant la rupture |
| Bois et verre sous charge lente | Pas de fissure visible avant de céder | La courbe calculée n'en montre pas ; l'usure par des coups répétés, elle, se voit |
| Usure | Règle de Miner, coup par coup | Assez pour « il finit par casser », sans suivre chaque cycle |
| Poutre de béton entaillée | Fissure cohésive dans une barre élastique (`lab::cohesive`) : facteurs d'intensité de Guinea et al. (1998) et de Tada, même loi d'ouverture qu'avant. La charnière fissurée reste pour les barres sans entaille, armées, en bois ou en métal | La charnière ne voit pas l'entaille concentrer l'effort : une grande poutre portait jusqu'à 1,7 fois ce que permet son énergie de fissuration |
| Essais ConcreteTBF | Comparés le 2026-12-28 aux 330 lignes du tableau (A. El-Tohfa et H. Aljamaan, 2024, [Mendeley Data](https://data.mendeley.com/datasets/d3f74x9yry), CC BY 4.0 d'après leur page ; l'archive elle-même ne porte ni licence ni auteurs) : 326 à moins de 15 %, écart médian 2,6 % (284 et 4,8 % avec la charnière) | Critère de la phase 204 |
| Lignes ConcreteTBF gardées au tableau de fidélité | 24 sur 330 : celles dont le module d'Young ne sort pas d'une formule, moins 16 où seule une propriété varie autour de la même poutre, moins deux hors tolérance | 288 lignes ont un module égal à 14,86·√ft et 201 une force à plus de six décimales : elles semblent calculées, pas mesurées. L'archive ne dit pas lesquelles viennent d'un vrai essai, même parmi les 24 |
| Les deux lignes ConcreteTBF écartées | Hauteur 200 mm, entaille 60 mm, 3,9 kN (nous : 5,9) ; hauteur 150 mm, entaille 90 mm, 0,9 kN (nous : 0,75) | La première porte deux fois moins qu'une poutre du même béton un peu plus haute, ce qui ressemble à une faute de saisie ; la seconde n'a qu'un chiffre significatif. Écartées après avoir vu l'écart : à revoir si les essais d'origine sont retrouvés |
| Morceau poussé puis reposé | Sa place est renvoyée si elle a changé de plus de 2 cm | Reposé avant l'envoi suivant, il restait 11 cm trop loin chez les joueurs |
| Fissures d'un bâtiment | Envoyées par huitièmes de profondeur | Un effondrement dépassait 20 Ko/s par joueur |
| Poteau de béton heurté par une voiture | Elle garde au moins 0,7 de sa vitesse (0,8 avant) | Le test passait parce que la limite de 800 débris effaçait le poteau avant le contact ; il pèse 780 kg |
| Même poteau, un seul choc ou vingt | La limite de 0,7 porte sur la moyenne de vingt chocs aux départs décalés de quelques centimètres ; un choc seul doit garder 0,35 | Sur 80 chocs, la voiture garde de 0,43 à 0,96 : 0,82 en moyenne avec les formes tirées de la découpe, 0,81 sans, et 11 sous 0,7 dans les deux cas |
| Gravats qui glissent encore | Comparés à part des morceaux posés dans le test en ligne (30 cm contre 5 cm) | Déjà vrai dans le lot 23 seul : quelques morceaux coincés bougent encore après 40 s, six fois sur huit |
| Voisins touchés par un effondrement | Les tests admettent jusqu'à trois chaînages ou dalles de la file B, heurtés par les gravats | Sur 140 départs, un voisin est touché 48 fois avant l'allégement de la casse et 34 fois après : c'est le hasard des gravats, pas une erreur nouvelle |
| Coût d'une casse | Formes d'un morceau tirées des faces de sa découpe au lieu d'une enveloppe recherchée, coupes sans effet non recalculées, plus de travail par cœur, un seul matériau pour tous les morceaux à l'image | Même solide (masse et centre comparés sur 6 400 morceaux, 8 refermés par l'ancienne méthode) ; sur le PC fixe, 2,24 ms au tick de la casse contre 2,62 (2,02 à 2,59 sur six passages) et 0,03 ms au repos contre 0,09. L'objectif de 2 ms n'est pas encore tenu, ni sur la première image (environ 2 ms de plus). L'essentiel restant est le premier pas de physique des morceaux qui se touchent |
| Boîte et masse d'un morceau | Gardées par le collisionneur au lieu d'être refaites pour chaque voisin et chaque sous-pas ; masse calculée avec la forme, sur plusieurs cœurs ; découpe sans demande de mémoire par face | Mêmes positions et vitesses au bit près pendant 500 ticks. Sur la machine d'essai : 7 % de moins au tick de la casse, 11 % de moins pendant la chute. Sur le PC fixe, 2,10 ms contre 2,24 |
| Découpe d'un objet | Tampons réutilisés ; découpe du calcul reprise par l'affichage au lieu d'être refaite | Mêmes morceaux au bit près sur 233 760, moins de travail |
| Casse et petits mondes physiques sur un seul cœur | Essayé, retiré | Sur le PC fixe, le tick de casse passait de 2,22 à 1,98 ms sans affichage, mais de 2,29 à 2,51 ms dans la scène affichée, la chute de 0,54 à 0,68 ms et la première image de 7,41 à 8,34 ms. Mesuré ensuite dans un même programme (10 passages chacun) : tick de casse 2,35 et 2,32 ms, chute 0,62 et 0,68 ms, donc aucun gain |
| Découpe et formes en un passage | Chaque morceau est taillé, mesuré et reçoit ses formes d'un trait, par le même fil. Au-delà de 24 morceaux, trois fils au plus viennent aider, et le fil du jeu commence sans les attendre (`se_core::par_map_with_help`) | Avant, deux passages séparés confiaient tout à la réserve de fils : le réveil mangeait le gain. Résultat identique au bit près. PC fixe, scène affichée en qualité haute, 20 passages par réglage : tick de casse 1,97 ms de médiane avec trois fils d'aide, 2,13 sans, 2,01 avec sept |
| Coût de la phase 204 | Jugé sur la médiane, dans la scène affichée : 1,97 ms par tick, et 1,13 ms de plus pour l'image qui suit la casse | L'objectif de 2 ms est tenu de peu : la moyenne du tick est de 2,04 ms et 6 passages sur 20 atteignent 2 ms ou plus, surtout quand la physique, inchangée, prend plus de temps |
| Morceaux d'une casse à l'image | Rangés dans deux tampons communs (`open_parcel`, `load_shard_model`, `send_parcel`) ; trop étroits pour porter quelqu'un, leurs surfaces ne sont pas relevées | Même image au pixel près avec les rayons (test `shards_in_shared_buffers_give_the_same_image`). Première image après la casse sur le PC fixe, qualité haute : 6,68 ms au lieu de 7,57, pour 5,02 avant la casse (médianes de 5 passages alternés dans un même programme), gain peut-être surestimé de 0,25 ms : le rang du passage compte et chaque méthode gardait les siens). Avec le code final, la casse ajoute 0,70 ms à l'image (médiane de 20 passages), objectif tenu. Les envoyer ensemble en gardant deux tampons chacun ne gagnait presque rien, et les préparer sur plusieurs cœurs allait deux fois moins vite : les fils s'attendent pour créer les tampons |
| Formes des morceaux | Parry 0.31.1 copié dans `vendor/parry3d-f64`, où `from_convex_mesh` cherche les arêtes sans table de hachage et réserve ses listes d'un coup ; la découpe garde ses tampons d'un morceau à l'autre | Une casse demandait 5 900 fois de la mémoire en un tick, 4 100 maintenant. Tick de casse sans fenêtre sur le PC fixe (29/12, médianes de 40 passages alternés, premier passage écarté) : 1,84 ms au lieu de 1,92, et 1,75 au lieu de 1,85 en `dist`. Dans la scène affichée, 2,13 ms avec ce seul changement. Résultat identique au bit près : 48 objets brisés, 3 380 formes, cent ticks de chute. Couper puis former sur plus de cœurs, en deux passages, ne gagnait rien |
| Gravats posés | Un corps rendu fixe quitte la liste des corps éveillés de Rapier | Il y restait pour toujours : le coût au repos passe de 0,15 à 0,07 ms, contre 0,05 avant la casse |
| Détail variable (phase 184) | Aucun lien pour l'instant | Un objet fissuré est un seul solide et un trait : il n'y a pas de détail à réduire |
| Mur frappé très fort | L'énergie qui traverse un mur de béton, de pierre ou de brique l'écrase : loi CEA-EDF (Berriaud, 1978). 1 % de cette énergie ouvre des fissures | Une demi-tonne à 90 km/h ne laissait que 12 pans de 1 m² ; elle en fait maintenant 203. La loi est mesurée sur du béton armé, de 20 à 200 m/s : la brique, la pierre et les chocs plus lents la prolongent. Le 1 % est une valeur choisie. Rien ne change pour le verre et le bois, ni pour la vitesse gardée par ce qui frappe |
| Débit des morceaux | Ils laissent d'avance aux objets de quoi prendre 60 % de plus | Les morceaux partaient en rafale, puis les objets qui cassent prenaient encore 3 Ko/s dans la même seconde : 20,3 Ko/s pour sept voitures dans sept obstacles, 19,0 après |
| Éclat qui rebondit dans un tas | L'écran prolonge sa vitesse sans le faire tomber dès que son mouvement s'écarte de 30 % d'une chute libre (50 % avant) | Il était montré 17 cm trop bas pendant un instant, 5 maintenant. Sur 48 effondrements, tous les gravats sont posés à 30 s |

## Sons de référence (phase 195) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| RealImpact | Rien n'en est repris, ni dans le dépôt ni pour régler | Son code est sous licence MIT, mais aucune licence n'est donnée pour ses données ; la question posée aux auteurs est sans réponse |
| Références à la place | Notes et amortissements publiés dans des articles : plaques d'aluminium, de MDF, de duralumin et d'acier, verre à pied | Des nombres cités avec leur source, aucun enregistrement |
| Enregistrements libres de Zenodo | Une plaque d'aluminium frappée en 25 points (doi:10.5281/zenodo.7758683, CC BY 4.0) : ses notes sont relevées, les fichiers ne sont pas dans le dépôt | Dimensions, matière et montage connus. Écartés : bouteille, seau et boîte (2563718), sans dimensions et coupés à 56 ms ; moteurs (18777405), sans régime ni distance |
| Ce qui a réglé le calcul | Aluminium de 2 mm et MDF (amortissement, contact de l'air). Pour le verre, l'épaisseur et la hauteur, non publiées, sont retrouvées par ses quatre premières notes | Les autres valeurs servent de preuve. `tuned` et `fitted` le disent dans `objets_mesures.toml` |
| Plaque d'aluminium | Dimensions de l'article gardées, pas sa masse (190,5 g) | Avec ces dimensions elle pèserait 756 g : les deux ne vont pas ensemble |
| Son « mesuré » d'un de ces objets | Refait à partir des nombres, et annoncé comme tel | Ce n'est pas un enregistrement : il n'entre pas dans l'essai à l'aveugle |
| Appui | Quatre cas : en vol, lâché, posé, tenu | Les pertes ajoutées par un appui et par une main sont des valeurs choisies, pas mesurées |
| Pas | Poids posé en 30 ms, plancher quatre fois plus lourd que ses planches ; 75 kg et semelle de caoutchouc par défaut | *Acta Acustica* 2021, plancher de bois. Sur une dalle, 110 kg ne sonnent pas plus fort que 50 : le choc dure plus longtemps |
| Cent chocs à la fois | Les 16 plus forts passent par les filtres d'oreille ; les autres gardent volume, distance, air et côté | Sous 16 sons plus forts, le relief fin ne se distingue pas ; c'est un choix, pas une mesure d'écoute |
| Enregistrements d'un projet | Fiche obligatoire avec la source et sa licence ; niveau comparé seulement si le micro est étalonné | Un son sans origine ne doit pas entrer dans un jeu ; un niveau de téléphone ne veut rien dire |

**Écarts mesurés.** Hauteur des notes, en moyenne, avec l'ancien calcul entre parenthèses : aluminium 2,0 % (91), MDF 2,7 % (96), duralumin 0,9 % (45), acier 2,6 % (92), verre 2,9 %, aluminium de Zenodo 3,1 % (89), relevé après la fin du réglage. Durée : aluminium 13 %, MDF 10 %, verre 50 %, aluminium de Zenodo 132 %, duralumin 356 %.

**Écarts expliqués.** Les notes graves du verre durent 8 à 66 % de trop, les plus aiguës plus du double. La plaque de duralumin était tenue par des élastiques, qui l'amortissent ; le calcul la laisse libre. Celle de Zenodo porte un capteur, son câble et du ruban adhésif, qui expliquent sans doute une partie de l'écart : ce n'est pas vérifié. La ligne « durées » du verre reste en attente dans le tableau de fidélité.

**Coût.** Cent chocs sur un seul cœur, par bloc de 10 ms : 3,8 à 5,6 ms avant, environ 2 ms après, sur la machine d'essai partagée (Xeon à 2,1 GHz). Sur le PC fixe (Ryzen 7 9800X3D, 345f74eb) : 0,93 à 0,95 ms en cinq mesures, pour 1 ms permise ; la marge est mince. Refaire la mesure : `cargo test --release -p se_audio --test cent_contacts -- --nocapture`.

## Monde de référence du rendu — 2026-12-25

| Sujet | Choix | Pourquoi |
|---|---|---|
| Une seule scène | `demos/lac-de-montagne`, un travelling de 30 s en clés serrées (`.secine`), ciel figé à la même heure et à la même graine | Deux vidéos ne se comparent que si seul le moteur a changé |
| Ordre des trois vidéos | Moteur actuel, puis graphismes améliorés, puis optimisé à image identique | Demande de Thomas du 2026-12-25 |
| Modèles hors du dépôt | Scripts et images de départ versionnés (33 Mo), 240 Mo de `.glb` à fabriquer par `tout.py` | Le dépôt est public : le cloner doit rester rapide |
| Textures | Images générées avec Higgsfield, relief et rugosité déduits de la clarté | Accord de Thomas ; aucune image reprise d'ailleurs |
| Montagnes | Loi d'incision des rivières, deux passes (19 m puis 9 m) | Les crêtes et les ravins sortent de l'érosion, pas d'un bruit |

## Feuilles, herbe, brume et reflets de l'eau — 2026-12-25

| Sujet | Choix | Pourquoi |
|---|---|---|
| Feuille mince | La face éclairée renvoie la couleur, l'autre laisse ressortir presque autant, plus jaune | Une vraie feuille renvoie et laisse passer des parts voisines de lumière verte ; sans cela un arbre à contre-jour est noir |
| Quelles matières | `se_leaf` dans les `extras`, sinon nom de plante + image découpée + deux faces | Un grillage est aussi une image découpée à deux faces : le nom évite de le rendre translucide |
| Normale d'une feuille | Rabattue vers l'œil, jamais retournée | Les plantes portent souvent la normale de leur couronne : la retourner éclairait une feuille sur deux à l'envers |
| Lampes et feuilles | Seule la face éclairée répond aux lampes | Leur lumière qui traverse ne se voit guère ; à revoir si une scène le montre |
| Brins d'herbe | Trois par place de la grille, 8 à 14 mm, jamais sous un pixel | Avant, un brin faisait 7 à 11 cm de large. L'éclairage est calculé aux sommets |
| Brume de temps clair | Rayleigh et poussières sur la vraie longueur d'air, 40 km de visibilité | L'ancienne brume, d'une seule couleur, cachait la roche à 2 km |
| Reflet hors de l'image | Sonde de réflexion, dont l'alpha dit s'il y a un objet ; ailleurs le vrai ciel | Redessiner la scène à l'envers doublerait le coût d'une image |
| Sonde au-dessus d'un lac | Au milieu de l'eau, 2 m plus haut, si aucune n'est posée | Le point d'office tombait sous l'eau |
| Rayon caché derrière un objet | Prend la couleur de cet objet | Il prenait celle du ciel : points blancs dans les arbres reflétés |
| Champ d'un grand modèle | Voxels de 50 cm au mieux, un million au plus (4 Mo), au lieu de 32 par côté | Un terrain de 512 m avait des voxels de 16 m : fleurs et murs se croyaient dans le sol, sans lumière du ciel |
| Hauteur d'un terrain dans ce champ | Distance signée là où la surface est presque plane, coque épaisse ailleurs | Exact pour un sol ; un mur mince plus petit qu'un voxel ne disparaît pas |
| Rive vue par la sonde du lac | Direction corrigée par la boîte de l'étendue d'eau | Vus du milieu, les arbres d'une rive proche étaient trop bas : bande de ciel pâle au bord de l'image |
| Soleil caché | Le scintillement de l'eau s'éteint si la sonde voit un objet devant le soleil ; au-delà des cartes d'ombre, une face dos au soleil reste sombre | Une colonne blanche brillait sur le lac alors que le soleil était derrière la montagne |
| Reflets par rayons et eau | La part de reflet laissée aux rayons est rangée dans l'alpha de la cible `specular` ; la copie que relisent les liquides la remet | Elle n'est ajoutée qu'après les liquides : les arbres se reflétaient presque noirs dès que les rayons étaient actifs |
| Air dans un reflet | `haze.wgsl`, le même calcul que pour l'image, sur la distance entre l'eau et l'objet | L'image relue n'a pas encore son air : une montagne pâle se reflétait noire |
| Lac à l'ombre d'une montagne | La sonde dit si le soleil est caché ; l'eau n'est alors éclairée que par le ciel | Les cartes d'ombre ne vont pas si loin : l'eau restait bleu vif au soleil couché |
| Feuillage caché | Pré-passe de profondeur découpée (`fs_cut`), puis éclairage des seuls pixels visibles | Dans une forêt, chaque pixel était éclairé plusieurs fois. Le verre découpé, les couches, le style, la peau et les morphes gardent l'ancien chemin |
| Herbe hors du champ | Grille en carreaux de 32 × 32 places, un dessin par suite de carreaux visibles | Un pré envoyait un million de places à chaque image, même derrière la caméra. Le test `grass_tiles_keep_every_visible_blade` vérifie qu'aucun brin visible ne manque |
| Rayons et maillages | Une seule BLAS pour les maillages opaques d'un modèle ; le matériau touché est `instance_custom_data` + `geometry_index`. Un maillage qui se déforme reprend la sienne | Un village fait d'un modèle a 45 maillages aux boîtes superposées : chaque rayon les fouillait un par un. RTX 5070 Ti, 1080p : 41,5 à 38,4 ms |
| Rayon vers une lampe | Son globe est cherché d'abord, sur 30 cm ; le long trajet n'est parcouru qu'une fois | 119 lampes ont presque toutes un globe : le long trajet l'était deux fois. 2,2 ms de moins, image identique |
| Objets mobiles et rayons | La deuxième TLAS n'est pas interrogée quand elle est vide ; sous 20 000 objets, un carré fusionné rejoint le décor après 60 images | Dès que la caméra avance, des carrés changent sans cesse : tous restaient à part, et chaque rayon fouillait deux structures superposées |
| Fond vu sous l'eau | L'alpha de l'image relue dit quelle part de la couleur est un reflet ; elle est retirée du fond, sauf pour un métal, signalé par un alpha entre 1 et 1,0098 | Mouillée, une surface mate ne reflète presque plus le ciel. Le fond gardait son reflet rasant du soir : tache cyan sur le lac |

## Dérapages : son, fumée et traces selon le sol

| Sujet | Choix | Pourquoi |
|---|---|---|
| Crissement | Calculé : une masse de gomme par roue, tirée par un frottement qui faiblit avec la vitesse | La note, ses harmoniques et sa baisse quand la voiture ralentit en sortent seules ; trois notes fixes sonnaient faux |
| Référence | Huit dérapages réels de FSD50K (Zenodo 4060432, CC BY 3.0), non livrés avec le moteur | Note de 900 à 1 600 Hz, trois à cinq harmoniques, 8 à 15 dB d'écart entre l'octave de la note et la suivante. Le micro, la distance et la voiture ne sont pas étalonnés : la forme du spectre se compare, pas le niveau |
| Mesure des pneus | Composant `Tyres`, calculé par le client seulement | Rien de plus sur le réseau ni dans le tick du serveur ; le son et l'image lisent la même mesure |
| Voitures des autres joueurs | Glissement déduit de leur mouvement | Leur physique n'est pas transmise : un dérapage en travers se voit et s'entend, pas des roues qui patinent sur place |
| Fumée | Particules éclairées, pas le volume simulé de la phase 123 | Quatre roues, seize voitures : des particules suffisent et coûtent bien moins |
| Émetteur en mouvement | `ParticleParams::trail` : les particules naissent sur tout le chemin parcouru depuis l'image d'avant | Sinon, à 20 m/s, la fumée sort en boules espacées |
| `earth` | Compte comme de la terre, plus comme du goudron | Adhérence de 0,62 au lieu de 1 : une scène qui posait `earth` sur une route change de conduite |
| Force des grains, de l'herbe, de la neige | Choisie sur les spectres, pas mesurée | Trois enregistrements de gravier et de terre seulement, aucun d'herbe |
| Coût de la fumée | Une couche à demi-définition pour toutes les bouffées (`ParticleParams::veil`), posée d'un coup parmi les vitres à sa distance moyenne | Bouffée par bouffée, un dérapage continu coûtait 4,2 ms par image sur une RTX 5070 Ti en 1080p (73 à 56 images par seconde) et débordait des listes de tri des vitres : rectangles gris dans la fumée. En couche, le même dérapage coûte 0,4 ms (0,25 ms de carte graphique). Contrepartie : un nuage un peu plus lisse, et une vitre prise au milieu du nuage est entièrement devant ou derrière |

## Cordes, câbles et ponts suspendus (phase 205) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Place du calcul | Crate `se_rope`, avant et après le pas de Rapier | Les articulations de Rapier ne savent ni s'enrouler, ni frotter, ni répartir une tension |
| Équations des cordes | Matrice par blocs de trois inconnues ; ce qui ne change pas d'un passage à l'autre (inerties, flexions) n'est posé qu'une fois par pas | Mêmes positions à neuf décimales qu'avec la version terme par terme, et un pont calculé environ deux fois plus vite |
| Fils de calcul des cordes | `se_physics::share` : un fil pour huit cordes éveillées environ, et le fil appelant commence sans attendre les autres | Un petit monde physique tourne sur un seul fil : les cordes, calculées dedans, n'en avaient qu'un aussi. Le résultat est le même au bit près sur un fil et sur quatre (testé) |
| Corde qui heurte un coin | Après chaque pas, un brin fini à plus de 2 mm dans un solide, ou un point passé à travers, alors que le relevé des contacts ne le prévoyait pas : le pas est refait en deux moitiés, avec un nouveau relevé, cinq fois au plus. Une arête tout près d'un bout de brin reçoit aussi son point | Le relevé ne connaît que la vitesse au début du pas ; une ficelle légère tirée fort ou un point qui glisse d'un coin va bien plus loin. Avant : 53 lancers sur 738 à plus de 2 cm, jusqu'à 5 cm ; après : aucun, 8 mm au pire. Une corde qui pend ne paie rien |
| 100 cordes qui se balancent | 4,5 ms par tick avant ces deux changements, 2,6 ms après, sur une machine partagée (Xeon à 2,1 GHz, quatre fils) | Objectif : moins de 1 ms sur le PC fixe, tenu le 28 décembre 2026 (plus bas) |
| 100 cordes, second allègement (28 décembre 2026) | Le calcul seul passe de 2,0 à 1,65 ms par tick sur un fil, au même résultat (Xeon à 2,3 GHz) : chemin direct pour un point relié au seul point d'avant, contacts lus sans être copiés | Tick entier : 1,4 à 1,5 ms sur quatre fils, dont une part pour Rapier. Le verdict vient de `scripts/mesure-cordes.ps1` sur le PC fixe |
| Vitesse sur le PC fixe (28 décembre 2026, Ryzen 7 9800X3D, cinq passages) | Tick médian : 100 cordes actives 0,62 à 0,71 ms (99 % : 0,88 à 1,09), pont de 200 m avec dix voitures 0,09 à 0,12 ms, 1000 cordes au repos 0,022 à 0,027 ms | Objectifs tenus : 1 ms, 1 ms et 0,05 ms. Sur un seul fil, les 100 cordes demandent 1,49 ms : l'objectif tient par le partage entre les cœurs |
| Méthode | Un système implicite par îlot, résolu exactement, brins, contacts et objets attachés ensemble | Une tonne au bout d'un câble léger diverge ou s'étire avec un calcul brin par brin |
| Une seule brique | Le genre ne change que la fiche de matière | Sept cordes, un seul code à tester |
| Masse, résistance | Fiches de fabricants (Katradis, Crosby, Marlow) et de la FAO | Valeurs publiées |
| Raideur en flexion, usure, pertes, tuyau | Estimations de notre part | Aucune fiche ouverte trouvée ; à remplacer dès qu'une mesure existe |
| `mechanism_create` | Garde sa grue, son pont de planches et sa corde de morceaux articulés | Les scènes existantes ne changent pas ; ses descriptions renvoient à `rope_create` et `bridge_create` |
| Rayon d'une poulie posée d'office | Taille de l'objet cité dans `via` | Un débutant ne règle rien |
| Dimensions d'un pont | Câbles à 40 % de leur rupture sous la charge prévue, suspentes à 30 % | Choix de départ ; un pont réel garde un peu plus de marge |
| Tablier | Panneaux menés par le calcul, lâchés dans la physique quand il casse | Voitures et piétons roulent sur des solides ordinaires |
| Retenues derrière les pylônes | Dessinées, non calculées ; pylônes rigides | La rupture se joue dans la travée |
| Voitures de l'essai | Serrées à partir du milieu, deux essieux chacune | Le cas le plus défavorable, et le même en jeu |
| Luau | Composants `Rope`, `Pulley`, `SuspensionBridge`, `RopeLine` lus et réglés par `entity.get` et `entity.set` | Pas de module à apprendre |

**Limites.** Un cordon de 6 mm tiré par de violentes secousses peut traverser son propre nœud. Un nœud qui se serre coûte cher tant qu'il glisse. La rupture du tablier en flexion et le poids d'un essieu sur une seule planche ne sont pas calculés.

## Écrans de chargement (phase 180) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Où vivent les réglages | Un fichier `loading.toml` dans les assets, lu par le client et par la page web ; absent, l'écran du moteur | Un débutant n'a rien à écrire, une IA modifie un seul fichier lisible |
| Qui dessine l'écran | Un écran `.seui` fabriqué à partir des réglages ; `ui/loading.seui` le remplace s'il lit au moins une valeur `@loading` | Les mêmes outils que les autres menus. Un écran sans lien afficherait des chiffres faux : il est ignoré, avec un message |
| Part de chaque étape | Déroulement mesuré la fois précédente pour le même chargement, sinon moyenne du même genre, sinon estimation ; gardé dans `chargement.json` du dossier du joueur | Les durées dépendent de la machine : aucune valeur fixe n'est juste partout |
| Shaders gardés ou à recompiler | Deux déroulements gardés par chargement, l'un avec les shaders déjà compilés par le pilote, l'autre sans. Si le lancement précédent du même programme n'était pas rapide, la barre suit le moins avancé des deux tant que les étapes n'ont pas dit lequel est le bon | Au PC de mesure, la même course s'ouvre en 3 s ou en 25 s selon ce cache. Avec une moyenne, la barre était presque pleine au cinquième de l'attente |
| Lancement rapide après un lancement lent | Le déroulement rapide se devine à partir du lent. Seules les étapes que le pilote ralentit (moteur, modèles, shaders, préparation) disent lequel suivre, et la barre se place sans glisser pendant 0,3 s après l'ouverture de l'écran | Les sons durent autant dans les deux cas : ils faisaient passer un lancement de 2,8 s pour un lancement de 25 s, et la barre restait à 10 % |
| Première image du jeu, derrière l'écran | Enregistrée et envoyée au GPU par morceaux, un à la fois, sans l'attente de `wgpu` (`GpuContext::wait_beside_window`) | `wgpu` tient un verrou pendant qu'il enregistre ou attend, et la fenêtre en a besoin pour se montrer : 100 à 180 ms d'arrêt au PC de mesure |
| Envoi des modèles et préparation des shaders au GPU | Sur un autre fil derrière l'écran, par paquets de 100 ms environ | Un grand modèle ou la préparation des shaders prennent de 50 à 300 ms : l'écran s'arrêtait pendant ce temps |
| Coût de l'écran | Mesuré avec et sans dans la même séance : `SE_LOADING_HIDDEN=1` fait le même travail sans rien dessiner ; la console donne l'image la plus longue de chaque attente | Un écran ne doit pas retarder le jeu qu'il fait attendre |
| Chargement de moins d'un quart de seconde | Pas d'écran | Il ne ferait que clignoter |
| Jeu derrière l'écran | En pause, sauf le premier tick et les étapes annoncées par un script | Un personnage ne doit pas tomber ni être attaqué avant que le joueur voie |
| Jeu lancé ou scène ouverte en pause | L'écran n'attend que ses propres étapes, pas celles des scripts ; les durées de ce chargement ne sont pas gardées | Le premier tick ne vient jamais tant que l'IA n'avance pas le jeu, et ses demandes attendent la fin de l'écran : tout restait bloqué |
| Fichier absent | L'écran s'arrête et propose Réessayer ou Continuer ; `missing = "continue"` ou un essai borné (`--seconds`) passe outre | Le modèle rose de remplacement reste, mais le créateur le sait tout de suite |
| Mods d'un serveur | Téléchargés sur un autre fil avant la connexion ; une archive coupée est reprise à son début, celles déjà reçues sont gardées | Le serveur vérifie les mods à l'entrée : il faut les avoir avant |
| Navigateur | Même écran, sans musique ni `ui/loading.seui` du projet ; étapes : connexion, scène, modèles | Un navigateur refuse le son avant un clic, et la page ne connaît pas encore les écrans du projet à ce moment |
| Nouveaux panneaux de l'éditeur | Ouverts à côté de la Scène, et non dans la colonne étroite de gauche | Le formulaire et son aperçu ont besoin de largeur |

## Feu comparé aux lois (phase 191) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Hauteur d'un feu | Là où la flamme est visible une image sur deux, lue tous les 5 cm | C'est la définition de la loi de Heskestad ; l'ancienne mesure (90 % de la chaleur) ne lui était pas comparable |
| Battement | Fréquence dominante de la vitesse sur l'axe, à 0,1, 0,25 et 0,5 diamètre du sol | Les mesures de Cetegen sont prises au pied du feu ; plus haut, les bouffées fusionnent |
| Maillage | Cellules cubiques dans la flamme, de plus en plus larges vers les bords et vers le haut | Même nombre de cellules, flamme deux fois plus fine ; un feu garde sa finesse à toutes les tailles |
| Finesse par qualité | 6, 7, 8 et 10 cellules par longueur de feu (D*), 4 au loin | À 8, le feu de 60 kW tient toutes les lois ; plus fin coûte deux fois plus cher |
| Réglages numériques | Deux forces de tourbillons (flamme et panache) et une vitesse de mélange, calées sur les panaches de McCaffrey | La grille ne montre pas les petits tourbillons : il faut les remplacer. Aucune grandeur physique (chaleur, part rayonnée, air) n'a été changée pour cela |
| Fumées seules et explosions | Gardent les réglages de mélange d'avant | Aucune loi de cette phase ne les concerne ; l'explosion éclaire comme avant à 1 % près |
| Échange entre cellules | Calculé avant les corrections de masse, comme le voient les voisines | Il créait du combustible : tous les feux dégageaient 5 % de chaleur de trop |
| Torche et foyers étroits | Force dans la flamme plus grande de 20 % au plus quand la flamme est haute pour son foyer | Une flamme haute et étroite tient sur moins de cellules en largeur |
| Tout suit la taille du feu | Pas de temps, tourbillons et bouffées varient comme la racine de la longueur du feu | Les mêmes réglages servent de la torche au brasier |
| Vent | Donné à 2 m, profil logarithmique, sol de rugosité 5 cm ; égal partout quand le feu n'est pas au sol | Un vent presque nul au ras du sol couche la pointe de la flamme, pas son pied |
| Langues de flamme | Dessinées sous la taille d'une cellule par un bruit que le gaz emporte, de moyenne 1 | Image seulement : la chaleur, la hauteur et les mesures n'en dépendent pas |
| Couleurs vives éblouissantes | Avec la courbe ACES, une lumière très colorée au-delà du blanc pâlit de 20 % au plus | Une flamme orange devenait jaune citron. Les gris et les couleurs qui n'éblouissent pas ne changent pas |
| Essai d'un feu | Brûlé à part, seul, dans l'air calme, 30 s simulées par défaut ; il ne touche ni à la scène ni à la partie | Les lois décrivent un feu isolé ; le résultat ne dépend pas du décor |
| Chaleur reçue par les objets | Reste celle de `se_heat`, sur le serveur | Le détail de l'image ne doit rien décider en jeu |
| Limite de volumes | 12 au lieu de 8 | Dix feux à la fois, avec leurs fumées |
| Qualités basse et moyenne | Hauteur, température dans la flamme et vitesse au pied et à 1,50 m promises partout ; battement, vitesse de 0,60 à 1,20 m et température au-dessus de la flamme promis à partir de « haute » | En basse, cellules de 5 cm : les bouffées sont trop lentes d'un tiers. En moyenne, l'axe est trop chaud de 23 à 31 % et trop rapide de 15 à 19 % entre 0,60 et 1,50 m. Le critère de la phase porte sur « haute » |
| Qualité ultra | Réglée à part au-delà de 8 cellules par longueur de feu ; tout est promis, sauf la vitesse au point le plus haut (1,50 m à 60 kW, 2,86 m à 300 kW) | Les deux feux y tiennent onze critères sur douze ; à ce point, le gaz monte 17 % trop lentement pour 15 % admis. Corriger ce point fait sortir la température juste au-dessus de la flamme de sa tolérance |
| Feu lointain | Hauteur gardée à 12 % près avec quatre fois moins de cellules, 45 pas par seconde au lieu de 60 et deux fois moins d'itérations de pression ; ses bouffées sont plus lentes. Les pas de plusieurs feux se répartissent entre les images | De loin, seules la hauteur, la lumière et la chaleur se voient |
| Air vide autour d'un feu | Marqué par une lumière nulle dans la grille d'éclairage de la fumée ; l'affichage y lit une texture au lieu de cinq | La plus grande part de la zone d'un feu est vide. Image identique à 0,06 % des pixels près |
| Dessin d'un feu | Un rayon pour quatre pixels, mélangés ensuite ; au bord des objets, chaque pixel garde son rayon. Le rayon ne parcourt que ce que contiennent seize tranches de hauteur, bornées à chaque calcul de lumière | Une flamme n'a pas de détail plus fin que ses cellules. Dessin 2,5 à 3 fois plus léger sans carte graphique, écart moyen de moins d'un niveau sur 255 |
| Plusieurs feux dans l'image | Dessinés du plus loin au plus proche quand leurs zones ne se chevauchent pas, triés pixel par pixel sinon | Le tri par pixel ne servait à rien entre des feux séparés. **Limite :** avec du verre ou des étincelles dans l'image, le feu passe encore par ce tri, un rayon par pixel, et coûte plus cher. La phrase « feu de camp » n'ajoute pas d'étincelles |
| Pas de l'affichage | Jamais plus courts que 0,6 cellule fine ; la qualité n'en donne plus que le nombre le plus grand | Des pas plus courts relisaient les mêmes cellules |
| Coût d'un feu | Le profil de l'image compte aussi le calcul du gaz (« feux et fumées (calcul) ») | Ce calcul part avant l'image : la mesure l'oubliait |
| Air calme | Là où il n'y a ni chaleur ni suie à deux cellules à la ronde, le gaz se déplace par l'interpolation de la carte graphique, un seul trajet par cellule | Le transport pesait 80 % du calcul. Plus près de la flamme, ce raccourci ralentissait les battements d'un tiers : la marge de deux cellules les rend |
| Densités et tourbillons | Calculés une fois par pas et gardés dans un tampon déjà là | Chaque cellule les recalculait jusqu'à 48 fois. Avec l'air calme, le calcul du gaz est 1,9 fois plus léger pour un feu et 2,6 fois pour dix, mesuré sans carte graphique |
| Lumière dans la fumée | Recalculée à chaque pas du feu, ou à chaque image quand l'horloge est arrêtée | Entre deux pas, la fumée n'a pas changé |
| Coût mesuré le 28 décembre | RTX 5070 Ti, 1080p, « haute » : 0,95 ms pour un feu proche (1,65 avant l'allègement du dessin), 2,6 ms pour dix feux au détail partagé (3,86 avant), 3,3 ms si tous sont au plus fin, 0,25 ms par feu au plus grossier | Critère : moins de 1 ms et moins de 3 ms. La marge d'un feu proche est mince |
| Précision des relevés | Un relevé de 30 s varie de 3 à 5 points d'un essai à l'autre | La flamme est turbulente : un écart d'un point sur la loi ne veut rien dire |

## Mécanique visible (phase 183) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| D'où viennent les pièces | Calculées d'après les réglages de la voiture (alésage, course, dents) ; un modèle qui a déjà son vilebrequin garde ses pièces tant qu'aucune vue, aucun choix ni aucune panne n'est demandé | Un débutant n'assemble rien, et le break garde son moteur modelé |
| Dessin | Une instance par pièce, modèles partagés entre voitures semblables, pose calculée au dessin | Les rendus existants (ombres, reflets, tri) servent tels quels |
| Pièces qui tournent vite | Volume de révolution ; pistons et bielles : trois positions fondues | Une pièce nette semblerait tourner à l'envers |
| Coupe | Les demi-carters du côté de l'œil disparaissent, l'intérieur reste entier | On veut voir les pièces travailler, pas les pièces sciées |
| En ligne | `VehicleMechanics` (réglages et pannes) et `VehicleGears` (rapport, gaz, régime : 3 octets) sont répliqués ; protocole 31 | Le serveur n'envoie aucune pièce, chaque client les déduit |
| Pannes | Le serveur en tire `Health` (couple restant, rapports perdus) dans l'état de la voiture | La conduite prédite et celle du serveur restent les mêmes |
| Moteur choisi | Change l'image et le son, pas la puissance | La puissance a déjà ses réglages (`power_kw`, `torque_nm`) |
| Vue ouverte sans conducteur | Le moteur tourne au banc et les roues motrices tournent à l'image seulement (`bench`), au ralenti 0,035 | Sinon il n'y a rien à voir |
| Bascule du bloc | 1° pour 56 N·m au point mort, au lieu de 70 dans le calcul 17 | Il montre 2,3 à 3,2°, la vidéo du mainteneur 2,6 à 2,9° : c'est elle qu'on vise |
| Débit d'un choc | Le capot et les roues du modèle simple sont devenus des pièces qui s'arrachent : sept voitures qui cassent tout passaient de 18,9 à 21 Ko/s. Une liste d'objets n'envoie plus que ses éléments changés, la forme d'une pièce que personne ne touche reste au serveur, et l'orientation d'un objet à plus de 20 m part un tick sur deux, sauf s'il tourne vite. Au pire 19,6 Ko/s sur sept départs | La limite est de 20 Ko/s par joueur ; la relever aurait caché le problème |
| Carrosserie transparente | Un voile (`ShadingModel::Veil`) éclairé par le ciel et le soleil seulement, avec son propre dessin ; il ne lance pas les reflets tracés des vitres | Chaque couche était éclairée en entier, pour une part invisible de l'image |
| Un voile ne dessine que ses faces avant | Chacune compte pour deux ; pistons lancés, gaz et ventilateur sont des voiles aussi | Deux fois moins de couches à trier pour la même image, et plus aucun reflet tracé dans cette vue |
| Un voile ne fait pas d'ombre | Absent des cartes d'ombre, de la teinte du soleil derrière le verre et des rayons ; seule l'image de référence le garde | Chaque rayon du soleil comptait une à une toutes les couches de la voiture, pour assombrir le sol de quelques centièmes |
| Rayons vers ce qui bouge | La boîte de tous les objets mobiles est donnée aux rayons : ceux qui la manquent ne fouillent pas la deuxième structure. L'image est la même au bit près | Un piston lancé faisait chercher deux fois chaque rayon de l'image |
| Voiture simple au repos | À plus de 8 m, droite et posée depuis 0,5 s, elle redevient un seul modèle : ses roues toutes rondes ne montrent pas leur tour | Les roues à part faisaient refaire les ombres à chaque image : +5,6 % sur cent voitures |
| Pièces regroupées | Celles qui ne bougent pas depuis 20 images dans leur moteur sont réunies en un modèle par groupe et par matière, calculé hors de l'image ; une pièce lancée qui tourne sur place compte comme immobile, une chaîne ou un roulement lancés sont dessinés deux fois, à mi-pas | 198 objets dans la vue transparente, 79 ensuite : le GPU attendait 0,6 ms que le processeur les envoie |
| Tubes d'échappement en vue transparente | Un voile, comme les carters | Leur ancien mélange dépendait de l'ordre de dessin, et cachait les gaz |
| Petits maillages de même matière | Réunis à l'envoi au GPU (`ModelData::joined`), jusqu'à 8 000 sommets et 12 m | Un dessin par matière au lieu d'un par objet |
| Deux colonnes de noms | Un nom par sorte de pièce, sur la plus proche de l'œil, quarante au plus | Deux cents noms se recouvriraient |

**Coût.** PC fixe (RTX 5070 Ti, 1920x1080, préréglage haut, dec09107), médiane GPU de trois passages :

| Vue | Fermée | Ouverte | Écart | Permis |
|---|---|---|---|---|
| Une voiture transparente, toutes ses pièces | 3,95 ms | 4,68 ms | 0,73 ms | 1,5 ms |
| Dix capots ouverts | 3,67 ms | 4,47 ms | 0,80 ms | 2 ms |

Cent voitures fermées : 3,86 ms avec le modèle d'avant la phase, 3,93 ms avec le nouveau, soit +1,9 % pour 2 % permis (médiane de cinq tours alternés, de 1,7 à 2,0 % ; la marge est mince). Côté processeur, l'écart se perd dans la variation d'un passage à l'autre. Refaire la mesure : `cargo run --release -p client --example mecanique -- --banc`.

## Tissu vivant, drapeaux et vêtements (phase 189) — 2026-12-25

- **Calcul :** petits pas de 1/900 s (« small steps », Macklin et al., 2019), une seule passe d'étirement par pas, dans un ordre de lots fixe. L'ordre alterné faisait bourdonner un tissu tendu. Un balayage sur le maillage grossier, qui n'agit que sur ce qui est tendu, transmet vite les longues tractions.
- **Air :** ½ρ|u|(1,2 normal + frottement tangentiel) sur l'air **relatif**, vitesse du tissu comprise, bornée implicitement. Le battement approché reste, avec une vitesse de travers de 8 % du vent : c'est elle qui donne le balancement mesuré. Aucune seconde force d'air.
- **Vêtement :** taillé une fois par corps, en pose de tailleur, sur une surface à distance constante de la peau, puis enfilé en 40 images. Il faut 1 à 4 s, sur un autre fil ; l'ancienne tenue reste portée pendant ce temps.
- **Contact :** vrais triangles de la peau, frottement de l'étoffe. Entre deux étoffes, chacune fait la moitié du chemin et se sépare à 0,1 m/s au plus, sans élan ajouté. À l'image seulement, deux couches s'écartent de 6 mm et la première de 3 mm de la peau : entre deux sommets, l'une perçait l'autre d'un ou deux millimètres.
- **Corps en pièces détachées** (catalogue) : la peau de contact est une surface fondue. Le corps réaliste garde la sienne.
- **Poids d'os du catalogue corrigés** dans les `.glb` et dans `tools/blender/personnage_pieces.py` : les flancs suivaient les bras à 100 % et froissaient tout vêtement.
- **Couches :** chaque pièce touche les deux rangs dessous et les deux rangs dessus. Une veste plus longue que son t-shirt repose ainsi sur le pantalon.
- **Mains hors contact :** un pouce accrochait l'ourlet du short. Une main peut donc traverser une cape ; le bras, lui, la pousse.
- **Veste sans ouverture devant :** elle est taillée d'une pièce, comme un pull.
- **Détail variable (socle 184) :** mailles de 2 cm de près, 4 cm plus loin, vêtement mené par les os au-delà, sommeil après 30 images calmes sans vent nouveau, réveil au premier mouvement ; une tenue endormie ne s'allège pas et s'affine à son tour, quatre à la fois. Les drapeaux suivent la même règle.
- **Vitesse :** une pièce se tend en un seul lancement de calcul, ses lots séparés par une simple barrière, ses sommets gardés dans la mémoire du groupe tant qu'ils y tiennent (32 Kio, environ 2 700 sommets ; toute la mémoire de groupe de la carte, jusqu'à 64 Kio, pour les plus grandes ; au-delà, seuls les maillages grossiers y passent et le plus fin reste dans la mémoire de la carte). Le t-shirt du jeu a 3 783 sommets, celui de la fiche 2 551 : `banc_tissu … jeu` mesure le premier. L'image demande une cinquantaine de lancements au lieu de 435, pour le même résultat. Les plis d'un sommet se résument à une ligne de raideurs. Un sommet cherche son triangle parmi tous les voisins un pas sur cinq ; entre deux, il ne passe que par l'arête dont il est le plus près (deux triangles à regarder au lieu de treize). Trente-deux courses décalées avant et trente-deux après donnent les mêmes mesures : ourlet du dos 89,1 et 89,2 cm, ventre 1,2 et 1,0 cm au pire. La recherche de voisins, une fois par image, commence par les cases proches et saute celles qui ne peuvent rien contenir de plus près. Chaque point rangé porte sa place à côté du suivant de sa case, et la grille se lit sans lectures atomiques, qui ne passent pas par la mémoire proche de la carte. La peau, le repli de la pièce et chaque couche voisine se cherchent dans des groupes séparés d'un même lancement : aucun n'attend l'autre. Lire quatre cases à la fois a été essayé : plus lent (2,47 ms au lieu de 2,16 pour dix coureurs). Banc : `cargo run --release -p se_cloth --example banc_tissu`.
- **Repos :** un pli serré tremble d'un ou deux millimètres sans aller nulle part, et empêchait tout sommeil. Sur un corps arrêté et dans moins de 0,5 m/s d'air, on juge l'écart de chaque sommet à sa place moyenne des 15 dernières images. Après 45 images de repos, un freinage de 8 par seconde au plus, qui tient lieu de frottement interne de l'étoffe, finit de l'arrêter. Il ne joue jamais sur un corps qui bouge ni dans le vent.
- **Plafond de travail :** l'ensemble des vêtements vaut au plus 16 tenues fines par image, une grossière comptant pour 0,3. Au-delà, les plus lointaines s'allègent. Le plafond est un travail et non un temps : le même vêtement est calculé sur toutes les machines, et une carte lente allège encore par son budget.
- **Creux de la peau :** à l'entrejambe et à l'aine, un sommet sorti d'un triangle pouvait rester 3 mm dans le voisin. Quand la correction dépasse 1 mm, on regarde une seconde fois. Sur trente-deux courses décalées de quelques millionièmes de mètre, il reste à 0 dans trente ; une ou deux gardent un sommet à 3 mm.
- **Vêtement grossier à l'écran :** les sommets que le calcul simplifié ne suit pas étaient posés au milieu de leurs voisins, sans regarder le corps ni l'autre vêtement : le short perçait le bas du t-shirt. Ils cherchent maintenant ce qu'ils touchent et s'en écartent, à l'image seulement. Il peut rester un point isolé d'un pixel ou deux. Ce calcul se fait une fois par sommet du tissu, puis chaque vêtement est recopié dans son tampon sans attendre les autres.
- **Short par-dessus le t-shirt :** nos mesures ne regardaient que la peau, et 3,2 % des sommets du short passaient par-dessus le bas du t-shirt, devant et sur la hanche. Deux causes : deux couches trop proches ne s'écartaient qu'à 0,1 m/s, moins vite que la cuisse ne les pousse (1 m/s maintenant), et un pli retourné du t-shirt poussait du mauvais côté (un triangle dont le dessus regarde la peau ne compte plus). Moins de 1 % aujourd'hui, vérifié par `the_short_stays_under_the_shirt`. À 3 m/s il en reste encore moins sur le tissu grossier, mais le t-shirt se décolle de 0,9 cm du ventre au lieu de 0,3 : écarté. À 1 m/s, 0,6 cm en moyenne (0,45 avant), dans la tolérance. Le tissu grossier garde quelques taches près de l'ourlet.
- **Peau qui perçait le short en course :** le corps réaliste est fait de morceaux posés l'un sur l'autre (torse et bras, jambes, short du modèle). Le tri qui retire la peau cachée enlevait aussi des bouts visibles, sous l'ourlet et à la hanche près du poignet : le tissu y tombait dans un trou. Le contact s'éteignait en plus sur les arêtes intérieures d'un triangle voisin d'un trou. Désormais, une peau au-delà du bord d'un autre morceau reste visible, seules les vraies arêtes du bord éteignent le contact, un sommet passe au morceau le plus proche là où deux se recouvrent, et la peau du contact monte en pente (4 cm) jusqu'à la marche d'un ourlet. Le corps dessiné ne change pas. Peau qui dépasse du short de plus de 2 mm, en course : 50 cm² par image avant, 0,2 cm² après (essai `no_skin_shows_through_a_running_short`). Au pire, 1,5 cm² sur une image : l'animation fait entrer l'avant-bras dans la hanche, et le short pris entre les deux s'enfonce de 6 mm au plus. Refaire tout le corps d'un seul morceau, comme pour ceux du catalogue, le déformait trop.
- **Tissu qui ne s'endormait jamais :** dans une foule immobile, une tenue se pose simplifiée, puis se réveille pour s'affiner. Quelques-unes gardaient alors un pli de manche qui tremblait sur lui-même sans fin, et coûtaient 1,1 ms au lieu de rien (une passe sur deux sur le PC fixe avec cent personnages ; 2 tenues sur 72 à l'essai, déjà avant la correction du short). Sur un corps immobile et sans vent, le frottement interne de l'étoffe monte maintenant par deux paliers : 8 /s après 45 à 105 images, comme avant, puis 60 /s de plus entre 120 et 240. La plupart des tenues dorment avant le second, et il s'annule au premier mouvement ou souffle. Sans lui, 9 tenues sur 72 bougent encore après 8 s ; avec lui, 144 sur 144 dorment (essai `clothes_always_come_to_rest`). Là où deux morceaux du corps se recouvrent, l'autre doit en plus être plus proche de 2 mm : un point de l'entrejambe passait de l'un à l'autre à chaque image.
- **Bout des bras fermé :** les mains sont retirées du contact, ce qui laissait l'avant-bras ouvert comme un tube. Les trous de la peau bouchés, l'ourlet du t-shirt entrait dans ce tube et restait pris au poignet dans 10 courses décalées sur 32 (3 avant). Une pointe arrondie ferme maintenant le bras : 2 sur 32, dans le vent seulement. Une pointe de la longueur de la main en donnait 1 sur 32, mais découvrait davantage le short (0,9 cm² au lieu de 0,2). Retirer aussi l'avant-bras aurait gâché les manches longues.
- **Trame de l'étoffe :** l'image de la trame a ses versions réduites (`MaterialMaps::fine`), sinon elle dessine des ondulations sur un vêtement vu à plus d'un mètre. Le matériau garde le shader simple.
- **Coût mesuré** (`vetements -- cost`, RTX 5070 Ti, 1080p, deux passes) : dix en course 1,96 ms (objectif 2), cent en course 1,81 ms (objectif 4 ; 38 calculés, 62 menés par les os), dix ou cent au repos 0 ms. Ce sont des médianes : les pires images montent à 2,5 ms. Cent personnages arrêtés se posent quatre à la fois ; le dernier s'endort après 48 s, et la foule coûte environ 1,35 ms d'ici là. Dix se posent en 1,8 s.
- **Mesures d'une course :** un décalage d'un millionième de mètre au départ fait varier la montée de l'ourlet du dos de 10,7 à 12 cm environ. Un écart qui grandit au tableau sans sortir de la tolérance se juge donc sur plusieurs courses, pas sur une (seize au moins : huit cachaient encore les cas rares).
- **Horloge :** celle de la partie. Une capture isolée rejoue 1,2 s du clip pour montrer le tissu en mouvement, une seule fois après l'habillage : les images suivantes d'un film continuent la même course.
- **Coupe reproductible :** le tailleur parcourt arêtes et os dans un ordre fixe. Deux machines qui habillent le même corps obtiennent le même vêtement, au bit près sur une même machine.
- **Clips du personnage par défaut corrigés** dans les `.glb` : le bassin sautait de 3 cm à chaque boucle et tirait la veste. La première clé du bassin (et des os qui le suivent) reprend la dernière. `tools/blender/personnage.py` est corrigé aussi, sans avoir été rejoué sous Blender. La démo Dernier Virage garde sa copie d'origine.
- **Rien sur le réseau que la tenue :** le composant `Clothes` voyage, chaque client calcule son tissu.
- **Un personnage habillé quitte le dessin en foule**, car sa tenue suit ses os image par image.
- **Ancien composant `Cloth` gardé** (réseau NeDO, habits souples du catalogue) pour les scènes qui l'utilisent.
- **Écarts laissés, sans paramètre changé pour les cacher :** va-et-vient de l'ourlet par rapport à la taille de 5,1 cm au lieu de 3,0 (± 1,5), retard de 20 ms au lieu de 11 (± 10) ; tissu pincé entre le bras et le flanc, ou entre les cuisses, où deux peaux se touchent et où aucune place ne reste.

## Choc de voiture comparé à de vrais essais (phase 187) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Quand le choc se calcule | En entier au premier contact, par pas de 0,2 ms, puis appliqué en un tick | Un choc dure 0,1 s, soit deux ticks : à 20 Hz, ni le pic ni la durée ne peuvent être justes |
| Image du choc | Chaque client rejoue la boîte noire image par image, voiture et tôle ensemble | Le serveur n'envoie que les bosses et une courbe ; le ralenti reste régulier |
| Force de l'avant | Par tranches de profondeur, réglée sur les essais de la fiche 12, jamais sur la vidéo | La voiture de la vidéo est trop molle |
| Deux tôles l'une contre l'autre | La plus dure cède en dernier ; à 5 % près, la moins enfoncée cède | Deux voitures égales se plient autant |
| Petit choc | Les 4 premiers centimètres reviennent presque en entier | Un pare-chocs de parking ne garde pas de bosse |
| Seuils des pièces, de la fumée et du feu | Ramenés aux enfoncements réels, plus petits | Les anciens supposaient une tôle qui pliait trop |
| Rebond d'un bateau | Garde ses anciennes valeurs | Les essais de choc ne parlent que de voitures |
| Épave | L'essieu écrasé frotte : elle s'arrête en un ou deux mètres | Elle roulait seule pendant dix secondes |
| Longueur de l'avant | Déduite de la taille ; 0,95 m pour la citadine, 0,7 m pour le camion, 0,85 m pour un véhicule construit de plus de 2,1 m de haut | Seul écart entre les types avec la masse : rien à régler |
| Poteau de côté | Poussée en travers, vitesse mesurée selon la trajectoire à 75° | C'est ainsi que l'essai FMVSS 214 est donné |
| Poteau de face | Aucune borne chiffrée | Aucun essai publié dans la fiche : jugé à l'œil |
| Vitres de côté après un choc de face | Restent en place | Elles tiennent dans les vrais essais, pas dans la vidéo |
| Voiture déjà froissée, vue par un autre conducteur | La tôle perdue est répliquée (`VehicleDamage.lost`) et gardée dans sa prédiction ; protocole 30 | Il la croyait entière : en la poussant, il était recalé de 24 cm, contre 3 cm maintenant |

**Coût.** Sur le PC fixe (Ryzen 7 9800X3D, 34a2eefb), trois passages de `banc_choc` par réglage, sans autre calcul en cours :

| Mesure | Tous les fils | Un seul fil | Objectif |
|---|---|---|---|
| Choc contre un mur, tick entier | 0,12 à 0,13 ms | 0,11 à 0,12 ms | moins de 1 ms |
| Carambolage de vingt voitures (80 chocs), tick entier | 1,29 à 1,33 ms | 1,37 à 1,45 ms | moins de 4 ms |
| Vingt voitures intactes qui roulent, cassables puis incassables | 0,068 à 0,069 et 0,067 à 0,069 ms | 0,077 et 0,077 ms | aucun écart |

Refaire la mesure : `cargo run --release -p se_vehicle --example banc_choc`, puis avec `RAYON_NUM_THREADS=1`.

## Break Cévenne, version 2 — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Dessin | Entièrement original, sans photo ni plan d'une voiture existante | Demande du mainteneur : le genre du break sportif, aucun droit d'un constructeur |
| État | Neuve au départ : ni usure, ni rayure. La boue et la poussière viennent en roulant, le gué les lave | Demande du mainteneur, puis essai routier demandé après le premier film |
| Tracé de la caisse | Lignes de caractère (courbes à courbure continue) reliées par des sections aux arêtes arrondies | Un pli se règle à un seul endroit et les reflets restent lisses |
| Fond des jours de tôle | Teinte de la caisse à l'ombre, au lieu du noir | Un jour de 4 mm fait moins d'un pixel à quelques mètres : le noir se hachait en pointillés |
| Peinture | Le vernis porte seul les reflets nets ; la base à paillettes est satinée (rugosité 0,46) | Une base lisse doublait chaque reflet d'un second bord, haché par les paillettes |
| Couleur | Cuivre métallisé : base métallique (0,92), rugosité 0,40, vernis net | L'orange opaque aplatissait les volumes et donnait un air de jouet |
| Reflets de la carrosserie | `ReflectionProbe` posée à 1,2 m au-dessus du goudron de départ | Placée d'office au milieu de la scène, sous le sol, la sonde renvoyait de la brume claire : le bas de la voiture paraissait éclairé de l'intérieur |
| Rétroviseurs | Coque sculptée sur un vrai pied, dessous noir, répétiteur, miroir bombé | Retour du mainteneur : la première forme paraissait posée sur la porte |
| Salissure | Couche de matière au masque `splash`, calculée par le script d'après la distance roulée dans la boue. Le reflet du métal et la couleur de la boue s'ajoutent chacun selon leur part ; une vitre salie devient opaque là où la boue la couvre | Aucune texture de plus, et la même couche sert à tout objet d'un jeu. Mélanger couleur et métal séparément donnait une couleur de rouille |
| Décor du centre d'essai | Bureaux peints derrière les vitres, atelier meublé avec les modèles de Dernier Virage, joints de bitume et traces de gomme découpés dans le goudron | Le décor nu paraissait en plastique à côté de la voiture ; aucun modèle ni image venu d'ailleurs |
| Herbe au bord des voies | Plaques de gazon à brins fins (`ScatterField`), et non `GrassField` | Les brins de `GrassField` font plusieurs centimètres de large : vus au ras du sol, ce sont des piquants |
| Fond de l'eau près d'une rive | Ce qui est dessiné juste sous l'eau, tant que ce fond est proche (`liquid.wgsl`, `bank`) | Le fond était remplacé par une couleur moyenne, d'où une bande grise. À la fusion avec `feat/graphismes-reference`, `bank` doit lire `rgb * min(a, 1.0)` : l'alpha y porte la part de reflet du ciel |
| Habitacle sombre | Exposition plus claire de 1,1 IL dans les vues intérieures (`essai.luau`), cuirs anthracite | La lumière calculée est juste (écart de 2 % avec la référence par lancer de rayons) : c'est l'œil qui doit s'habituer à l'ombre |
| Coutures | Un maillage par point, avec son trou dans le cuir | Une image de couture se voit dès que l'on approche la caméra |
| Allègement | `blender/alleger.py` retire du `.glb` les coordonnées de texture inutiles ; les niveaux de détail restent ceux du moteur | 18,6 à 16,3 Mo, image identique ; une seconde voiture simplifiée à la main ferait double entretien |
| Noms des pièces, cotes, fiche du véhicule | Identiques à la version 1 | Animations, scripts, conduite et collisions ne changent pas |

## Pluie, orages et surfaces mouillées (phase 194) — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Où sont les flaques | Dans les creux du décor, lus sur 1 m, et dans les défauts de quelques millimètres propres à chaque sorte de sol | Une flaque suit le terrain du créateur, sans motif posé d'avance |
| Partage en ligne | Rien n'est envoyé de plus que le ciel : chaque machine calcule les mêmes flaques depuis la pluie et le séchage des six dernières heures (`LivingSky.falls`) | Un joueur arrivé après l'averse voit le même sol mouillé. Protocole 28 (27 : phase 204) |
| Eau suivie | Carrés de 64 m autour des voitures et de la caméra, un pas toutes les deux secondes ; rien du tout quand il ne pleut pas et que tout est sec | L'eau change lentement ; un grand monde ne coûte pas plus |
| Gouttes à l'écran | Trois boîtes autour de la caméra, chacune avec les plus grosses gouttes de la loi de Marshall et Palmer ; au-delà de 24 m, le voile de pluie d'avant | Une goutte lointaine est plus fine qu'un pixel. Le nombre dessiné ne dépend pas de la violence de la pluie |
| Couleur mouillée | Une seule formule, d'après Twomey, Bohren et Mergenthaler, réglée sur les albédos d'Ångström | Tient pour le sable et le terreau, sans réglage par matière |
| Aquaplanage | Relation de Horne au-dessus des sculptures ; en dessous, exposants de Huebner et de Gallaway | Horne ne parle que d'une route inondée |
| Eau sur les vitres | Dessinée dans la matière `glass` : gouttes, coulures, buée ; les balais effacent ce qu'ils viennent de passer | Aucune image en plus, donc rien pour une scène sèche. Le dessin est le nôtre |
| Buée | Pièce à 21 °C, humide quand il pleut ; elle vient quand la vitre passe sous le point de rosée | Un choix : aucune mesure de l'habitacle n'existe dans le jeu |
| Essuie-glaces | `auto` par défaut | Un débutant n'a pas à savoir qu'il faut les allumer ; les autres réglages restent |
| « Fais pleuvoir » | Un vrai phénomène du ciel vient de l'ouest ; sa taille, sa force et son départ sont corrigés d'après la prévision pour tenir la pluie demandée | Tout le reste (éclairs, vent, son, flaques) en découle, sans scène écrite d'avance |
| Séchage | Temps réel, environ une heure pour une route au soleil ; `speed` de `set_sky` l'accélère | Le raccourcir en cachette fausserait la mesure |
| Façades mouillées dans les vitres | Le reflet relit la couleur de l'image jusqu'à une brillance de 0,3, puis passe peu à peu au calcul jusqu'à 0,8 (0,15 d'un coup auparavant) | Chaque coulure d'un mur changeait de méthode : la vitrine montrait une mosaïque claire et sombre. Le reflet garde un peu de la brillance vue depuis la caméra |
| Deux sources d'eau derrière une roue | La gerbe des dérapages laisse la place à celle de la pluie dès que l'eau au sol est connue ; elle reste pour une rivière, ou un temps réglé sans ciel vivant | Les deux se superposaient. Le réglage `dust` de `TyreEffects` agit sur les deux |
| Lumière d'un rideau de pluie | Un calcul pour quatre pas du regard, fait au milieu de ces pas (28 décembre) | Elle ne change que sur des centaines de mètres, et chaque calcul relit plus de vingt fois le ciel. Orage, rideau et arc-en-ciel comparés avant et après : écart moyen sous 0,06 niveau sur 255, 36 au plus sur quelques pixels |
| Soleil des rebonds et des reflets | Éteint quand les nuages le cachent partout à 800 m à la ronde : couche fermée ou gros nuage d'orage (28 décembre). Un seul coin au soleil le garde entier | Lueur, les rayons et l'éclairage « ultra » ne lisent pas l'ombre des nuages : sous un ciel fermé, ils éclairaient les façades en plein soleil, et la rue mouillée avait des reflets orangés. Il n'y a plus non plus d'ombre à chercher pour lui |
| Lame d'eau des flaques | Des paquets de gouttes de deux centimètres, qui se défont en vieillissant (28 décembre) | De près, chaque grain ressemblait à une boule de coton, puis, plus gros, à de la mousse déchiquetée |
| Gouttes hors de l'image | Écartées avant de chercher si un toit les abrite (28 décembre) | Même image, trois gouttes sur quatre en moins à calculer |
| Pas de calcul sous les nuages | Deux fois plus longs là où il n'y a que de la pluie (28 décembre) | Aucun bord de nuage à y trouver. Rue sous l'averse : 3 niveaux d'écart sur 255 au plus |
| Pluie devant un mur lointain | Le dernier pas s'arrête au mur (28 décembre) | Il le dépassait, et comptait de la pluie que le mur cache |
| Lissage des reflets | Un voisin donne sa profondeur et sa normale en une lecture, déjà rangées par la passe d'avant ; un reflet plus net que le pas du filtre n'est pas lissé (28 décembre) | Neuf reconstructions de position par pixel et par passe en moins. Vaut pour toutes les scènes |
| Reflet qui glisse sur une flaque | Sur un miroir plat et immobile, sa place à l'image d'avant se calcule d'un coup, au lieu de trois essais (28 décembre) | L'image d'un miroir plat est exacte : le point vu, de l'autre côté du plan |
| Un rayon sur deux dans les flaques | Essayé en damier, abandonné (28 décembre) | Aucun gain mesurable sans carte graphique, et des reflets un peu différents |
| Recherche des flaques | Des grands creux aux petits, arrêtée dès que les petits ne peuvent plus changer l'image (28 décembre) | Même eau, moins de calcul là où le sol est franchement sec ou franchement noyé |
| Reflet des murs mouillés | À mi-résolution dès une rugosité de 0,24, au lieu de 0,4 (28 décembre). Le sol garde 0,4 | Un mur sous la pluie donne un reflet flou, sans détail à perdre. Au sol, la même limite durcissait le bord des flaques |

**Mesuré.** Toutes les lignes du sujet « Pluie, orages et sols mouillés » du tableau de fidélité (`92_pluie.seref`) sont tenues : gouttes, chute, albédos, aquaplanage, éclairs, tonnerre, bilan de l'eau, séchage. Les albédos et le séchage sont calculés avec les fonctions du moteur, pas relevés sur une image. Aucune vidéo de route qui sèche n'a encore servi de contrôle.

**Coût.** RTX 5070 Ti, Vulkan, 1920x1080, qualité haute, 31 décembre (essai 12066e530, mêmes shaders que la version livrée) : rue de 120 m, 20 mm/h, sol mouillé, flaques et gerbes de six voitures (`--example banc_pluie`, trois passages, série répétée trois fois). Au sec 5,2 ms, sous l'averse 6,0 ms : **0,78 à 0,83 ms de plus, pour moins de 1 ms visée.** Versions d'avant : 3,26 ms le 28 décembre, 2,76 ms (b835d2867), 1,6 ms (43ef90a46), 1,33 ms (0386154d4), 1,1 ms (ac4458a2d), 1,0 ms (4857044e2). Le surcoût se partage entre le tracé des flaques (0,17 ms), les autres rayons (0,17), le lissage des flaques (0,15), la pluie et la brume (0,11), les nuages (0,09) et la scène (0,09). Le temps où la carte attend le processeur est compté à part. En ultra : 1,0 ms de plus (un passage, commit 3fda280e6).

**Ce qui l'a allégé.** Le shader des surfaces cherchait dans la scène, en 48 pas, un reflet que les rayons remplacent ensuite : il s'en passe, sauf si un liquide de l'image doit le refléter (`mirror_searched`). Un rideau de pluie recalcule sa lumière tous les douze pas au lieu de quatre : 3 niveaux d'écart sur 255 au plus. Un reflet net relit les rebonds déjà lissés de l'image au lieu de les recalculer d'après les sondes : la flaque montre la même façade que l'écran. La nuit aussi : dans la rue mouillée de référence, là où l'image change de plus de 4 niveaux sur 255, l'écart moyen au calcul exact passe de 11,5 à 9,4. Les gerbes lisent leur matière dans une image calculée une fois. Essayé et abandonné : fondre les reflets du sol humide vers la demi-résolution (12 % du tracé, et le bord des flaques change). Sous un nuage qui cache tout le soleil (`SUNLESS`), ni l'ombre du soleil ni son retour par les vitres ne sont cherchés : 0,75 ms de moins, au sec comme sous l'averse. Le programme des reflets recopiait six fois la recherche des obstacles vers une lumière (soleil et lampe, pour le point touché puis pour ce que son métal reflète) : retirer un de ces morceaux, même inutile à l'image, divisait par deux le tracé des flaques. Une boucle n'en garde qu'une (`matte`, `shade`) : image identique, 0,27 ms de moins au sec et 0,5 sous l'averse. De même, chaque recherche était écrite deux fois, pour le décor immobile puis pour ce qui bouge : une seule requête dans une boucle (`trace`, `light_past`) gagne encore 0,7 ms au sec et 0,9 sous l'averse, image identique au pixel près. Un grain de brume n'est dessiné que jusqu'où sa matière se voit, et le lissage des flaques ne lit plus les rebonds ; il lit les voisins d'un pixel une seule fois. Gouttes et gerbes se mélangent dans une couche à part (`rain.rs`), que le brouillard pose d'un coup sur l'image, la lumière indirecte et le reflet : chaque grain se mélangeait dans les trois (3 niveaux d'écart sur 255 au plus, le mélange répété arrondissait davantage). Sous l'averse, la pluie proche se parcourt à pas plus longs (`SOAKED_STRIDE`) : 3 niveaux d'écart sur 255 au plus. Là, elle oublie ses traînées fines et partage un calcul de lumière entre vingt-quatre pas au lieu de douze, avec des sorties de lumière cherchées en deux tronçons au lieu de trois : 0,1 ms de moins, 7 niveaux d'écart au plus. Vue de loin, elle garde ses pas et ses traînées, sinon son rideau se couvre de grain. La brume des roues se dessine à mi-résolution ; un pixel posé devant un bord ne lit que les voisins qui voient le décor à la même distance (0,04 ms de moins, 15 niveaux d'écart au plus en 1080p, bords nets). Une goutte trop fine et trop loin pour qu'un pixel la montre n'est plus dessinée (image identique). Essayés et abandonnés : rebonds et reflets dans une même boucle (0,1 ms de plus) ; une seule structure de rayons, refaite à chaque image, pour les petites scènes qui bougent (0,04 ms de tracé en moins, mais 0,14 ms de processeur en plus à 1 900 objets).

**Limites.** Sous un ciel à moitié couvert, les rebonds et les reflets gardent tout le soleil, même à l'ombre d'un nuage. Il pleut des gouttes sur une vitre vue des deux côtés, même quand un seul est dehors. Les vitres posées presque à plat n'en reçoivent pas. Une voiture simple (`arcade` ancienne) n'a ni gerbe par roue mesurée ni flottement.

## Relief creusé des matières — 2026-12-25

| Sujet | Décision | Raison |
|---|---|---|
| Pour quoi faire | Pavés, briques, joints, écorce, gravier, sol craquelé. Rebords, cadres et moulures restent en vrais polygones | Choix de Thomas : un objet posé sur un rebord doit y tenir, et le contour d'un objet reste plat |
| Où est la hauteur | Alpha de l'image de rugosité ; blanc : au ras du maillage, noir : au fond | Aucune image de plus : le verre lit déjà les 16 textures permises aux téléphones et aux navigateurs. Les formats compressés gardent cet alpha |
| Sens du creux | Toujours sous le maillage | Un objet posé sur des pavés touche leur dessus |
| Profondeur | En mètres dans les outils et l'éditeur, en part du côté de l'image dans le modèle (`extras.se_relief`), un cinquième au plus | Un objet agrandi garde ses proportions ; au-delà, l'image s'étire trop |
| Calcul | Marche le long du regard, un pas par pixel parcouru au plus, puis trois corrections. Le déplacement se calcule en pixels d'écran, sans tangentes | Le même déplacement vaut pour toutes les images de la matière, quelle que soit leur pose |
| Au loin | Rien n'est calculé quand le creux fait moins d'un demi-pixel | L'image est la même, au pixel près |
| Matières sans creux | Shader à part, compilé seulement si un modèle chargé en a besoin | Elles ne payent rien |
| Ombre dans le creux | Soleil seulement ; les lampes éclairent le fond sans ombre | Une marche de plus par lampe coûterait trop |
| Préréglages | Bas : coupé ; moyen : 16 pas ; haut : 32 ; ultra : 64 | Réglable par `set_render_effect relief` |
| Référence | Le même sol sculpté en polygones, vu en rasant, de dessus et sur un mur (`crates/render/tests/relief.rs`) : écart divisé par près de trois | « Juste d'abord » : l'image est jugée sur une vraie géométrie |
| Hauteur absente d'un modèle | Retrouvée à partir de la normal map (Frankot et Chellappa, 1988) ; sinon une image est demandée | La luminosité d'une photo n'est pas une hauteur : un joint clair ressortirait |
| Hauteur d'une matière Patine | Étirée du point le plus bas au plus haut avant d'être rangée | La profondeur réglée est la vraie, et le haut des pierres reste au ras du sol |

**Limites.** Le contour d'un objet reste plat. Les foules, le décor lointain fusionné, Maille, les reflets et le rendu de référence voient une surface plate. Un modèle dont l'image est un atlas peut montrer la pièce voisine au bord d'un morceau. Le pilote logiciel des conteneurs (lavapipe) n'applique pas l'anisotropie aux images lues au fond du relief : au loin, un mur vu en rasant y paraît lisse, même sans aucun creux. Sur une vraie carte, ces murs restent détaillés.

**Coût.** RTX 5070 Ti, Vulkan, 1920x1080, ruelle pavée où presque tout l'écran est creusé (`--example creux`, médiane de 180 images) : temps GPU par image, relief coupé puis complet avec ombres. Moyen : 1,62 puis 1,79 ms ; haut : 4,70 puis 4,93 ms ; ultra : 8,41 puis 8,66 ms. Au ras du sol, le surcoût va jusqu'à 0,30 ms. Les préréglages restent donc à 16, 32 et 64 pas.

## Des rayons moins chers — 2026-12-26

| Sujet | Choix | Pourquoi |
|---|---|---|
| Rayons et maillages | Une seule BLAS pour les maillages opaques d'un modèle ; le matériau touché est `instance_custom_data` + `geometry_index`. Un maillage qui se déforme reprend la sienne | Un village fait d'un modèle a 45 maillages aux boîtes superposées : chaque rayon les fouillait un par un. RTX 5070 Ti, 1080p : 41,5 à 38,4 ms |
| Rayon vers une lampe | Son globe est cherché d'abord, sur 30 cm ; le long trajet n'est parcouru qu'une fois | 119 lampes ont presque toutes un globe : le long trajet l'était deux fois. 2,2 ms de moins, image identique |
| Objets mobiles et rayons | La deuxième TLAS n'est pas interrogée quand elle est vide ; sous 20 000 objets, un carré fusionné rejoint le décor après 60 images | Dès que la caméra avance, des carrés changent sans cesse : tous restaient à part, et chaque rayon fouillait deux structures superposées |

## Pièce de référence et échelle de lumière (phase 186) — 2026-12-26

| Sujet | Décision | Raison |
| Unité commune | À la vraie échelle, 1 unité = 100 cd/m² pour tout ; soleil, ciel et ambiance sont multipliés par 294,1 | Les lampes en lumens et les écrans étaient déjà dans cette unité. Le jour seul change |
| Projets existants | Échelle d'origine tant que rien ne la demande ; `render.toml` (`light_scale = "real"`) est écrit dans chaque projet neuf | Aucune scène déjà réglée ne change d'allure |
| Lumière de nuit | La lune et le ciel de nuit gardent leur niveau d'avant, bien plus fort que le vrai (0,25 lux) : le facteur 294 s'éteint quand le soleil passe de l'horizon à 6° dessous | Une vraie pleine lune ne montrerait qu'une image noire. Le luxmètre n'est donc pas juste dehors, la nuit |
| Exposition automatique | Clarté visée d'après Krawczyk et al. (2005), de −4 à 16 EV, et 0,3 fois la vitesse vers le noir | Une pièce sombre reste un peu sombre, comme pour un œil ; l'ancienne ne remontait que d'un cran |
| Qualité « haute » à la vraie échelle | Lumière exacte (`path_lighting`, 32 rebonds), comme en « ultra » | Les sondes de Lueur laissent passer la lumière du dehors à travers les murs : pièce de jour trop claire de 33 % |
| Plafonds du calcul exact | Comptés dans l'unité du jour | En valeur absolue, ils retiraient jusqu'à 37 % de la lumière au bord de la tache de soleil |
| Tirage des rebonds en « ultra » et « haute » exacte | 30 % visent le ciel et 30 % les surfaces éclairées, d'après la direction moyenne retenue par case du cache ; le reste suit le matériau | La moyenne reste exacte (la densité compte toutes les façons de viser), avec un quart de grain large en moins par image. Coupé d'office depuis la phase 173 (`path_aimed`). Lire aussi le cache au premier rebond en retirait davantage, mais éclaircissait un mur de 3 % : écarté |
| Mémoire des rebonds et regard | Une case du cache par quart d'espace d'où la surface est regardée, deux fois plus large qu'avant ; à l'arrêt, un pixel encore granuleux est éclairé à chaque image | Une surface à relief renvoie plus de lumière vers sa source : une seule moyenne éclaircissait un mur de 3 %. Sur la RTX, la pire des 576 zones de jour passe de 6,3 à 3,2 % et l'image de jour de 0,054 à 0,050 face à la photo, pour 0,9 ms de plus de jour et 0,5 ms de nuit |
| Lampes neuves | 800 lumens (une ampoule de salon) à la vraie échelle, dans l'éditeur, par MCP et pour un appareil électrique | L'ancienne valeur par défaut vaut environ 10 000 lumens |

**Écart gardé.** En qualité « moyenne », la pièce de jour reste trop claire de 30 % (18,7 % en médiane des 576 zones), avec des taches près de la fenêtre : la lumière du dehors traverse les murs dans les sondes. Rien n'a été réglé pour le cacher.

## Caméra réelle (phase 210) — 2026-12-26

| Sujet | Décision | Raison |
| Où vivent les réglages | Composant `PhotoCamera` sur l'entité qui porte `Camera3d` ; un réglage absent est automatique | Un débutant ne règle rien, et les scènes sans ce composant gardent leur image au bit près |
| Exposition | Mesure en EV à 100 ISO avec K = 12,5, puis norme ISO 12232 (gris à 18 % à la sortie, quelle que soit la courbe de tons) | Les mêmes nombres qu'un vrai posemètre |
| Œil ou appareil | `adaptation = "eye"` garde l'exposition d'avant ; `"camera"` suit le posemètre, avec une zone morte de 0,25 EV | Une lumière qui tremble ne fait plus pomper l'image |
| Poids du ciel dans la mesure | Un cinquième de celui du reste | Un ciel gris clair faisait poser trop court, et le sol sortait sombre |
| Lumière sous la pluie | À l'échelle réelle, un ciel fixe de pluie laisse passer 16 % du beau temps (nimbostratus, Kasten et Czeplak, 1980), un orage moins encore | Le moteur donnait 38 000 lux sous la pluie. L'échelle d'origine et les ciels vivants ne changent pas |
| Essai de la maison | Pièce de référence avec une ampoule de 806 lm | Son plafonnier de 3 000 lm donne 7,1 EV, comme le calcul indépendant : plus clair qu'une maison ordinaire |
| Pleine lumière à grande ouverture | Un filtre gris s'ajoute et s'affiche dans les réglages | C'est ce que fait un chef opérateur ; sinon l'image serait blanche |
| Flou | Lentille mince, premier plan et fond calculés à part, à demi-taille, puis réunis | Un objet flou devant un sujet net doit déborder sur lui |
| Flou de mouvement | Nouvelle reconstruction : des instants de même poids pendant la pose. Elle sert à tous les flous de mouvement du moteur | L'ancienne donnait un filé trop court. Les scènes qui en ont un changent un peu |
| Bords d'un objet net ou en mouvement | Près d'un bord, la part de flou est moyennée sur les pixels voisins ; en mouvement, un pixel du bord prend la vitesse de l'objet et le décor sa couleur un peu plus loin | L'image est lissée, la profondeur et la vitesse ne le sont pas : il restait des marches d'escalier et une ligne nette |
| Cellule | 24 × 16 cases dans une petite passe, puis une addition | Tout lire dans un seul pixel coûtait 0,125 ms sur RTX 5070 Ti |
| Zones sombres | `shadow_lift` éclaircit par grandes zones ; à zéro par défaut | Le bas d'un habitacle en plein soleil est juste mais presque noir. Changer l'image de tous sans demander serait une surprise |
| Accessibilité | « Image nette » coupe flous, défauts et bruit ; « Réduire les animations » coupe le flou de mouvement et la respiration | Le confort du joueur passe avant le choix du créateur |
| Capture en mouvement | Une photo avec flou de mouvement calcule aussi l'instant d'avant | Une image isolée n'a pas de vitesse, donc pas de filé |
| Navigateur | Même exposition et mêmes objectifs, sans mise au point sur un objet nommé | La page ne reçoit pas le nom du sujet dans son dessin ; l'autofocus prend le relais |

**Mesuré** (rendu logiciel). Plein soleil : EV 14,9. Ciel d'orage, couvert de bout en bout : 12,4 ; ciel de pluie : 12,7. Maison le soir : 5,7. Flou d'un point à 3,3 % au pire de la loi, flou de mouvement à 2,2 %, flou d'une scène à 2,9 % du calcul rayon par rayon.

**Coût.** RTX 5070 Ti, 1920 × 1080, qualité haute, médianes de trois passages (`--example appareil`) : exposition 0,03 à 0,05 ms sur l'image entière ; flou d'objectif, défauts et flou de mouvement ensemble 0,71 à 0,74 ms. Sans appareil photo sur la caméra, rien n'est payé.

**Limites.** Un ciel vivant entièrement gris reste mesuré à 13,8 : sa part de ciel est plus claire que ce que reçoit le sol. L'objet qui masque l'arrière-plan flou cache ce qu'un vrai objectif verrait un peu autour de lui. De même pour un objet qui file : le décor caché derrière son bord est deviné d'après ce qui l'entoure, et une coupure peut se voir quand ce décor change juste à cet endroit.

## Sable, neige et boue en volume (phase 176) — 2026-12-26

- **Un seul calcul pour les trois matières** : points matériels MLS-MPM (Hu et al., 2018), vitesses APIC mêlées d'AFLIP (Fei et al., 2021). La grille est faite de carreaux de 4 nœuds, un découpage prévu pour être repris sur la carte graphique. `crates/grains` est la référence sur processeur.
- **Le frottement du sable reste 34°.** L'angle du tas et l'étalement d'une colonne en découlent ; il n'est jamais relevé pour cacher un écart.
- **Neige** : Cam-Clay modifié avec cohésion. Le seuil de tassement (1,9 kPa), son exposant (6,6) et la raideur (1,8 MPa) forment un seul jeu, calé sur les pressions d'Abele et Gow (1975) avec des contraintes de Cauchy. À 435 kg/m³ la loi reste 45 % trop dure : aucune exponentielle ne passe par les trois points.
- **Les modules de compression sont plus bas que les vrais** (son à 20 m/s dans le sable, 6 m/s dans la boue) : ils fixent la durée d'un pas, pas l'écoulement.
- **Deux corrections numériques, sans effet sur la matière** : la dilatation est partagée entre grains voisins (sinon la moitié ne porte rien), et la densité mesurée sur la grille l'emporte sur celle que le grain croit avoir quand elles se contredisent. Leurs réglages sont calés sur les solutions exactes de coulée. Le très léger brassage des pâtes, prévu au départ, est remplacé en phase 188 par une grille qui se déplace.
- **Résolution** : une couche doit avoir au moins huit à dix cellules d'épaisseur pour les écarts annoncés.
- **Le serveur garde un relief par colonnes, pas des grains.** Les quantités sont des entiers : la matière déplacée d'une colonne à l'autre est exactement la même, la masse ne dérive jamais et deux machines trouvent le même sol.
- **Portance de Bekker et poussée de Janosi-Hanamoto**, avec des valeurs publiées par sol. Une roue s'enfonce, freine et patine selon son poids, sa largeur et sa pression, sans réglage par véhicule. Une propulsion à pneus route reste donc prise dans 30 cm de sable sec : la résistance dépasse la poussée possible.
- **Le relief voyage par carreaux de 16 colonnes**, arrondi au millimètre, à 6 Ko/s au plus par joueur. Un sol intact n'est jamais envoyé : chacun le refait depuis `LooseGround`. Le protocole réseau passe à 33 (31 et 32 sont pris par les phases 183 et 189).
- **Une ornière ne fait pas relire tout le décor** : le morceau solide est remplacé sans changer la version du décor, sinon le vent, les liquides et les voitures garées repartiraient à chaque image.
- **Le sable, la neige et la boue n'arrêtent pas une caisse comme un mur** (`QueryFilter3d::hard`) : leur résistance est une force. Le ventre porte tant qu'il s'enfonce et ne rebondit pas ; ce qu'une caisse pousse coûte sa butée (Rankine) et l'élan donné à la matière. À 50 km/h dans 45 cm de neige, une voiture s'arrête en 34 m pied levé, 48 m pied au plancher, où elle reste prise.
- **Un marcheur ralentit à puissance égale**, d'après les coûts mesurés sur sable, neige et boue (Pandolf, Soule et Goldman) : lent dans la neige fraîche, normal sur un chemin tassé.
- **Rien ne glisse sous ce qui est posé** jusqu'au tick suivant : sans cela, un engin à l'arrêt s'enterre en poussant sans fin le sable qui revient sous lui.
- **La version carte graphique refait la référence**, grille creuse par carreaux de 4 nœuds et sommes en virgule fixe. Trois colonnes qui s'effondrent (`crates/client/tests/grains_gpu.rs`) finissent à moins d'un millimètre de la référence en hauteur et en étalement.
- **Les grains habillent le relief, ils ne décident de rien.** Là où une roue, un pied ou un objet passe, la surface s'ouvre sur 9 cm et des grains prennent sa place ; après 0,6 s de calme elle remonte et les recouvre. La masse reste celle du relief : rien à rendre, rien à perdre, et deux joueurs gardent le même sol.
- **Une seule zone de 12,8 m par sol**, autour de ce qui bouge le plus près de l'œil, et 200 000 grains au plus. Une colonne de plus de 21 cm n'en reçoit pas : ils ressembleraient à des cailloux.
- **Sable et neige plus souples à l'image** (son à 10 et 15 m/s) : deux fois moins de pas de calcul. Les forces du jeu ne viennent pas de là, mais de la portance.
- **Les grains posés dorment.** Un paquet de 4 × 4 × 4 cellules où rien n'a bougé depuis 0,3 s, sans voisin ni solide qui remue, n'est plus calculé ; s'il touche un paquet éveillé, il le porte encore. Sous une boule qui roule, il reste 32 % des paquets à calculer dans le sable et 39 % dans la neige, et le sillon diffère de moins de 0,5 mm en moyenne du calcul complet (`grains_gpu.rs`). Un solide qui s'en va réveille tout.
- **Un pas vaut la moitié de la durée limite** (0,4 avant), et la vitesse des solides n'y compte plus que pour un quart : la grille suit la matière, seul le son limite vraiment, tant qu'un grain ne franchit pas plus de 0,24 cellule par pas. Colonnes, cylindres, pas et sillon donnent les mêmes résultats avec bien moins de pas par image : 27 à 15 pour le sable sous la roue du banc, 36 à 22 pour la neige.
- **Une neige écrasée reste bornée** : elle ne dépasse pas la densité de la glace (917 kg/m³), son cisaillement ne dépasse pas ce que sa pression peut suivre, et un grain ne va pas plus vite que ce qu'il peut avancer en un pas. Sans cela, serrée dans moins d'une cellule entre une roue et le fond, elle s'emballait. Limite connue : tassée plusieurs fois de suite de 12 à 2 cm, ce qu'aucune roue ne fait, elle finit encore par éclater ; la roue du banc la tasse à 6 cm.
- **Une roue compte pour sa vitesse là où elle touche**, sous son moyeu : le dessus d'une roue qui roule va deux fois plus vite qu'elle, mais ne touche rien.
- **Coût mesuré sur la RTX 5070 Ti** (`banc_grains`, 200 000 grains, tous présents à la fin) : sable 2,9 ms par image, neige 3,9 ms, boue 3,4 ms, pour 4 ms demandées ; sans le repos des grains, 4,7, 5,9 et 3,4 ms.
- **Les parois de neige sont adoucies dans l'image seulement** : une moyenne avec les huit colonnes voisines, là où la pente dépasse la moitié. Le sol du serveur, la masse et les appuis ne changent pas.
- **Un grain seul en l'air se dessine en pincée** (sable, neige) : il porte des milliers de vrais grains, une grosse bille le trahissait. Le calcul ne change pas.
- **La mémoire de groupe est remise à zéro par tous les fils**, pas par le pipeline, qui le fait avec un seul.
- **Boue sur la carte graphique** : même loi que la phase 188, reflet pris à la verticale du fond, et grille déplacée toutes les six images. Écart avec la référence : moins de 4 mm en hauteur, 2 % en étalement.
- **Un sol meuble ne pousse pas une roue de plus de deux fois sa charge de repos** : au-delà, la roue s'y taille un chemin. Sans cette limite, un talus de 35 cm pris à 35 km/h lançait la voiture à 70 cm de haut, comme un trottoir ; elle le franchit maintenant en montant de moins de 35 cm. Limite connue : la valeur est réglée sur cet essai, pas mesurée.
- **Un objet qui tombe s'enfonce jusqu'où le sol a pris son poids et son élan**, avec la surface qui touche vraiment à chaque profondeur.

## Sable, neige et boue face aux mesures (phase 188) — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Où est le banc | `se_grains::laws`, treize essais, lus par la sonde `grains` du tableau de fidélité | Une seule mesure pour les essais automatiques, le tableau et l'outil MCP `fidelity_check` |
| Adhérence d'une pâte | Elle colle au décor par défaut, et tient en traction jusqu'à trois fois son seuil | Une boue mouille le sol. Sans traction, un cylindre se vidait par le milieu et s'affaissait de 65 % |
| Seuil d'une pâte | Plus grand cisaillement (Tresca), pas la moyenne de von Mises | La loi de Pashias est écrite ainsi ; une coulée sur une pente donne le même résultat avec les deux |
| Paroi qui colle | La matière y est prolongée par son reflet, en sens inverse | Le noyau coupé au bord pesait 14 % de trop sur une cellule et demie : la boue épaisse partait jusqu'à quatre fois trop vite |
| Volume d'une pâte | La densité mesurée corrige le grain dans les deux sens, et la grille se déplace à chaque déformation de 0,3 | Le volume dérivait de −14 à +9 % en vingt secondes, et les grains se rangeaient en couches qui glissent |
| Plans de symétrie | `Heap::mirror` : ni traversée, ni frottement, ni décollement | Le pas et la roue se calculent à moitié. Des blocs lisses laissaient la matière se décoller |
| Raideur du sable sous un pied | Son à 60 m/s au lieu de 20 dans l'essai du pas | Plus près de la vraie raideur : une plaque enfoncée suit alors la portance théorique. Le frottement reste à 34° |
| Durée des coulées | Boue fluide : 6 s depuis l'arrêt ; boue épaisse : 20 s depuis l'arrêt au mode complet, 3 s déjà lancée dans les essais automatiques | L'essai de 20 s prend plus d'une minute de calcul |
| Pâte coincée sous un pied | Contre une paroi collante à moins d'une cellule, la vitesse propre d'un grain ne dépasse pas celle de la grille de plus d'une chute d'une cellule | Elle croissait sans fin et arrêtait le calcul. Les deux coulées de référence restent justes (0,844 et 0,748 m/s) |
| Banc de sol dans la scène | Pendant le jeu, les grains se calculent en direct sur la carte graphique. Le calcul exact, sur la moitié des cœurs, donne les mesures, la descente du pied et de la roue, les captures, l'instant arrêté et la coulée sans fin | Règle de Thomas : une simulation tourne en temps réel dans le jeu. Le calcul exact d'un pas dans la neige demande une minute : il sert de référence. Les cylindres de sable et de neige en direct donnent les mêmes mesures, dans les tolérances de la fiche (test `grains_gpu`). L'empreinte d'un pied en direct s'écarte du calcul exact de 0,59 cm en moyenne dans le sable et de 0,15 cm dans la neige (cellule : 1,25 cm)  et de 0,45 cm dans la boue, hors de celle que la pointe soulève. La roue est comparée dans la boue seulement, par la matière qu'elle emporte |
| Fluidité du banc en direct | Son à 10 m/s dans le sable et 30 m/s dans la neige ; grains du départ gardés sur la carte et remis en place à chaque tour ; au-delà de 35 ms par image, l'essai passe au ralenti, jusqu'au quart | La vraie raideur de la neige (100 m/s) demandait 340 pas par image, pour 128 permis ; à 15 m/s, 211 grains se perdaient sous le pied. Recréer trois zones dans la même image coûtait à chaque tour |
| Départ du pied et de la roue | Ils suivent la descente exacte à mesure qu'elle se calcule, au ralenti au premier tour ; trois essais au plus avancent ensemble, en se partageant la moitié des cœurs | Attendre la fin laissait un bac immobile une vingtaine de secondes. Un calcul en cellules doublées, huit fois plus court, enfonçait le pied de 10 cm au lieu de 5 dans le sable |
| Boue poussée par la roue | Laissée telle quelle : elle s'empile contre la paroi du fond, plus haut que le bord dessiné | Le calcul exact, aux parois sans fin, l'y porte à 45 cm ; en direct, 30 cm |
| Boue sur la carte graphique | Mêmes garde-fous que le calcul exact : vitesse propre bornée contre un fond qui colle, dilatation bornée, grain ramené à la surface d'un pied ou d'une paroi ; zone élargie de 6 cellules | Sans eux, la boue pincée sous le pied jaillissait à 50 cm. Écart restant : la pointe qui sort soulève la boue à 15 cm en direct, 23 cm au calcul exact |
| Force du sol pendant la partie | Celle du sol déformable de la phase 176, relevée à chaque pas de jeu ; au pied, le poids et 1,15 fois le poids quand il se pose | Assez léger pour tous les personnages. La courbe exacte d'un pas vient du banc |

**L'affaissement du cylindre de boue, repris le 2026-12-28.** Le calcul donnait 45 % quand la loi de Pashias et al. (1996) dit 39,7 %, à 10 % près, et il ne s'arrêtait pas : 58 % au bout de 40 s. Trois erreurs de calcul en étaient la cause, et aucune propriété de la boue n'a changé.

| Sujet | Décision | Raison |
|---|---|---|
| Reflet de la matière sous un sol qui colle | Chaque grain le pose lui-même, à l'image exacte de chaque nœud | Lu entre les nœuds, il pesait 4 % de trop dès que le sol passait entre deux nœuds : la boue au repos était poussée sans fin. 6 % de temps de calcul en plus |
| Place d'un grain de pâte | Le terme qui la corrigeait par la densité mesurée est retiré | Il compensait l'erreur du reflet. Sans elle, il accélérait la coulée épaisse |
| Volume et grille d'une pâte | La densité mesurée ne corrige que ce qui se déforme (0,1 de déformation), et la grille ne se déplace que pour ce qui coule | Le volume ne dérive qu'en coulant. À l'arrêt, chaque déplacement de la grille secouait la boue et la faisait avancer un peu |
| Largeur des coulées d'essai | 8 cellules entre les deux plans de reflet, au lieu de 4 | Partie de l'arrêt, la coulée épaisse finissait à 0,88 m/s sur 4 cellules, et à 0,75 sur 8, 12 et 16 |
| Seconde référence du cylindre | Éléments finis (`tools/boue/affaissement.py`), même seuil et même viscosité, sans aucun code du moteur | La loi suppose des tranches qui restent plates. Ce calcul ne le suppose pas |

| Essai | Avant | Maintenant | Référence |
|---|---|---|---|
| Cylindre après 8 s | 45 % | 43,2 % | loi 39,7 ± 4 ; éléments finis 43,0 |
| Cylindre après 24 s | 51 % | 48,3 % | éléments finis 47,1 |
| Boue de 38 Pa sur 10° | 0,845 m/s | 0,829 m/s | solution exacte 0,845 ± 0,042 |
| Boue de 200 Pa sur 15°, déjà lancée, 3 s | 0,748 m/s | 0,741 m/s | solution exacte 0,754 ± 0,075 |
| La même partie de l'arrêt, 20 s | non relevé | 0,724 m/s | solution exacte 0,754 ± 0,075 |

**Ce que la ligne de la loi ne dit pas.** Elle est juste à la durée de l'essai, 8 s, inchangée. La boue s'affaisse encore un peu ensuite, dans les deux calculs : à 24 s, tous deux sortent des 10 % de la loi. C'est la loi qui est approchée, pas le moteur. Les deux lignes ajoutées au tableau comparent donc le moteur au second calcul, à 8 et à 24 s. Il reste un glissement très lent, de l'ordre de deux points d'écart au bout de 40 s.

**Pas repris sur la carte graphique.** Elle lit toujours le reflet entre les nœuds. Les grains n'y vivent qu'une fraction de seconde autour d'un pied ou d'une roue, ou le temps d'un tour de banc.

## Lumière ultra moins chère (phase 173) — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Rebonds visés de la phase 186 (`path_aimed`) | Réglage à part, coupé d'office | RTX, ultra 1080p : 0,15 ms de plus dehors, 0,6 dans la rue, 1,2 dans le verre, sans écart plus faible à l'arrêt. Pièce de référence de jour : écart 0,190 sans, 0,189 avec ; médiane des zones 3,2 % contre 2,8 %, sous les 5 % demandés |
| Lissage du grain | Aux deux premiers passages, un losange de 13 voisins presque égaux remplace le carré de 25 en cloche ; la variance lissée vient de quatre lectures entre les pixels au lieu de neuf | Même grain retiré et même largeur, pour moitié moins de lectures. Écarts égaux à 0,001 près dans six scènes |
| Programme taillé pour la scène (`path_fitted`) | Actif d'office. Le programme général sert tout de suite ; celui qui ne contient que l'utile se compile à côté du jeu et le remplace | Du code jamais exécuté ralentit chaque rayon : le GPU réserve de quoi exécuter tout le programme. Même image |
| Partie qui apparaît en jeu | Le programme général revient à l'image même ; un autre n'est demandé qu'après 120 images sans nouveauté, et une partie disparue compte encore 900 images. Quatre programmes gardés, un seul en compilation | Le pilote met de 1 min 40 à 4 min à en compiler un. L'image reste juste à chaque instant |
| Règle pour `trace.wgsl` | Ce qu'une scène peut ne pas avoir passe derrière une constante `HAS_…` (`fitted.rs`), et un calcul lourd n'y est écrit qu'à un seul endroit | Mesuré : 0,6 à 0,9 ms de plus pour du code éteint par un réglage |
| Un seul rayon d'ombre par rebond, partagé entre soleil, lampes et objets lumineux | Essayé, retiré | RTX, rue / verre / extérieur / salle des lampes : 11,8 / 9,4 / 3,5 / 9,5 ms contre 10,9 / 8,4 / 3,5 / 8,5 |
| Globe de la lampe cherché d'abord ; roulette sur le reflet des vitres | Essayés en ultra, retirés | Aucun gain au-delà du bruit de mesure (0,25 ms). Le premier reste utile en « haute », dont le programme est différent |
| Tirages partagés entre pixels voisins (réservoirs) | Pas poursuivi ; `path_reuse` reste coupé | Le gain vient d'ailleurs, et la méthode est proche d'un brevet américain (12 039 633). Lecture d'ingénieur, pas un avis juridique |
| Moyenne des images à l'anticrénelage | Vue immobile : arrondie au hasard, juste en moyenne, avant d'être rangée en 16 bits. Vue en mouvement : non, le gain est infime et la traînée derrière une voiture montait un peu | La carte graphique arrondit toujours dans le même sens : une vue immobile de la pièce à fenêtre perdait 1,3 % de sa lumière (conteneur) |
| Lissage du grain plus tolérant en mouvement | Essayé, retiré | Pièce à fenêtre 0,002 plus juste, mais salle des lampes de 0,090 à 0,102 (conteneur, 320 × 180) |
| Lissage du grain plus resserré | Essayé, retiré | Sur la RTX, noyau 0,24, 0,10, 0,045 : écart en mouvement plus haut de 0,2 à 1,2 % dans la rue, la pièce à fenêtre et le verre, et 2 à 6 % de grain en plus |
| Bord de l'image en mouvement | Un point dont la place d'avant était hors de l'image garde d'autant moins de tirages, aucun s'il était dehors de plus d'un demi-pixel | Le bord de l'image d'avant, recopié à chaque pas, s'étirait vers l'intérieur : 18 % de lumière en trop dans le test `ultra_light_is_not_stretched_from_the_image_edge`, 0,5 % maintenant |
| Tirages d'un pixel qui a encore du grain, vue immobile | Une image sur deux, comme à la phase 151. La règle « à chaque image » de la phase 186 est retirée | RTX, 1080p : elle assombrissait de 1 % les murs de la salle des lampes. Sans elle, écarts de 0,0418 à 0,0392 à l'arrêt et de 0,0498 à 0,0477 en mouvement, au même temps ; la rue perd 0,0004 à l'arrêt. La raison exacte de cet assombrissement n'est pas trouvée |
| Pixel éclairé une image sur huit en mouvement | Seulement si son grain est sous 0,15 (`QUIET_GRAIN`), au lieu de 0,3 | Rue en mouvement de 0,0652 à 0,0649, l'égal de la phase 151, pour 0,4 ms de plus (0,5 dans la salle des lampes) |
| Brume dans une pièce | Gardée telle quelle | Avant le lot 27, elle éclaircissait trop les pièces et cachait une lumière un peu faible. L'écart a monté quand elle est devenue juste |
| Partage de la lumière entre diffus et reflet | La lumière déjà comptée est notée avant de tirer la direction suivante | Quand ce tirage passe sous la surface, le chemin s'arrête : noté après, le direct comptait deux fois. Métal mat 6 % trop clair, sol 0,3 % |
| Images isolées et bancs | Une capture garde le programme général ; `Renderer3d::fit_light_now` compile le programme taillé avant l'image, pour mesurer | Une capture n'attend pas des minutes un gain de quelques millisecondes |


## Peau, yeux et cheveux de référence (phase 193) — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Têtes et yeux | Refaits depuis le corps de base de MakeHuman (CC0) ; noms des pièces, armature et expressions gardés | Les anciennes têtes étaient des ellipsoïdes : aucune loi de la peau ne s'y voyait. Les personnages déjà créés s'ouvrent sans changement. Aucune photo de personne n'a servi |
| Étalement sous la peau | Profil de Burley avec les distances mesurées par Weyrich, appliqué à l'écran sur la lumière directe seule | Une passe qui n'existe que devant un visage proche : une scène sans gros plan ne paie rien |
| Image de référence | Marche au hasard dans la peau, sans approximation | Il faut un juge plus exact que ce qu'il juge |
| Couleur d'une seule diffusion | Courbe recalée sur la solution exacte de Chandrasekhar, à moins de 1 % | La formule publiée la plus courante éclaircissait les peaux foncées de 4 % |
| Joues, tempes, nez | Lumière corrigée par la courbure moyenne de la peau, gardée dans chaque sommet | Une bosse perd de la lumière par ses côtés, un creux en reçoit. Sans cela, l'écart dépassait 5 % sur les peaux foncées |
| Peau trop claire | Une couleur de peau plus claire que toute peau mesurée est ramenée au bord des peaux possibles | Une couleur choisie à la main donnait un visage de craie. Les matières qui ne sont pas de la peau gardent leur couleur |
| Ombre des lampes sur un visage | Le rayon part vers la lampe, au lieu de s'écarter de la surface | Le nez perdait le bord de son ombre |
| Cheveux | Fibre de Marschner ; la lumière qui les traverse est atténuée par le nombre réel de mèches croisées | Une coiffure crépue ou rase n'a pas la même densité qu'une coiffure longue |
| Finesse des mèches | Trois niveaux, à 3 et 10 m ; au loin, les chevelures semblables sont partagées | Le volume et la couleur restent les mêmes : le passage ne se voit pas |
| Pendant que les mèches poussent | La pièce « cheveux » du catalogue reste à l'écran | Personne n'attend et personne n'apparaît chauve |
| Pupille | Watson et Yellott, sur la lumière que reçoit le visage, sans attendre la carte graphique ; mise à jour à moins de 10 m | Au loin, elle ne se voit pas |
| Points des mèches | Courbe lisse par les points tracés, réduite aux endroits où la mèche tourne | Des segments égaux cassaient les boucles et gaspillaient des triangles sur les parties droites |
| Mèches éclairées une fois par pixel | Rangées d'abord (direction, distance, place sur le cheveu), puis éclairées par un triangle plein écran | Une mèche est plus fine qu'un carré de quatre pixels : dessinée directement, elle faisait éclairer le même pixel plusieurs fois. Avec MSAA ou sans profondeur d'abord, l'ancien dessin direct reste |
| Mèches cachées sous les autres | Remplacées par une mèche sur trois, plus large ; seulement hors du niveau le plus fin | Un cinquième de triangles en moins. Les retirer tout à fait laissait voir le jour à travers les longueurs |
| Peau et vêtements en profondeur d'abord | Tout le corps d'un personnage passe d'abord en profondeur seule, visage à expressions compris | Les faces arrière de la tête et la peau sous les vêtements étaient éclairées, puis recouvertes |
| Peau proche dessinée une seule fois | Surface et lumière à étaler sont écrites ensemble, dans six cibles de 48 octets par pixel ; sinon la peau est redessinée | La seconde passe refaisait tout le calcul de la peau et de ses ombres. Même image |
| Reflet d'une peau sèche ou d'un cheveu | Pas de rayon quand il compterait pour moins de 1,6 % de la lumière ; œil, lèvres mouillées, sueur et peau rasante gardent le leur | Un rayon de 48 pas par pixel pour un niveau d'écart sur 255, sur 88 pixels de l'image d'essai |
| Ombre d'un visage | Dessinée avec les mêmes blend shapes que le visage | L'ombre d'un autre visage tombait sur la bouche et le menton |
| Dents | Lumière du ciel selon l'ouverture de la bouche (`LivingLook::mouth`) | Une fente claire se voyait entre des lèvres fermées |
| Distance d'un personnage | Mesurée jusqu'à sa boîte, sans la marge gardée pour ses mouvements | Sa sphère arrivait à 27 cm de la caméra quand il était à 50 : un gros plan dessinait un million de triangles de cheveux au lieu de 170 000, pour la même image |
| Longueur près de la mâchoire | La forme simplifiée de la tête est corrigée à la racine de chaque mèche | Une barbe de 6 mm était étirée jusqu'à 3 cm |
| Sourcils et cils | Même teinte que les cheveux, avec plus de pigment | Des cils blonds comme les cheveux donnaient un regard sans contour |
| Qualité du portrait comparé | Haute, tête entière, carreaux d'un trentième de la hauteur ; ceux que touche le fond uni sont écartés | La qualité moyenne simplifie la lumière à l'ombre ; à contre-jour, un bord de ciel pèse plus que la peau |
| « Femme noire », « homme blanc » | La couleur dite juste après une personne est celle de sa peau ; cheveux et yeux non dits suivent une peau foncée | La phrase donnait une peau tirée au sort |
| « Sans chapeau », « sans barbe » | Retirés après le tirage au sort | La phrase a toujours le dernier mot |
| Réseau | Protocole 34 (31 : phase 183, 32 : phase 189, 33 : phase 176) | Un client d'avant n'a pas les nouvelles pièces |

**Mesuré.** Écart moyen entre le jeu et l'image de référence, sur une tête sans cheveux, claire, moyenne et foncée : soleil 2,2, 2,5 et 4,0 % ; ombre 3,2, 3,5 et 4,2 % ; lampe 2,4, 2,8 et 4,8 % ; contre-jour 3,0, 3,4 et 4,2 %. Toutes les lignes sont dans `88_visage.seref`.

**Coût.** RTX 5070 Ti, 1920 × 1080, qualité haute, médianes de trois passages (`--example banc_visages`), avant puis après la phase : visage en gros plan 3,05 et 3,51 ms, cinquante personnages 4,27 et 4,05 ms. Au processeur : 1,04 et 1,23 ms, 2,21 et 3,12 ms.

**Limites.** À contre-jour, le liseré des cheveux vus de loin est plus faible que dans la référence. De très longs cheveux traversent l'épaule. Le corps, sous le cou, garde sa forme d'avant.

## Se déplacer dans la vue de l'éditeur — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Clic droit en 3D | Tourne la tête, et ZQSD avancent (touches de position : WASD en QWERTY) | C'est le geste des jeux et des autres moteurs ; tourner autour d'un point reste sur le glisser dans le vide |
| Lettres d'outils | Q, W, E et R changent d'outil, sauf pendant que la souris tient la vue | Les deux habitudes cohabitent, comme ailleurs |
| Molette | Va vers le point sous la souris et continue une fois arrivée | L'ancien zoom visait un point invisible et se bloquait à 20 cm de lui |
| F et Maj+F | F va à l'objet choisi (toute la scène si rien n'est choisi), Maj+F montre toute la scène : l'inverse d'avant | F cadre la sélection dans les autres moteurs |
| Flèches | Déplacent l'objet choisi ; sans objet, elles déplacent la vue si la souris est dessus | Se promener sans souris, sans changer l'ancien usage |
| Vitesse | Suit la distance de ce qu'on regarde, accélère pendant trois secondes, Maj × 4, molette pour régler | Précis dans une pièce, rapide dans une grande carte, sans réglage |
| Boutons sur la vue | Main, + et −, tout voir, axes cliquables ; cachés pendant la partie et dans une vue étroite | Un débutant ou un pavé tactile n'a besoin d'aucun raccourci |

## Qualité de l'image dans l'éditeur — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Deux choix | Un pour la vue de la scène, un pour « Jouer » | On se promène en faible et on juge le jeu dans la qualité voulue |
| Où ils vivent | Préférences de la personne, à côté du thème ; ni la scène, ni le projet, ni le jeu exporté ne changent | Un ordinateur modeste ne doit pas abîmer l'image du jeu des autres |
| Au départ | « Comme le jeu » pour les deux | Rien ne change pour qui n'y touche pas |
| Vue de la scène | Le préréglage choisi décide aussi des effets coûteux réglés un à un par le créateur ; il garde leur force, leur absence, les couleurs et l'exposition | Sinon un jeu réglé à la main en rayons complets resterait lent en « faible » |
| Essai | La même image qu'un joueur qui choisit ce préréglage dans le menu d'options | L'essai doit dire la vérité sur le jeu |
| Captures de l'IA | Toujours à la qualité du jeu | L'IA juge ce que verra le joueur |

## Fiches des technologies pour les IA — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Où l'IA les trouve | `find_tools` place la fiche du sujet avant ses outils ; la consigne de connexion n'en dit qu'une phrase | Une IA cherche avant d'agir. Une longue consigne serait lue à chaque connexion, même pour un jeu qui n'a ni ciel ni eau |
| Contenu d'une fiche | Quoi utiliser, une recette d'appels, les réglages réalistes, le coût, comment alléger, ce qu'il ne faut pas recoder | Une liste d'outils dit ce qui existe, pas par quoi commencer |
| Coûts | Chacun porte sa machine et cite le document du dépôt d'où il vient ; sans mesure, la fiche le dit | Un chiffre inventé serait répété par toutes les IA. Si la mesure change dans le document, un test demande de corriger la fiche |
| Recettes | Jouées telles quelles dans l'éditeur par un test | Un exemple faux est pire que pas d'exemple |
| Obliger l'IA | Non : elle peut toujours écrire son script ou son shader | Un jeu peut vouloir un ciel que le moteur ne fait pas |

## Coupe Cévenne et herbe en pente — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Place du jeu | `demos/circuit-cevenne` ; l'exemple « Circuit 3D » ne change pas | L'exemple sert d'exercice aux débutants, et une voiture de 25 Mo est trop lourde pour l'installeur |
| Route | Dessinée point par point (`course.json`), puis construite par le moteur de courses | Un tracé tiré au sort n'a pas de ligne droite de départ ni d'enchaînements choisis |
| Habillage | Un script reprend la route et le terrain du moteur, garde leurs formes et change leurs matières | La voiture roule sur le même sol, et le jeu reste celui que `race_*` sait modifier |
| Rivales | Break sans habitacle ni moteur, vitres sombres, repeint au premier lancement | Cinq intérieurs invisibles auraient coûté plus que toute la course |
| Herbe en pente | Une carte du sol dans `GrassField`, lue par le shader : hauteur sur 16 bits et quantité d'herbe | Une seule zone suit tout le circuit. Des centaines de petites zones plates auraient fait des marches |
| Au loin | Pas d'herbe dessinée à plus de 55 m ; le sol prend la même teinte | Au-delà, un brin est plus fin qu'un pixel |
| Heure | 10 h 36 | L'après-midi, le soleil rasant blanchissait les pentes vues à contre-jour |

**Limite.** Si un réglage du jeu refait la route (`race_*`), relancer `habiller.py` : sinon la nouvelle route a les matières simples du moteur.

## Objets prêts à poser — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Format | Le `.seprefab` existant, complété (version 3 : `description`, `settings`, liens entre parties) | Un second format ferait la même chose. Les fichiers de version 2 s'ouvrent toujours |
| Lien | Composant `PrefabLink` sur chaque partie posée ; seulement pour un prefab à un seul objet principal | Sans objet principal, rien ne dit quelles parties vont ensemble une fois la scène modifiée |
| Prefab modifié | Fusion à trois : ancien prefab, nouveau prefab, objet posé. Scène ouverte, autres scènes et variantes en un seul lot annulable | Ce qui a été changé à la main sur un objet ne se perd pas |
| Réglages | Ils restent à l'objet quand il est reporté dans le prefab ou rendu identique, sauf demande (`settings: true`) | Une porte lente ne doit pas ralentir toutes les autres |
| Plusieurs scripts | `Script` garde `path` et gagne `more` | Les scènes et les scripts existants ne changent pas |
| Réseau | `PrefabLink` reste sur le serveur | Le joueur reçoit les parties elles-mêmes |

**Limite.** Un `.seprefab` modifié à la main hors des outils ne met pas à jour les objets déjà posés ; `prefab_revert` le fait objet par objet.

## Testeur IA (phase 217) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Exploration | Une archive des endroits atteints, d'où l'on repart en refaisant les gestes ; pas de réseau de neurones | Marche dès la première minute, sur tout jeu, sans entraînement ni carte graphique |
| Pas de pouvoir caché | Le testeur lit le monde pour reconnaître un défaut, mais n'agit que par les boutons du jeu | Un défaut trouvé est un défaut qu'un joueur peut rencontrer |
| Preuve | Un soupçon n'est annoncé que s'il revient dans une partie neuve | Une liste pleine de fausses alertes ne serait plus lue |
| Temps | Dix minutes au plus, arrêt quand rien de nouveau n'apparaît, un cœur laissé libre | L'éditeur reste utilisable pendant le test |
| Correction | Toute prête quand elle est sûre, sinon une demande à donner à son IA ; toujours par `Command` | La personne accepte, et Ctrl+Z annule |
| Rapport | Dans `.simpleengine/testeur/` | Hors du jeu exporté et du projet partagé |

## Souris pendant l'essai d'un jeu — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Quand le jeu prend la souris | Quand il la demande (`capture_mouse` ou `input.capture_mouse`), même règle que le jeu exporté | Un jeu au curseur garde son curseur, et l'essai montre ce que verra le joueur |
| Raccourci | Maj + touche à gauche du 1, par sa place | « ² » en AZERTY, « ` » en QWERTY : même geste |
| Revenir au jeu | Un clic dans la vue ou le même raccourci ; ce clic ne tire pas | Comme dans le jeu exporté |
| Essai lancé par l'IA | Attend un clic avant de prendre la souris | La personne est peut-être en train de faire autre chose |
| Interface pendant la capture | Ne reçoit ni les clics ni les touches, sauf F5 | Un tir n'appuie pas sur un bouton caché derrière |

## Sons à la fin d'une partie — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Arrêt de l'essai | Tous les sons et la musique se taisent aussitôt | Un son long continuait sur la scène en cours d'édition |
| Pause dans l'éditeur | Sons et musique figés, repris au même endroit | Comme le reste du jeu |
| Changement de scène | Les sons lancés par `audio.play` s'éteignent en 0,3 s, sauf ceux du bus `ui` | Le bruit d'une scène quittée n'a plus de raison d'être, mais le clic du bouton « Retour » s'entend |
| Musique au changement de scène | Continue, comme avant | Un jeu peut garder la même musique d'un niveau à l'autre |

## Serveur d'équipe (phase 221) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Données | Des fichiers JSON dans un seul dossier, sans base de données | Une équipe, ce sont quelques dizaines de comptes. Une sauvegarde est une archive que l'on peut ouvrir et lire |
| Un seul programme à la fois | Fichier `serveur.lock` tenu par le serveur ; les commandes d'administration l'arrêtent puis le relancent | Deux programmes qui écrivent les mêmes comptes en perdraient |
| Chiffrement | Un certificat propre au serveur, toujours là, dont l'empreinte est dans le lien d'invitation ; en plus, un certificat public automatique (Let's Encrypt), même pour une simple adresse IP | L'éditeur vérifie le serveur sans dépendre de personne. Le navigateur, lui, demande un certificat public pour ne pas afficher d'avertissement |
| Cryptographie | `aws-lc-rs`, déjà livré avec l'éditeur | `rustls` abandonne son autre fournisseur, `ring` |
| Programme Linux | Lié à musl, sans bibliothèque du système | Le même fichier marche sur Debian, Ubuntu, Fedora, Alpine |
| Droits | Vérifiés par le serveur seul, à chaque demande. Un projet non partagé répond « inconnu » | Cacher un bouton ne protège rien, et le nom d'un projet peut être un secret |
| IA | Au plus les droits de la personne, qui peut réduire à la lecture ou couper. Jamais les comptes, la sécurité ni le serveur | Une IA qui se trompe ne doit pas pouvoir enfermer l'équipe dehors |
| Mot de passe et clé SSH | Aucun outil MCP n'en reçoit. L'assistant ouvre un terminal avec le `ssh` de la personne | Ce qui n'est pas lu ne peut pas fuir |
| Double authentification | En option, sauf si un administrateur l'exige des administrateurs | Un débutant doit pouvoir commencer sans |
| Commande d'installation | Le script est un fichier de chaque version publiée, avec l'archive et ses empreintes | Rien d'autre à héberger, et le script va avec la version qu'il installe |

Nouvelles dépendances, dans `se_team` et seulement avec la feature `server` : `argon2` (mots de passe), `instant-acme` (certificat public), `x509-parser` (date d'expiration), `qrcodegen` (code à scanner avec le téléphone), `sha1` (imposé par les applications de double authentification). Toutes en Rust.

**Limites.** Le certificat public a été essayé avec un serveur d'essai de l'autorité (Pebble), pas encore avec Let's Encrypt. Un certificat pour une adresse IP dure six jours et se renouvelle seul : le port 443 doit rester ouvert.

## Projet partagé (phase 222) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Rangement | Chaque contenu une seule fois, sous son empreinte ; une ligne d'historique par version | Un fichier déjà reçu ne repart jamais, une version tient en quelques octets, et une écriture coupée ne touche rien de ce qui existe |
| Pas de `se_assets` ici | Le manifeste de la phase 12 reste celui du jeu en ligne ; `se_team::share` a le sien | Le premier distribue des assets, dans un sens. Ici tout le projet voyage, dans les deux sens, avec un auteur et des conflits |
| Conflits | La première version reçue reste en place ; l'autre va dans `conflits/<date> <nom>/`, partagée elle aussi | Rien à choisir dans l'urgence, rien de perdu. Hors de `assets/` et `resources/` : le jeu ne charge pas un script en double |
| Suppression contre modification | La modification l'emporte | Un fichier de trop se retire en un geste, un travail perdu non |
| Versions | Tout l'envoi passe, ou rien ; revenir en arrière ajoute une version | Personne ne reçoit une moitié de changement, et l'on peut toujours revenir du retour |
| Historique jamais effacé | Aucune purge automatique. Seuls les contenus que plus aucun projet ni aucune sauvegarde gardée ne cite partent, après 7 jours | Un projet sans son passé ne permet plus de revenir en arrière. Le prix : la place prise sur le disque du serveur |
| Ce qui n'est pas partagé | Fichiers cachés (sauf `.gitignore` et `.gitattributes`), `dist/`, `target/`, fichiers temporaires, raccourcis | Propres à un PC ou refaits tout seuls ; certains réglages d'outils lancent des programmes à l'ouverture |
| Secrets | Repérés au nom et au contenu, signalés avant l'envoi. Un `.zip` est ouvert par le serveur : ses secrets sont signalés avant d'entrer dans le projet, mais l'archive a déjà fait le trajet | Le navigateur ne sait pas ouvrir un `.zip` sans une bibliothèque de plus. Le dossier, lui, est vérifié sur place |
| IA et secrets | Une IA ne peut pas accepter l'envoi d'un tel fichier | C'est à la personne de décider |
| Sauvegarde du jour | Comptes et historiques seulement ; le contenu des fichiers reste dans `objets/`, à l'abri du ménage. La sauvegarde **téléchargée** contient tout, la copie S3 envoie chaque contenu une fois | Recopier 5 Go chaque jour pendant 14 jours remplirait le disque |
| Version du moteur | Comparée sur ses deux premiers nombres (0.3). Un chef de projet la fait monter depuis le panneau | Une correction ne change pas les fichiers ; une version, parfois |

## Réglage automatique par la mesure (phase 175) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Où l'on mesure | Dans un second moteur de rendu, hors écran, à la taille de la fenêtre ; la partie est en pause | L'interface du jeu et la synchronisation verticale ne faussent rien. Prix : la mémoire des modèles est prise deux fois pendant la recherche |
| Une mesure | La caméra marche 24 images puis s'arrête 12 images, dans la vue de la scène et une autre tournée d'un tiers de tour. Temps : la vue la plus lourde, sans les 10 % d'images les plus longues. Écart : FLIP à l'image « ultra », moyenne du mouvement et de l'arrêt | Un réglage peut être juste à l'arrêt et laisser des traînées. L'ultra est prise après le même nombre d'images : seule la différence de réglage compte |
| La recherche | Les quatre préréglages, puis chaque réglage changé seul autour du meilleur qui tient, puis le meilleur ensemble calculé d'un coup et mesuré en vrai, et ainsi de suite | Le résultat n'est jamais moins bon que le meilleur préréglage. Deux économies ne s'ajoutent pas toujours : l'ensemble est toujours vérifié |
| Marge | 10 % du temps d'une image pendant la recherche, 7 % à la vérification, trois ou quatre séries de 60 images | L'interface et les moments chargés doivent y tenir |
| Le créateur | Ce qu'il a réglé lui-même ne change pas, sauf le préréglage | L'allure du jeu est son choix |
| Le joueur | Son préréglage passe devant les réglages trouvés. Lancer le réglage automatique oublie ses choix de préréglage, d'échelle, d'ombres et de distance ; « Rétablir par défaut » oublie les réglages trouvés | Le dernier geste gagne |
| Une scène jamais mesurée | Prend les réglages de la dernière scène mesurée | Mieux que revenir au préréglage, sans arrêter la partie |
| Quand le jeu, le moteur, le pilote ou la taille change | Une recherche de 30 secondes repart des réglages connus à l'ouverture de la scène. Échap l'arrête, et elle ne revient pas pour ce changement | Une mesure ne vaut que pour ce qui a été mesuré |
| Machine très lente | Si une image « ultra » dépasse 60 ms, chaque essai prend deux fois moins d'images, et la vérification 24 par série au lieu de 60 | La recherche doit finir en moins de deux minutes. Une telle machine n'est pas départagée par quelques images de plus |
| Grandes images | L'écart se lit sur une soixantaine de carreaux de 128 pixels répartis dans l'image, à pleine finesse, dès que l'image en compte deux fois plus | En 4K, comparer chaque pixel prenait plus de temps que dessiner : la recherche s'arrêtait après trop peu d'essais |
| Programme de lumière taillé pour la scène (phase 173) | Si le jeu ne s'en sert pas encore, tous les essais gardent le programme général | Compilé à côté, il arrivait au milieu de la recherche : la même ultra passait de 92 à 44 ms |
| Fréquence de la carte | Avant chaque série de la vérification, 0,4 s de travail lourd ; la série la plus rapide compte, dès que deux sur trois se confirment à 3 % | Le même réglage passait de 4 à 6 ms d'une recherche à l'autre. Une carte peu occupée peut ralentir ; ce n'est pas prouvé ici |
| Shaders préparés pendant la recherche | Ce temps est rendu à la recherche, jusqu'à 105 s avant la vérification (60 s pour une recherche de 30 s) | Une première recherche en forêt n'a fait que 11 essais, la carte presque inactive pendant 80 s |
| Images aussi belles (écarts à 1 % près) | La moins chère est gardée | Sinon le hasard des mesures choisit entre elles |
| Réglages qui vont ensemble | Avant de changer un réglage à la fois, la recherche essaie la lumière par rayons dans l'image la plus petite, puis plus grande tant qu'elle tient, et les rayons de « high » au plus léger | Seule, la lumière par rayons est trop chère, et une image plus petite n'aide que si elle est allumée : une recherche sur trois la manquait dans la pièce à fenêtre en 1440p |
| Relancer la recherche | Les réglages en place restent s'ils tiennent et si rien n'est plus fidèle d'au moins 10 % | Le jeu ne change pas d'allure ni de cadence pour un gain à peine visible |
| MSAA ×2 | Retiré des essais ; une scène qui le demande sans que l'appareil l'accepte prend ×1 | Le moteur n'active pas l'option de wgpu qui l'autorise : ces images étaient invalides |
| Où c'est gardé | `reglages_auto.toml`, dans le dossier du joueur ; pour l'éditeur, à côté de ses préférences | Lisible, modifiable, et hors du projet : cela ne vaut que pour cette machine |
| Éditeur | Appliqué pendant « Jouer » avec « Comme le jeu », jamais à la vue de la scène ni aux captures | Le créateur construit et juge le jeu qu'il publie |
| Qualité adaptative | Laissée coupée | Elle ferait varier l'image autour d'un réglage déjà mesuré |
| Téléphone et partie en ligne | Refusé avec une explication | Un téléphone adapte déjà sa qualité ; en ligne, la partie ne peut pas s'arrêter. Les réglages trouvés hors ligne servent aussi en ligne |

**Mesures du 2026-12-28**, RTX 5070 Ti, pilote 621.40, `banc_reglage`, un processus neuf par scène. Commit `ff6d6c287` pour les trois lignes marquées †, `40ad4d30c` pour les autres, pas remesurées depuis. Temps vérifié, écart à l'ultra (0 : la même image), écart en moins par rapport au meilleur préréglage qui tient, puis différence de temps entre deux recherches : la même relancée, et une autre qui ne sait rien de la première.

| Scène | 60 i/s en 4K (16,67 ms) | 144 i/s en 1440p (6,94 ms) |
|---|---|---|
| monde3d | 5,37 ms, 0 (l'ultra tient) ; 0,0 et 0,0 % | 2,40 ms, 0 (l'ultra tient) ; 1,0 et 0,7 % |
| forêt | 7,79 ms, 0,015, −47 % ; 1,8 et 1,5 % | 4,39 ms, 0,013, −51 % ; 0,8 et 1,1 % |
| rue mouillée de nuit | 14,33 ms, 0,078, −70 % ; 1,6 et 1,0 % | 4,91 ms, 0,085, −67 % ; 4,5 et 4,3 % |
| marché de nuit | † 13,96 ms, 0,057, −20,3 % ; 2,0 et 2,3 % | † 5,23 ms, 0,061, −46 % ; 0,4 et 3,2 % |
| pièce à fenêtre | 13,10 ms, 0,046, −74 % ; 1,2 et 0,9 % | † 5,65 ms, 0,043, −75 % ; 0,6 et 0,8 % |

- **Cadence :** tenue 10 fois sur 10. **Durée :** 8 à 98 s.
- **Image :** au moins 20 % plus proche de l'ultra dans les 8 cas où l'ultra ne tient pas, de justesse au marché de nuit en 4K. Il s'arrêtait à 18 % en `40ad4d30c` : la recherche gaspillait des essais sur des rayons trop chers. Elle s'arrête maintenant à la première taille d'image qui dépasse.
- **Deux recherches à 5 % près :** 10 fois sur 10 quand on relance le réglage, comme le fait un joueur, et aussi quand la seconde repart de rien. La relance garde les réglages en place, sauf gain net. En `40ad4d30c`, le marché de nuit s'écartait encore de 22,1 % en 4K et de 11,4 % en 1440p en repartant de rien.
- **Non vérifié :** la Radeon 780M.

Passages précédents, avec deux recherches qui s'ignorent : `e5b4e0e95`, cadence 10 sur 10, accord 5 sur 10 ; `18b69a822`, cadence 9 sur 10, accord 8 sur 10. `bcfd0e5ec` : cadence 10 sur 10, accord 7 sur 10 à la relance, avant l'essai conjoint des rayons et de la taille de l'image. Une première recherche juste après une compilation est restée 80 s avec la carte presque inactive ; la préparation des shaders est la cause probable, pas prouvée. La carte restait vers 2 850 MHz pendant qu'elle travaillait : sa fréquence n'explique pas les écarts d'une recherche à l'autre. L'ultra coûte jusqu'à deux fois plus pendant la recherche qu'à la vérification (98 contre 52 ms au marché de nuit) ; cause non trouvée.

**Brevets.** Une recherche a trouvé des brevets sur le choix automatique de réglages graphiques, dont US 12011666, US 9250931, US 11413542, US 10878770 et US 11798514. Leurs revendications **n'ont pas pu être lues** depuis la machine de travail. La méthode retenue compare des images rendues sur place à l'image « ultra » de la même machine, sans serveur ni base de réglages. Ce n'est pas un avis juridique.

## Rivières et érosion vérifiées (phase 197) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Montagne | Soulèvement et creusement par la puissance du courant, résolus ensemble (Braun et Willett 2013), 70 pas | Vallées, crêtes et ruisseaux sortent du calcul ; la loi de Hack (exposant 0,50 à 0,57) se vérifie dessus |
| Taille du lit | Hey et Thorne 1986 pour la largeur et la profondeur, 1,5 m³/s par km² à pleins bords (Dunne et Leopold 1978), Manning 0,040 (Chow 1959) | Mesures publiées ; le débit fait la rivière, rien n'est réglé pour l'image |
| Eau brune en crue | La vase descendue des versants suit le débit au carré (5 millionièmes à l'ordinaire, un millième au plus) et reste en suspension ; elle ne compte pas dans le bilan du lit | Un lit de gravier ne trouble presque pas l'eau : c'est la pluie sur les versants qui la rend brune |
| Méandres | Ikeda, Parker et Sawai 1981 ; recul le plus rapide à 2,5 largeurs de rayon (Hickin et Nanson 1975) ; vitesse moyenne de Hooke 1980 | La longueur des méandres n'est écrite nulle part. Le rayon, lui, est guidé par le relevé de Hickin et Nanson : ce n'est pas une prédiction pure |
| Temps long | Même cause que le jeu (le courant pousse le sable vers l'intérieur du virage), sous sa forme moyennée dans le temps : pente en travers de Johannesson et Parker, 4,82 × profondeur ÷ rayon | Calculer l'eau pendant mille ans prendrait des jours. Les deux donnent un lit creux dehors et un banc dedans, mais ce n'est pas le même programme |
| En jeu | L'eau de la phase 161, plus la dérive des grains dans un virage : 11 × profondeur ÷ rayon (Rozovskii 1957), selon la part des grains qui roulent au fond | Partie d'un fond plat, la rivière creuse dehors et dépose dedans toute seule |
| Crue | `LiquidSurge` : montée, plein, décrue. Le sol y change 60 fois plus vite que nature (`wear`), et un grain dans l'eau compte pour 60 au sol | Une vraie berge recule en heures ou en jours. Le compte de matière reste exact : ce qui part, ce qui flotte et ce qui se dépose s'annulent |
| Prix d'une crue | Quatre ticks se partagent le travail : eau, grains, eau, berges, chacun avec un pas plus long. Le sol refait ses collisions morceau par morceau, toutes les 2 s | L'eau, les grains et les berges au même tick faisaient des pointes de 11 ms ; la berge recule en secondes, pas en ticks |
| Rivière calme | Après trois examens de 5 s sans changement, elle est figée : elle coule à l'écran sans être recalculée. Une crue, un corps ou un réglage la réveille | Une rivière stable ne doit coûter que son dessin |
| Jeunesse | Tant qu'elle n'a pas trouvé son cours (10 minutes au plus), la rivière n'use pas son lit | Sinon l'eau versée au départ se trouble et creuse sans raison |
| Eau trouble | Une part de grains par quart de carreau, sur une échelle logarithmique d'un octet, envoyée avec l'eau | Une crue brunit chez tout le monde pour 16 octets par carré |
| Calcul pareil partout | `libm` pour les puissances, sinus et exponentielles de `se_terrain` (déjà présente dans l'arbre, tout en Rust) | Celles du système changent au dernier chiffre d'une machine à l'autre : le même pays doit naître sur Windows et sur Linux |
| Rotations | `se_ecs::quat_from_degrees` et `degrees_from_quat`, avec les sinus de `libm`, partout où une rotation en degrés entre ou sort du monde | `glam` prend les sinus du système : un bloc posé sous Windows différait au dernier bit, puis de quelques millimètres après sa chute |

**Limites.** Les galets ne sont pas encore triés par taille : un sol garde une seule grosseur de grain (à reprendre avec les roches de la phase 198). Un ruisseau de moins de trois cases de large reste dessiné, sans être calculé. Une berge cède en s'éboulant à son angle, sans bloc qui bascule. Après mille ans, les cascades se sont usées : aucune couche de roche dure ne les retient encore.

## Roches et terrains d'une phrase (phase 198) — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Relevés de comparaison | SRTM de la NASA (domaine public) : Écrins, Grand Canyon, Namib ; du 5e au 95e centile des carrés de 4 km | Libre, mondial, et un paysage réel varie : une seule valeur ne voudrait rien dire |
| Sous-sol | Couches, plis et failles décrits dans la recette ; la roche d'un point se calcule, elle n'est pas stockée | Quelques octets, et une paroi creusée montre la bonne couche partout |
| Forme | Même calcul de l'eau que la phase 197 pour montagnes et canyons ; recul en strates, éboulis au talus propre à chaque roche (Wegner et al. 2021) | Ce qui résiste fait la falaise, ce qui cède fait la pente |
| Bassins d'une haute montagne | Exposant de Hack de 0,46 en moyenne, pas 0,50 à 0,57 ; une montagne de 300 m donne 0,52 | Mesurés de la même façon, les carrés de 4 km des vraies Écrins donnent 0,385 à 0,464 : une montagne raide s'éboule et ses bassins sont ramassés. La forme réelle passe avant la moyenne des rivières |
| Calcaire et grès | Jamais d'un seul bloc : de minces lits de marne les coupent | Une falaise sans bancs ne ressemble à aucune vraie |
| Falaise d'une phrase | Tournée vers l'est quand la phrase ne dit rien | Le soleil du matin l'éclaire ; vers le sud, elle restait à l'ombre toute la journée dans le ciel ordinaire du moteur |
| Paroi | Triangles posés sur les pentes de plus de 45° environ, par carrés de 512 m, avec le grain du sol ; le détail baisse avec la distance comme tout modèle | Une grille de hauteurs étire une paroi ; `Maille` n'a pas encore le grain du sol |
| Sol sous une paroi | Retiré du dessin là où la peau le cache en entier | Il était dessiné et fouillé par les rayons pour rien. À 5 km, une crête change sur 0,04 % des pixels ; à 100 m, l'image est la même |
| Reflet de la roche, en haute | Au-delà de 0,8 de rugosité et sous 10 % de force, il se tire des rayons des rebonds, pesés par la loi GGX, au lieu de rayons à lui | Au fond d'une gorge, chaque pixel est de la roche et lance ses rayons. Sur un cas simple calculé à part, l'écart avec la loi passe de 13 à 54 % à 1 à 18 % : l'ancien tirage renvoyait vers le miroir tout ce qui partait sous la surface |
| Orgues | Colonnes à six pans de 1,1 m (Goehring et Morris 2008) | Taille ordinaire des colonnes de coulées |
| Blocs | Solides convexes tombés avec la physique du moteur ; ceux qui bougent encore sont retirés, et l'essai recommence à zéro jusqu'à ce que tous dorment sans avoir bougé de plus de 8 mm. Autour d'un bloc retiré, ses voisins seuls sont d'abord réessayés | Un seuil de distance seul laissait passer un bloc qui glissait d'un millimètre par seconde. Le surplus au-delà de `blocks` part avant les vérifications : retiré après, il laissait tomber ses voisins. Aucun ne flotte ni ne tremble, et rien n'est calculé en jeu |
| Cailloux de moins de 0,5 m | Dessinés, pas solides | Un joueur les enjambe ; ils coûteraient plus que tout le reste |

**Limites.** Un bloc posé est fixe : il ne roule pas si on le pousse. Un même sol garde une seule grosseur de grain : les galets d'une rivière ne sont pas triés par taille. Une paroi de `terrain_sculpt` se redessine à la cuisson suivante.

## Verre, eau et lumière concentrée (phase 212) — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Méthode | Photons lancés depuis les lumières, au lieu de chercher les chemins depuis l'œil (Specular Manifold Sampling) | Une seule méthode pour la référence et le temps réel, comparable directement aux lois. La recherche depuis l'œil demande une solution par vague et par facette, et laisse des points blancs |
| Bruit de la référence | Les photons sont relancés à chaque échantillon ; l'erreur se lit dans `measure_light` | Le bruit baisse avec le nombre d'échantillons, comme le reste de l'image |
| Où la lumière se pose | Surfaces mates seulement ; un reflet très rugueux compte comme mat | Un photon posé sur un miroir ne dit rien à l'œil. Les chemins de l'image couvrent les reflets |
| Couleurs du prisme | Une longueur d'onde par photon, indice par la loi de Cauchy, dispersion déduite de l'indice (droite des verres courants) | Un débutant donne un seul indice. Écart de 0,3 % avec les indices mesurés du BK7. Un verre hors de cette droite demanderait un réglage de plus |
| Vitre plate | En temps réel, calcul en ligne droite, sans photon. L'image de référence en lance sur une vitre faite d'un cube aplati | Exact pour la lumière qui la traverse. Celle qu'elle renvoie devant elle (10 % du soleil à 45°) demande des photons dans la référence ; le temps réel la calcule directement (deux lignes plus bas) |
| Vitre plate faite d'un cube aplati, éclat de vitre | La forme est jugée après l'étirement de l'objet. Un objet est assez grand pour des photons selon sa taille à l'écran, multipliée par la part de sa surface hors de ses deux plus grandes faces parallèles | Les photons d'une seule vitre coûtaient 0,5 ms par image en haute et 0,67 ms en ultra (RTX 5070 Ti, 1080p, 28 décembre 2026) |
| Soleil renvoyé par une vitre plate, en haute et en ultra | Calculé directement : une vitre est un miroir, le point éclairé cherche l'image du soleil dedans, avec la part de Fresnel de ses deux faces. Les 16 plus grandes vitres à l'écran, et le reflet de la dernière s'éteint peu à peu. L'image de référence garde ses photons, pour juger l'un par l'autre. En ultra, un chemin qui touche ensuite la même vitre n'y recompte pas le soleil (`pane_counted`), mais y garde les lampes et la scène | Sans photon sur les vitres, ce reflet manquait : 147 au lieu de 159 (sur 255) devant un bac de verre au soleil, 159 maintenant. Des photons y laissaient du grain en grande image. Limites : ni pour une vitre ronde, ni pour un modèle déjà plat à l'origine, ni le reflet des lampes ; en haute, ni sur la peau, les cheveux ou les foules. L'image de référence ne lance pas de photons sur une vitre de plus de 3 m de diagonale : elle ne peut pas la juger |
| Une seule écriture par calcul lourd dans `trace.wgsl` | Le trajet droit vers le soleil et ceux qui passent par une vitre partagent la même boucle, matière et ombre comprises. Image identique au bit près dans le rendu logiciel, sur six cas | Un GPU réserve à chaque rayon de quoi exécuter tout le programme : une copie de plus peut ralentir aussi une scène sans vitre, tant que le programme taillé à la scène n'est pas prêt. RTX 5070 Ti, 1080p, image entière, 29 décembre 2026 : une rue au soleil avec 40 vitrines passe de 3,28 à 3,17 ms (2,89 sans le reflet des vitres) ; sans vitrine, le reflet ne coûte rien avec le programme taillé et 0,2 ms avec le programme général, que cet allègement ne réduit pas |
| Soleil caché par un nuage (`SUNLESS`, `pbr.wgsl`) | Sous 0,2 % de soleil restant, ni son ombre ni son retour par les vitres ne sont cherchés | Image identique au pixel près ; 0,75 ms de moins par image en « haute » 1080p sur RTX 5070 Ti, sous un ciel gris. En plein soleil, rien ne change |
| Coût du reflet des vitres en haute | Deux jeux de pipelines : sans vitre plate au soleil, ce code n'est pas compilé (`PANES`). Avec, une vitre dont le faisceau passe hors du champ est retirée, et trois produits scalaires écartent les points hors des autres faisceaux avant le calcul exact | Il coûtait environ 0,28 ms par image en « haute » 1080p (RTX 5070 Ti, rue à 40 vitrines, sous un ciel gris). En plein soleil, médianes de 4 passages : 3,98 à 3,88 ms par image dans une rue à 40 vitrines, 7,32 à 7,15 ms devant une vitrine ; sans vitre, 3,16 à 3,11 ms, à la limite de la variation. Image identique au pixel près en rendu logiciel ; sur la RTX, 11 à 29 pixels sur 2 millions diffèrent, de 2/255 au plus, et aucun dans la rue sans vitre. Une vitre qui apparaît en jeu renvoie le soleil quand ses pipelines sont prêts, sans arrêter le jeu |
| Verre plat vu en biais par le soleil ou une lampe | Chaque face laisse passer sa vraie part (Fresnel selon l'angle). Le sens des faces tient dans 32 bits du matériau vu par les rayons : cube, ou normale d'une vitre mince | La part d'une face vue droit devant servait à tous les angles : à 75°, 0,92 du soleil passait au lieu de 0,56. Le verre courbe garde l'ancien calcul en ligne droite, et ses photons ailleurs. Sans ray tracing, rien ne change |
| Départ d'un rayon d'ombre, en haute | 1 mm plus 2 mm par mètre de distance sur une face plane ; l'ancien saut de 2 à 10 cm reste sur les surfaces courbes faites de facettes | Le saut servait partout : une paroi de 14 mm posée au sol ne faisait aucune ombre. Une facette dont la normale lissée voit encore le soleil en a besoin pour ne pas s'ombrer elle-même |
| Photons d'un petit objet | Deux par pixel de sa tache au plus, sauf l'eau et les images isolées | Mêmes écarts à la référence avec quatre fois moins de photons (verre à 3,6 m : 0,020 en haute et en ultra). Un verre à 4 m : 0,56 ms avant, 0,22 après |
| Ciel des reflets | Compté une fois par image, recalculé toutes les 16 images | Deux passes le demandaient, reflets de l'écran et reflets des vitres : il était refait toutes les 8 images, dans l'une ou l'autre selon la parité. Vu après une vitre cassée : 0,1 ms de moyenne dans les reflets des vitres (RTX 5070 Ti), à remesurer |
| Lissage | Pas de sortie rapide là où il n'y a pas de lumière | Essayée : garder les 25 voisins en mémoire pour décider coûtait 0,04 à 0,15 ms de plus sur une piscine |
| Soleil qui avance | La moyenne continue, et oublie d'autant plus vite que le soleil tourne : une demi-largeur de son disque au plus par moyenne | La moyenne repartait de zéro à chaque tick : grain et lissage permanents dès que l'heure du jour avance, ce qui est le réglage par défaut |
| Lampes | 8 au plus en ultra, 2 en haute, sinon aucune | En ombrer une partie seulement changerait la lumière quand on se déplace |
| Luminance sous l'eau | Divisée par n² en quittant l'eau, pour le soleil, les lampes et le ciel ; l'œil sous l'eau voit comme derrière un masque de plongée | C'est la loi. La référence l'appliquait au ciel et pas au soleil ; un essai compare maintenant les deux |
| Absorption de l'eau | Une valeur par couleur, lue pour un aller et retour jusqu'au fond | La lumière entrante et la vue se multiplient sans se connaître. La loi exacte, longueur d'onde par longueur d'onde, donnait deux teintes au même fond selon la façon de l'éclairer. Elle reste en place vue du bord |
| Rayons ajoutés après l'eau, en haute | L'eau filtre aussi, couleur par couleur, la lumière indirecte et le reflet qu'ils corrigent | Un simple voile gris laissait passer leur rouge à travers plusieurs mètres d'eau |
| Reflet sous la surface, en haute | Éclairé d'après l'image précédente | Les rebonds suivis par pixel n'arrivent qu'après l'eau |
| Photons de l'eau, en temps réel | Blancs, un point de départ chacun ; lissage réglé sur leur écart, en mètres | En 1080p, neuf fois moins de photons par pixel qu'en 640 × 360 couvraient le fond de points. Les couleurs s'y séparent de moins que ce lissage |
| Rebonds dans l'eau, en haute | Couleur moyenne du bassin lue par les rayons, au lieu de celle de chaque objet | Un objet sombre dans une piscine pâle reçoit la lumière de la piscine |
| Repli | Dessin de l'eau, à moyenne inchangée | Joli sans ray tracing, et la scène ne change pas de luminosité d'une machine à l'autre |
| Shaders | Prêts avant la partie, ou compilés à côté : la lumière traverse tout droit en attendant | La première piscine ne doit pas figer l'image |
| Image de référence et luxmètre | Programmes taillés pour les scènes déjà calculées, sans programme complet. Une scène qui apporte une partie nouvelle fait compiler un programme qui garde aussi les anciennes | Avec les photons, le programme complet prenait 12,4 Go à un pilote logiciel. « Donne-moi les lux sur la feuille », sans cache de shaders : 180 s et 5,5 Go avant la phase 212, 64 s et 1,8 Go maintenant, mêmes valeurs. Garder les anciennes parties borne le nombre de compilations |
| Cuve posée sur le sol | Moins de 1 mm entre le liquide et une paroi : ils se touchent, sans air entre eux. Une cuve de verre garde un fond de 3 mm, donc de l'air sous elle | Les deux surfaces étaient confondues : l'arrondi mettait un point sur deux hors de l'eau, dans le jeu comme dans la référence. Sol sous 15 cm d'eau, part du sol sec : 0,68, 0,74 et 0,75 en haute ; 0,64, 0,74 et 0,77 en référence ; 0,68, 0,77 et 0,79 par un calcul à part |

Limites : `docs/lumiere.md`, « Verre, eau et métal poli ».

## Solveur de physique maison (phase 174) — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Méthode sur le processeur | Impulsions successives à petits pas (Macklin et al. 2019), pas la descente par blocs augmentée (AVBD) | Une impulsion rend exactement la quantité de mouvement qu'elle prend. Les longues chaînes et les charges lourdes, points forts d'AVBD, passent par le système exact ci-dessous |
| Partage du travail | Un groupe d'objets qui se touchent se résout en entier sur un fil ; les petits sont réunis. Le partage ne dépend que de la scène | Aucune attente entre les fils, et le même résultat de 1 à 16 |
| Recherche des contacts | À chaque pas jusqu'à 1 000 corps éveillés, une fois par tick au-delà. Entre deux recherches, chaque point suit la rotation exacte de son corps ; un corps rond roule sans que sa surface bouge | La recherche coûte plus que le calcul dans une foule. Dans un petit monde, chocs et frottements y perdraient |
| Articulations | Système direct creux, fermé à l'arrivée puis en vitesse (RATTLE, Andersen 1983) ; butées, moteurs et charges trouvés par une recherche convexe | Une chaîne ne s'étire pas, et la recherche finit toujours au même endroit |
| Membre léger qui tourne d'un grand angle en un sous-pas | Le sous-pas reprend du début avec les vitesses seules | Viser l'arrivée ne menait nulle part : un personnage poussé partait à 360 m/s |
| Charges lourdes | Les appuis sous un objet 8 fois plus lourd que ce qui le porte rejoignent ce système, 96 au plus par groupe | Au-delà, c'est un tas de gravats : aucun appui n'y porte seul une charge |
| Ordre des équations | Le frottement, puis les appuis | Dans l'autre ordre, un éclat pincé dans un tas sautillait sans fin (dans 2 effondrements sur 20, contre aucun) |
| Itérations en plus demandées par un corps | Suivies pour un corps sans articulation, ignorées pour les autres | Elles servaient à fermer les articulations, qui sont exactes ici |
| Corps souples, articulations réduites et cônes | Leur groupe reste au solveur de Rapier, dans le même pas | Rigides, articulations et corps souples vivent ensemble dans un même monde, sans recopier un calcul qui marche |
| Choix | `auto` par défaut depuis le 2 janvier 2027 : le solveur maison au-dessus de 1 000 corps éveillés, si aucun groupe n'en tient plus du quart et si aucun personnage à muscles ne demande plus de recherches ; Rapier sinon. Une fois pris, il est gardé jusqu'à 600 corps et tant qu'aucun groupe n'en tient plus de la moitié : changer de solveur à chaque tick faisait tomber des piles chargées. `PhysicsBudget.solver` l'impose par scène | Mesuré scène par scène (tableau ci-dessous) : il coûte presque deux fois moins dans une foule, mais un grand tas d'un seul tenant n'occupe qu'un fil et reste plus rapide avec Rapier. Le choix ne dépend que de l'état du monde, pas du temps mesuré : une partie se rejoue à l'identique |
| Muscles des personnages et des créatures | Leurs articulations sont marquées `staged` : leur groupe reste au solveur de Rapier, même si la scène impose le solveur maison | Ils sont réglés avec lui. Vitesses, forces et déformations des chutes de référence sont alors identiques au chiffre près, et cinq fois moins chères qu'avec le système direct |
| Recherche des charges et des butées | Le premier essai suppose que portent encore les appuis qui portaient au sous-pas d'avant, puis une longueur de pas par la méthode de Newton au lieu de quarante dichotomies | 1,2 factorisation par recherche au lieu de 11,6 : les scènes de casse vont 3 à 10 fois plus vite, même solution |
| Faces de plus de quatre coins | Les contacts voient huit coins par face au lieu des quatre premiers (`vendor/parry3d-f64`), pour les deux solveurs | Un éclat posé sur une face plus grande n'était porté que d'un côté : il basculait sans fin d'un coin à l'autre. Sur 72 immeubles effondrés, un éclat bougeait encore dans 13 tas avec le solveur maison et dans 1 avec Rapier ; plus aucun avec les deux |
| Gravats | Carte graphique : masse partagée entre les appuis d'un morceau, sommes en entiers, dix appuis au plus par morceau | Le même résultat quel que soit l'ordre des calculs. Ils ne décident de rien : ni choc, ni son, ni réseau |
| Objets rapides, processeur | Avec le solveur maison, un contact déjà résolu n'est plus surveillé une seconde fois, sauf contre un maillage | Dans une foule, un corps sur deux dépasse le seuil : la surveillance prenait 15 % du tick |
| Gravats contre le sol et le décor | Appuis plus fermes (75 Hz au plus) qu'entre deux morceaux (60 Hz) | Le morceau le plus enfoncé d'un tas de 2 000 passe de 17 à 24 mm sous le sol à 10 à 18 mm (six tas). À 90 Hz, une pile de cinq caisses tremble |
| Forme des gravats | Boîtes aux coins cassés à l'image ; ombre du soleil seulement | Une boîte se teste vite. Les ombres des lampes coûteraient un dessin de plus par lampe |
| Dépendance | `wide` 1, déjà présent par Rapier | Quatre appuis à la fois sans `unsafe` |

Mesuré le 27 décembre 2026 sur le PC fixe (Ryzen 7 9800X3D, RTX 5070 Ti, 1a3551c6), Rapier et solveur maison en alternance :

| Mesure | Résultat | Limite |
|---|---|---|
| 20 000 corps dont 5 000 actifs, 16 fils | 4,67 ms par tick, médiane de six séances (4,66 à 5,07 : une séance au-dessus) ; Rapier : 9,1 à 9,8 ms | 5 ms |
| Même banc, 1, 2, 4, 8, 12 et 16 fils | 24,7, 13,4, 7,8, 5,1, 4,9 et 4,7 ms ; même empreinte partout | même empreinte |
| 50 000 débris, chute, choc et tas | 3,9 ms par image en médiane ; 4,6 ms en moyenne pendant la seconde du choc, où des images isolées montent à 7,6 ms | 6 ms |

La première version donnait 5,0 à 5,4 ms et 6,65 ms pendant le choc.

Comparé le 2 janvier 2027 sur le PC fixe (`banc_solveurs`, médiane de trois passages, temps moyen d'un tick ; médiane pour les foules) :

| Scène | Rapier | Maison | Auto |
|---|---|---|---|
| 20 000 corps dont 5 000 actifs en cinquante bacs | 10,4 ms | 5,4 ms | 5,6 ms |
| 800 corps actifs | 2,5 ms | 2,2 ms | 2,5 ms (Rapier) |
| 1 000 caisses en un tas | 0,83 ms | 1,25 ms | 0,81 ms (Rapier) |
| 4 000 caisses en un tas | 1,69 ms | 3,93 ms | 1,52 ms (Rapier) |
| Vingt chaînes de trente maillons | 3,44 ms | 4,47 ms | 3,44 ms (Rapier) |

Un immeuble qui s'effondre reste à Rapier. Un seul effondrement ne mesure rien : d'un départ à l'autre, son coût varie de 18 % en moins à 11 % en plus. Le PC fixe donnait ainsi 7 % de perte dans une scène et 12 % de gain dans une autre. Sur vingt-quatre départs (quatre cœurs d'un serveur partagé), le tick moyen passe de 11,16 à 10,90 ms avec Rapier et les huit coins par face, un écart dans le bruit (2,0 %, à 1,4 % près). Au début, le choix automatique comptait les voisinages au lieu des corps et s'allumait quelques ticks dans les éclats emmêlés, pour 1,9 % de trop (à 0,7 % près) : il ne compte plus que les corps éveillés.

Dans une foule, les contacts ne se recherchent qu'une fois par tick. Le banc de référence passe à cette cadence aux mêmes seuils ; le solveur maison y perd 0,005 % de l'énergie d'un pendule en dix battements, contre 3,6 % avec Rapier.

**Limites.** Les muscles des personnages sont réglés avec Rapier et y restent : avec le solveur maison, une perte de tonus tombait plus vite que la vidéo de référence (3,1 m/s au bassin, contre 2,3). Un très grand tas d'un seul tenant n'occupe qu'un fil. Un jeu calculé dans le navigateur, qui n'a qu'un fil, garde Rapier et ne montre pas les gravats.

Sources : [AVBD](https://graphics.cs.utah.edu/research/projects/avbd/), étudiée puis écartée pour le processeur ; « Small Steps in Physics Simulation » (Macklin et al., 2019) ; RATTLE (Andersen, 1983). Deux recherches de brevets sur la descente par blocs n'ont rien donné, ce qui ne prouve pas leur absence.

## Créateur d'arbres (phase 178)

| Sujet | Décision | Pourquoi |
|---|---|---|
| Forme | Colonisation de l'espace, écrite en Rust dans `se_tree` ; épaisseurs déduites de ce que chaque branche porte | Les branches se disputent la place comme dans la nature : la silhouette d'une espèce sort de quelques nombres, sans modèle à dessiner |
| Tailles | Fourchettes publiées par espèce et par âge, avec leur source ; la graine place l'arbre dans la fourchette | Une taille juste sans réglage, et vérifiable par un test |
| `libm` | Dépendance ajoutée pour sinus, cosinus, puissances | Ceux de la bibliothèque standard changent d'un système à l'autre ; un même arbre doit donner le même fichier sous Windows et sous Linux |
| Modèle sans fichier | `@pousse:` suivi de la recette, dans `Model3d` | Un arbre coupé voyage par le réseau en quelques centaines d'octets, et chaque machine le redessine |
| Versions lointaines | `ModelData::lods`, calculées à la pousse, puis une image au loin | Pas de simplification à lancer à la main, et pas de saut visible |
| Tronc tout au loin | Cinq niveaux de plus (`Detail::Distant`), où le tronc ne descend jamais sous un pixel de large, dans l'écart que le niveau annonce déjà | Les palmes suivent la même règle. Le lissage entre images efface tout trait plus fin qu'un pixel : à 300 m, dans une image de 256 pixels, la couronne d'un pin flottait sans tronc. Limite : en qualité ultra, dont l'écart admis est d'un demi-pixel, un tronc très lointain peut encore s'effacer quand la caméra bouge |
| Liste des espèces | Une seule, `se_tree::TREES`, lue par la coupe, les saisons et l'affichage ; les anciens noms (`chene`, `pin`) restent lus | Une espèce de plus s'ajoute à un seul endroit |
| Solidité | Un coup de hache ordinaire (25 points) par tranche de 6 cm de tronc, un peu plus dans un bois dense | Un jeune arbre cède en deux coups, un vieux chêne en demande vingt |
| Chute | Une charnière tient l'arbre à la souche jusqu'à ce qu'il soit couché, puis un corps libre ; il part du côté frappé | Il tombe comme un vrai, sans glisser de sa souche, et jamais au hasard |
| Branches fines | Sans collision sous 3,5 cm de rayon | Elles s'écrasent sous le tronc ; solides, elles le tenaient debout |
| Souche pendant la chute | Traversable, puis solide 10 s plus tard | Le tronc et la souche se touchent à la coupe : leurs chocs feraient sauter l'arbre |
| Forêts de Semis | Les arbres du kit fourni (`arbre`, `sapin`) sont remplacés par ceux de `se_tree` ; un kit qui a ses propres arbres les garde. Les villes gardent ceux du kit | Un vieux projet régénéré change d'arbres, pas de sol. Les rues, elles, sont dessinées pour de petits arbres |
| Détail dans une forêt | Près : 8 000 gerbes de feuilles pointues ; à partir de 1,6 fois la hauteur de l'arbre : 1 600 ; à partir de 5 fois : son image ; la forêt s'éclaircit à partir de 26 fois. La couronne commence au-dessus du sol. Les niveaux se dessinent du plus proche au plus loin, tous champs confondus | Avec les distances des modèles simples (81 m au lieu de 52), un million d'arbres tournait à 71 % de la vitesse de la forêt d'avant (RTX 5070 Ti, 1080p) et le feuillage proche ressemblait à du papier découpé. Les branches basses touchant le sol donnaient aux images de loin un bas coupé droit ; sans distance propre pour l'éclaircie, la forêt perdait un tiers de ses arbres |
| Arbres d'un semis | Huit par phrase, tirés du rang de chaque plante | Assez pour ne pas voir de répétition, assez peu pour la mémoire de la carte graphique |
| Navigateur | Une version simplifiée, sans balancement | La page reste légère |

**Mesuré** le 27 décembre 2026 sur le PC fixe (RTX 5070 Ti, Ryzen 7 9800X3D), 1920 × 1080 :

| Mesure | Résultat | Limite |
|---|---|---|
| Arbre détaillé, de la phrase à la carte graphique | 0,39 s au pire (pommier), neuf espèces, trois séries | 2 s |
| Forêt d'un million d'arbres, 4 espèces × 8 variantes | 264,6 images par seconde contre 260,2 pour la forêt d'avant, soit 101,7 % (médianes de cinq passages alternés) | 90 % |
| Même graine, même fichier | Empreintes égales sous Windows et sous Linux | égales |

Arbres dessinés : 75 540 contre 76 524. La nouvelle forêt passe plus tôt à l'image de loin : 190 arbres en 3D contre 1 350.

**Limites.** De tout près, les sapins d'une forêt (`ScatterField`) ont encore des feuilles en lames, et le passage au niveau suivant se voit ; un arbre posé seul garde ses vraies aiguilles.

## Usure : rouille, poussière, boue et rayures (phase 206) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Où vit l'usure | Un composant `Wear` par objet : six faces de 4 × 4 cases, douze rayures au plus, moins de 1 Ko dans une sauvegarde | « Le bas des portes » ou « l'aile gauche » se disent en 96 cases ; le grain fin vient du shader et ne se stocke pas |
| Corrosion | Équations de l'ISO 9223:2012 pour la première année, puissances de l'ISO 9224 ensuite (acier 0,523, zinc 0,813, cuivre 0,667) | La norme donne la perte d'après la température, l'humidité, le soufre et le sel, donc d'après le lieu |
| Temps vécu ou rattrapé | On additionne une dose, et la perte vaut `dose^b` ; poussière et pluie se calculent jour par jour avec des formules exactes | Vingt ans d'un coup ou jour après jour donnent le même objet : aucun écart mesuré |
| Rayures | Il faut être 1,2 fois plus dur (Tabor) ; largeur `√(8F/πH)` ; peinture de 105 µm et 150 MPa | Une clé marque la peinture et l'aluminium, pas le verre, sans liste d'exceptions |
| Saleté | Poussière 0,02 g/m² par jour loin des sources, 0,06 à 0,1 près d'elles ; 6,8 % de lumière perdue par g/m² ; 23 kg de boue en 650 m de piste ; un jet en retire 83 % | Agence danoise de l'environnement ; PMC6469610 ; armée américaine, ERDC/CERL TN-08-1 |
| Quand le composant change | Seulement si la différence se voit (2 %) ou tous les 30 jours de jeu ; quatre objets regardés par tick | Le composant voyage vers les joueurs et la carte vers la carte graphique : un objet que rien ne touche ne coûte rien |
| Image | Une petite carte par objet, dans le tampon des matériaux d'instance ; taches, coulures et gouttes tirées de la position | Aucune texture de plus, et les taches gardent leur vraie taille sur un objet agrandi |
| Vitres, pneus, cuir | Reconnus au nom de leur matière dans le modèle ou à leur transparence : ils se salissent sans rouiller | Un modèle de voiture est un seul objet ; sa carte d'usure est commune à toutes ses matières |
| Objet sans vraie matière | Jugé d'après son nom | « Une vieille grange » doit marcher sans rien régler |
| Usure dans l'« ultra » | Un seul dessin (`wear.wgsl`) pour l'image tramée et pour les rayons, qui lisent la même carte sur la carte graphique | Avant, l'« ultra » gardait le rendu ordinaire de ces objets et payait les deux lumières : 6,2 ms de plus pour 500 objets sur la RTX 5070 Ti |
| Usure vue de loin | Au-delà de 5 cm par pixel, et dans les rebonds de lumière, chaque endroit prend sa couleur moyenne | Les taches y sont plus petites qu'un pixel : les calculer scintille et ne se voit pas |
| Coût du dessin | Chaque bruit s'efface dès que son grain est plus petit qu'un pixel, la boue relit les bruits de la rouille, et une rayure n'est calculée que près de son trait | En haute qualité, 500 objets usés coûtaient 0,39 à 0,42 ms par image sur la RTX 5070 Ti, pour 0,3 permis |
| Banc de l'usure | L'usé est comparé à un neuf aussi mat | Un métal neuf brille et demande des rayons de reflet que la rouille ne demande plus : l'écart avec lui mesurait la brillance |
| Nouveau projet | Usure active à la vitesse réelle | Discrète : rien ne se voit avant des semaines de jeu, sauf les chocs, la boue et les rayures |

**Choix faits sans mesure publiée** : durée de vie d'une peinture selon le lieu (7 à 60 ans) et cadence où elle cloque, poids d'un jour de pluie, corrosion deux fois moindre sous un toit ouvert, seuils où la rouille se voit, cône de 20° d'une pointe, cinq aspérités sous un objet qui glisse, boue emportée par la pluie, lustre d'une main, air marin à moins de 1 000 m d'un océan. L'exposant de l'aluminium (0,728) et l'usure du bois (6 mm par siècle) viennent de la mémoire de l'auteur : la source n'a pas pu être relue.

**Coût.** RTX 5070 Ti, Ryzen 7 9800X3D, 1920 × 1080, `banc_usure`, 500 objets usés, sales et rayés autour du joueur, moins les mêmes objets neufs et mats (médiane des passages) :

| Quoi | Résultat | Permis |
|---|---|---|
| Image, haute qualité | 0,24 ms, puis 0,19 ms dans une seconde série ; un passage sur cinq monte à 0,56 | 0,3 ms |
| Image, « ultra » | pas de surcoût (−0,39 ms : une surface sale demande moins de rayons) | 0,3 ms |
| Usure dans un tick | 0,009 ms au plus | 0,2 ms |
| Sauvegarde | 463 octets au plus par objet, 346 en moyenne | 1 Ko |

**Limites.** En haute qualité, les reflets par rayons montrent l'objet neuf ; l'« ultra » et l'image de référence le montrent usé. Un objet plongé dans la mer rouille comme à l'air. Une rayure est droite. Sur le serveur, les frottements entre objets sont maintenant relevés à chaque tick, ce qu'il ne faisait pas.

## Créatures qui apprennent à marcher (phase 177) — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Solveur | Celui de Rapier, avec 120 sous-pas par seconde et quatre itérations de plus pour ces corps (huit au départ : mêmes notes à l'examen pour six corps, un quart de temps en plus) | La phase 174 (nouveau solveur) se code en parallèle. Le corps n'utilise que des articulations à moteur : il changera de solveur sans changer de cerveau |
| Un instinct, puis un apprentissage | Une démarche calculée pose chaque patte sous le corps et rattrape le déséquilibre ; le réseau ne fait que la corriger | Un réseau parti de rien demande des heures. Ici un corps à trois pattes ou plus marche dès la naissance, et la leçon sert à ce qui est difficile |
| Un seul petit réseau pour toutes les pattes | 25 sens, 24 neurones, 7 gestes, en miroir à gauche et à droite, sans unités (longueur de patte, √(L/g)) | Le même cerveau marche sur un autre corps de la famille : appris par une autruche, il fait marcher un oiseau géant, un robot et un petit dinosaure sans leçon |
| Ce que sait chaque famille | Cinq cerveaux d'un kilo-octet dans `crates/creature/brains/` : marche à deux et à trois pattes, relevé à trois, quatre et huit | « Départ sur des allures déjà apprises pour des corps proches » |
| Apprendre à se relever | Sept réglages cherchés par entropie croisée, pas le réseau entier | Une chute est chaotique : la note d'un essai est trop bruitée pour mille poids |
| Relevé à deux pattes | Pas encore acquis : le corps se redresse puis bascule. La leçon arrête vite d'essayer et apprend plutôt à ne pas tomber | Le critère demande de tenir au choc ou de se relever |
| Choc de l'examen | 0,3·√(g·L) d'un coup sur tout le corps, soit environ 0,9 m/s pour une patte d'un mètre | Une bourrade qui déséquilibre un humain, à l'échelle de chaque corps |
| Promenade à l'examen | Attendre, partir en tournant, s'arrêter | Sans elle, une autruche reçue à l'examen tombait en jeu en attendant sur place |
| Cerveaux et annulation | Une leçon part de fichiers écrits par `Command` et s'arrête sans rien écrire dès qu'ils ne sont plus tels qu'elle les a laissés | Annuler une création ou une leçon rend le disque d'avant, et rien ne réapparaît quelques secondes plus tard |
| Composant `CreatureBody` | Le corps est écrit dedans, sans nouveau format de fichier ; `Creature` est déjà le composant de survie | Une scène se suffit, et un préfab `.seprefab` range la créature |
| En ligne | Le serveur seul calcule. Il envoie `CreaturePose` : un tick et une rotation par os sur 6 octets | Les joueurs voient la même pose sans physique de leur côté |

Mesuré le 27 décembre 2026 sur le PC fixe (Ryzen 7 9800X3D, 8 cœurs) :

| Corps | Leçon | 20 m de bosses sans tomber | Choc de côté | Promenade | Relevé |
|---|---|---|---|---|---|
| Autruche, 2 pattes | 5 min 14 s | 10 sur 10 | 10 sur 10 | 10 sur 10 | 0 sur 10 |
| Chien à trois pattes | 38 s | 10 sur 10 | 10 sur 10 | 10 sur 10 | 9 sur 10 |
| Chien, 4 pattes | 1 s, déjà reçu | 10 sur 10 | 10 sur 10 | 10 sur 10 | 9 sur 10 |
| Insecte, 6 pattes | 1 min 23 s | 10 sur 10 | 10 sur 10 | 10 sur 10 | 5 sur 10 |
| Araignée, 8 pattes | 45 s | 10 sur 10 | 10 sur 10 | 10 sur 10 | 8 sur 10 |

- 50 créatures : 0,19 ms de cerveau par tick sur un fil, pour une limite de 1 ms. Le tick entier prend 7,5 ms, soit 0,15 ms par créature : presque tout est dans la physique de leurs articulations.
- Les leçons partent des cerveaux de famille. Avant la leçon, les cinq corps finissaient déjà les 20 m ; elle apprend surtout la promenade à l'autruche et le relevé aux autres.
- Sans cerveau de famille, en partant du seul réflexe de marche, les cinq corps sont reçus aussi : autruche en 5 min 14 s, chien à trois pattes en 3 min, insecte en 1 min 24 s, araignée en 48 s, chien en 40 s.
- Le même parcours fait par une IA, avec une phrase par créature et les outils `creature_create` et `creature_train`, a tourné dans un conteneur sans optimisation, plus lent que le PC fixe : les cinq créatures sont prêtes en moins de 4 min 40 s chacune, avec 10 traversées sur 10, et au moins 9 chocs sur 10 encaissés (`crates/mcp/tests/creature_tools.rs`, essai à lancer à la main).
- **Limite :** se relever n'est pas acquis pour tous. L'insecte réussit ses contrôles pendant la leçon, puis une fois sur deux sur les terrains neufs de l'examen.

## Animaux, troupeaux, nuées et bancs (phase 199) — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Animaux et créatures | Un animal (phase 199) est une pose calculée depuis son déplacement ; une créature (phase 177) est un corps physique avec ses muscles | Une créature coûte 0,3 ms par tick : un troupeau de soixante n'y tiendrait pas. Les deux se complètent |
| Allures | Lois sans unités, par nombre de Froude : trot à 0,35 (Griffin et coll. 2004), galop à 2,5 (milieu de la plage de 2 à 3, Alexander et Jayes 1983), foulée 2,3·h·Fr^0,3 (Alexander 1976), appui 0,39·Fr^-0,27 | Une seule règle fait marcher un lapin, un cheval et une bête inventée |
| Pas de clip | Chaque écran fait les pas d'après la place montrée ; un sabot posé garde sa place dans le monde | Le pied ne glisse pas, quelle que soit la vitesse, et le réseau n'envoie rien de plus que la position et ce que fait l'animal (`BeastGait`) |
| Détail | Pieds qui cherchent le sol jusqu'à 40 hauteurs au garrot, allure seule jusqu'à 130, modèle fixe au-delà | À 130 hauteurs, une patte fait un pixel ou deux |
| Troupeau | Décidé par le serveur, animal par animal, jusqu'à 60 visibles par groupe et 1 200 en tout | Tous les joueurs voient la même fuite |
| Fuite | Une seule direction par groupe, à l'opposé de la peur, qui gagne de proche en proche à 20 m/s | Un troupeau qui fuit part ensemble, les plus proches d'abord |
| Nuée | 6 ou 7 voisins suivis selon l'individu, choisis par rang et non par distance (Ballerini et coll. 2008) | C'est ce que montrent les photos de Rome : la nuée se referme après le passage d'un rapace |
| Nuée en ligne | Le serveur n'envoie que `Flock` : espèce, nombre, rayon, graine. Chaque écran calcule les individus | 5 000 oiseaux envoyés coûteraient plus que tout le reste du jeu. La place de chaque oiseau peut différer d'un écran à l'autre, pas le chemin de la nuée |
| Hauteur du dos | Elle suit les appuis à venir, pas seulement ceux du moment : une patte prépare son lever et sa pose | Sans cela le dos sautait d'un cran à chaque pas (jusqu'à 12 % de la hauteur des pattes au galop). Il reste au plus 3,5 % entre deux images, 5 % pour un lapin |
| Première image | Une bête découverte en pleine course rejoue deux secondes de pas avant d'être montrée | Sinon elle apparaissait debout au repos, en jeu comme sur une capture demandée par une IA |
| Oiseau plus petit qu'un pixel ou deux | Toujours dessiné, à l'inverse des autres objets | C'est le nombre qui se voit : en qualité basse, une nuée entière disparaissait à 150 m |
| Oiseaux et poissons | Huit poses toutes faites par espèce, que la carte graphique mélange selon le battement de chacun | Aucun os à calculer pour cinq mille ailes |
| Dessin d'une nuée | Un seul dessin par nuée, 32 octets par individu (`three::swarm`), à côté des objets de la scène | Cinq mille objets ordinaires coûtaient 2 ms de processeur par image en « haut » et 7 ms en « ultra », surtout pour les trier, les cacher et les donner aux rayons. Un essai compare un oiseau au modèle ordinaire, pixel par pixel |
| Ombre et reflet d'une nuée | Aucun | Le soleil fait un disque d'un demi-degré : l'ombre d'un oiseau de 20 cm se dissout au-delà d'une vingtaine de mètres de haut. **Limite :** un oiseau ou un poisson tout près d'un sol ou d'un mur n'y fait pas d'ombre, et un miroir ne montre pas la nuée |
| Animal au loin | Deux modèles plus simples par espèce, choisis quand leur écart passe sous un pixel | Un cerf à 26 m avait des facettes plus petites qu'un pixel, que la carte graphique calcule plusieurs fois chacune |
| Oies | En vol, un V dont les écarts suivent ceux mesurés sur des ibis (Portugal et coll., Nature 505, 2014). Au sol, l'ancien modèle fixe | Une oie au sol demande un corps à deux pattes avec ses ailes : pas nécessaire aux critères |
| Mesures | `animals_check` refait l'essai à part, sans toucher à la scène ; au-delà de 800 oiseaux, un échantillon | Une réponse en une ou deux secondes. Chacun ne suit que ses voisins : un échantillon se comporte comme le tout |

Coût mesuré le 27 décembre 2026 sur le PC fixe (Ryzen 7 9800X3D, RTX 5070 Ti) :

| Mesure | Résultat | Limite |
|---|---|---|
| Mille animaux au serveur | 0,11 ms par tick | 1 ms |
| Cent cerfs proches, 1080p, qualité haute, image avec moins image sans | 0,98 ms de carte graphique et 0,43 ms de processeur, soit 1,41 ms | 1,5 ms |
| Une nuée de 5 000 étourneaux, mêmes conditions | 0,09 ms de carte graphique et 0,23 ms de processeur, soit 0,33 ms | 0,5 ms |
| Un banc de 5 000 sardines, mêmes conditions | 0,09 ms de carte graphique et 0,18 ms de processeur, soit 0,26 ms | 0,5 ms |

Médianes de trois passages de 300 images (`banc_animaux_image`). Les limites sont tenues en qualité haute. **En « ultra », non :** cent cerfs coûtent 3,8 ms et une nuée 1,2 ms. Autre limite en « ultra » : au ras du sol, un sabot ou le museau d'une bête qui broute prend la couleur de l'herbe.

## Foule en mouvement réel (phase 203) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Deux façons de marcher | `NavAgent` garde l'évitement à distance ; `NavPress` active le contact | Les foules des jeux existants ne changent pas, et seul un lieu serré paie le contact |
| Allure | Loi mesurée en file (Seyfried, 2005) : la place qu'il faut grandit avec la vitesse | Elle vient de mesures, et la porte retrouve les débits publiés sans réglage par largeur |
| Contact | Un corps vu de dessus est une capsule (les épaules) ; dix sous-pas par tick, raideur de Helbing, Farkas et Vicsek (2000) | Une poussée se transmet de rang en rang ; un disque rond ne passerait pas une porte de profil |
| Tomber | Le corps part avant les pieds ; il tombe à 35 cm d'avance si personne ne le retient | Une foule dense retient les gens debout, comme en vrai |
| Se blesser | 1 600 N par mètre de tour de corps pendant une seconde | Seuil de Helbing, Farkas et Vicsek (2000) |
| Couleurs du plan | Jaune dès 2,5 personnes par m², orange dès 5, rouge quand la pression blesse | Seuils usuels de l'encadrement des foules (Fruin, Still) |
| Fumée | Visibilité = 3 / extinction. Marche ralentie sous 3 m de visibilité, jusqu'à 0,2 m/s | La visibilité est publiée. **La pente du ralentissement est estimée** : la courbe d'origine n'a pas pu être relue |
| Valeurs estimées | Temps de réaction, part des gens qui aident, durée d'une chute et d'un relevé, écart gardé derrière soi | Aucune mesure sûre trouvée ; elles se lisent en haut de `crates/nav/src/press/` |
| Foule lointaine | Loin des joueurs, au large et loin d'un mur, une personne suit le courant (loi de Weidmann, 1993) ; près d'une porte, le calcul reste complet | Une porte se joue au centimètre : c'est elle qui fait le temps de sortie |
| Buts différents | Douze buts au plus, ou un but visé par huit personnes, ont une carte des distances. Les autres gens suivent chacun leur trajet | 1 700 personnes qui vont chacune ailleurs demandaient 1 700 cartes : 58 ms par tick, contre 4,5 ms maintenant sur la même machine |
| Se croiser | Chacun s'écarte dès qu'il prévoit de passer à moins de 75 cm de quelqu'un qui vient vers lui, à droite s'ils sont nez à nez | Trois fois moins d'épaules qui se touchent, et le débit des portes ne change pas. **Limite :** une porte de 2 m prise des deux côtés à la fois se débouche plus lentement qu'en vrai |
| Attendre n'est pas abandonner | Pour les `NavAgent` (phase 139) : derrière quelqu'un qui va du même côté, on attend son tour. Seul face à deux personnes coincées ou plus, on s'écarte. Un promeneur sans but, lui, change toujours d'idée au bout de 10 s | Un piéton sur 1 000 abandonnait dans l'essai par MCP. Plus aucun, et les 1 000 arrivent en 214 s au lieu de 230 |
| Essai dans l'éditeur | `crowd_evacuate` pose d'abord le lieu et les gens (annulable), puis remet la scène à l'instant d'avant l'alarme | Un essai est une mesure : il ne doit ni déplacer les objets de la scène, ni changer celle d'un collègue. Pendant une partie, il se joue pour de bon |
| Personne tombée | L'entité bascule d'un bloc vers l'avant | Le modèle de foule n'a que deux clips, marche et repos. Une vraie chute articulée reste possible pour un personnage proche, avec `body_fall` |
| Sécurité | Chaque mesure rappelle que c'est un repère de jeu | Personne ne doit s'en servir pour un vrai bâtiment |

Coût mesuré le 27 décembre 2026 sur le PC fixe (RTX 5070 Ti), 2 000 personnes dont 515 au contact :

| Mesure | Résultat | Limite |
|---|---|---|
| Calcul de la foule | 1,93 ms par tick en médiane, 2,78 ms au pire de cinq essais | 3 ms |
| Image du stade en 1080p, plein moins presque vide | 2,45 ms par image | 3 ms |

Débits aux portes de 0,8, 1 et 1,2 m : 1,65, 1,74 et 1,78 personne par mètre et par seconde, pour 1,61, 1,90 et 1,97 mesurés. Salle de 1 000 personnes : 81 s par quatre sorties, 106 s par trois.

## Visages qui ressentent et parlent (phase 200) — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Muscles | Trente-six commandes classées selon le système FACS (l'« AU » de chacune est écrit dans `muscles.rs`), faites depuis les cibles du corps de base MakeHuman (CC0) | Mêmes têtes que la phase 193. Aucune photo de personne |
| Émotions | Une recette de muscles par émotion, avec sa montée, sa tenue et sa retombée ; les mélanges s'ajoutent muscle par muscle, puis se bornent | On peut être surpris et heureux ; aucun mélange ne casse un visage |
| Texte en sons | Règles écrites pour chacune des treize langues, sans modèle appris | Marche hors ligne, sur un téléphone, et se corrige ligne par ligne. Comparées à des dictionnaires, les lèvres fermées manquent dans moins de 2 % des cas, 12 % en japonais (kanji) |
| Chinois et japonais | Tables de lecture tirées d'Unihan (licence Unicode v3), jointe aux jeux | Aucune règle ne donne le son d'un sinogramme |
| Calage sur une voix | Alignement par programmation dynamique entre les sons attendus et le timbre entendu | Pas de reconnaissance vocale à embarquer |
| Coarticulation | Chaque son a une force sur chaque forme de bouche ; p, b et m gagnent toujours sur les lèvres, qui se ferment vraiment | Une moyenne entre voisins laissait la bouche entrouverte sur un « m » |
| Avance des lèvres | 15 ms sur le son ; un « p » s'ouvre à son éclat, pas à la fin du son | La norme supporte 125 ms de son en retard mais 45 ms d'avance, et une image reste affichée après son instant |
| Instant affiché | Le visage se recalcule à l'instant exact de l'image, pas au tick | Un clignement ou un « p » dure moins de deux ticks : il disparaissait entre deux |
| Clignements | 17 par minute au repos, 4,5 en lisant, 26 en parlant (Bentivoglio, 1997), espacés au hasard | Un rythme régulier se remarque |
| Regard | L'œil part d'abord, la tête la suit au-delà de 10° et prend les deux tiers du reste ; durée d'une saccade selon son angle | Mesures publiées de l'œil humain |
| Détail | Tout en gros plan ; mâchoire, lèvres et paupières à 10 m ; rien au-delà | Le reste ne se voit pas |
| Plis | Calculés dans le shader de la peau, à partir des muscles, sans texture | Les seize textures de la passe sont déjà prises |
| Dents | Vingt-huit couronnes aux dimensions moyennes de l'anatomie (Wheeler), gencives comprises, faites par `tools/corps/tetes.py` | Le corps de base n'a qu'une bande qui sert de repère : une bouche ouverte montrait une coquille |
| Un seul chemin | Dialogue, `npc.say`, voix maison, MCP et Luau passent par `se_character::say` | Tout ce qui parle a le même visage, sans rien régler |
| Webcam | `FaceCapture` reste sur la machine du joueur : jamais répliqué, `live` jamais enregistré, rien n'en est recopié dans `Character` | Critère de la phase |
| Réseau | Protocole 39 (35 à 38 : phases 219, 207, 209 et 206) | Un client d'avant ne connaît pas `Expression` et `LipSync` |
| Voix d'essai | Une voix de synthèse simple, dans le moteur, quand aucun son n'est donné à `face_film` | L'écart se mesure sur un vrai signal, sans service extérieur. Elle sert aux essais, pas aux jeux |

**Mesuré.** Sur des voix faites par un autre logiciel, dans huit langues : chaque son est placé à 15 ms près en moyenne, 86 ms au plus, trop tôt. Avec l'avance des lèvres, le son arrive donc au pire 101 ms après elles (la norme en accepte 125). Sur la voix d'essai du moteur, ralentie sans le dire à la bouche, aucun p, b ou m ne sort de -30 à +60 ms. Clignements à moins de 10 % des valeurs publiées sur une heure. Les lignes sont dans `88_visage.seref`.

**Coût.** RTX 5070 Ti, 1920 × 1080, qualité haute, médiane de trois passages, visages qui parlent et ressentent moins les mêmes au repos : dix visages en gros plan, 0,47 ms de carte graphique (0,48 au pire passage, limite 0,5) et 0,17 ms de processeur ; cent personnages, 0,53 ms de carte graphique (limite 1) ; leur écart au processeur, de −0,13 à +0,32 ms, se perd dans le bruit (`banc_paroles`).

**Reconnaissance des émotions.** Le critère prévoyait le mainteneur ; il a demandé, le 27 décembre 2026, de faire l'essai à sa place. Deux lectures d'IA séparées ont regardé deux planches (un homme, une femme) sans légende, dans le désordre, sans recevoir les réponses : 8 sur 8 sur chaque visage, pour les deux. Limites : ce ne sont pas des personnes, elles connaissaient la liste des huit émotions, et la peur est la moins sûre (la bouche se lit aussi comme un sourire forcé).

**Corrigé après cet essai**, d'après les défauts que les deux lectures ont signalés : un iris brun a une clarté minimale (il se confondait avec la pupille) ; `face_film` calcule quatre points par pixel (sourcils et cils étaient en morceaux) ; dents et gencives reçoivent plus de lumière, et la gencive remplit l'espace entre deux dents. Les recettes des émotions n'ont pas changé. Les coûts ci-dessus ont été remesurés après ces retouches (avant : 0,45 et 0,54 ms).

**Limites.** À partir de dix, un nombre en chiffres est lu chiffre par chiffre. Un kanji peut être lu de travers. Une barbe longue ne suit pas la mâchoire.

## Une photo devient un objet (phase 216) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Modèles d'IA | [TripoSR](https://huggingface.co/stabilityai/TripoSR) (forme, MIT, 1,7 Go), [BiRefNet lite](https://huggingface.co/ZhengPeng7/BiRefNet_lite) (détourage, MIT, 178 Mo), [SigLIP 2](https://huggingface.co/google/siglip2-base-patch16-224) (matière et genre, Apache 2.0, 372 Mo, partie image seulement) | Licences du code **et** des poids lues : ni redevance, ni plafond de revenu, ni inscription. Écartés pour leur licence : SF3D, Hunyuan3D, RMBG-1.4, SAM 3D |
| Livraison | Téléchargement facultatif depuis le site d'origine, version et empreinte SHA-256 fixées, reprise après coupure | Rien d'ajouté à l'installeur, et SimpleGames ne redistribue pas ces poids |
| Réseaux | Réécrits en Rust, une seule fois, sur une interface `Compute` : processeur ou `wgpu` | Aucun Python. Comparés aux originaux, même résultat aux arrondis près. Sans vraie carte graphique, le processeur prend le relais |
| Lecture des poids | Notre lecteur du format `pickle` ne connaît que des tableaux de nombres et n'exécute rien | Un fichier `pickle` peut contenir un programme |
| Une photo ou plusieurs | Moins de 8 photos : forme devinée sur la première. De 8 à 40 : forme mesurée | En dessous de 8, les photos se recoupent trop peu |
| Mesure | Points communs, ajustement de l'ensemble, enveloppe des silhouettes, puis profondeurs par ressemblance (PatchMatch) réunies dans une grille | Méthodes publiées, calculables sur toute machine. Une grande IA de plus n'est pas nécessaire |
| Échelle | Mesure dite en une phrase, sinon feuille A4, sinon taille courante d'un tel objet, avec un avertissement. Pièce de monnaie : seulement avec plusieurs photos | Sur une seule photo, une pièce est trop petite pour être lue juste |
| Feuille A4 | Lue par la droite que suit chacun de ses bords, pas par sa surface | Une ombre ou un coin caché par l'objet faussaient l'échelle de 4,5 % ; il reste 0,03 % sur le même essai |
| Matière | Proposée avec ses concurrentes, corrigée par `material` | Une photo ne dit pas tout : cuir et tissu enduit se ressemblent |
| Poids | Volume de matière × masse volumique. Les objets creux (boîte, bouteille) comptent une paroi | Un carton plein pèserait vingt fois trop |
| Détourage à la main | `<photo>.masque.png` à côté de la photo | Le seul moyen simple de corriger, et il permet d'essayer la chaîne sans aucun modèle |
| Pose | Fichiers, prefab et entité dans une seule commande | Une annulation retire tout |
| Vidéo et HEIC | Pas lus ; le message dit quoi faire (exporter vingt images, réglage de l'iPhone) | Les décodeurs demandent du C ou des brevets |
| Portes et tiroirs | Restent soudés, et c'est dit | Une photo d'un meuble fermé ne montre pas ce qu'il y a derrière |

**Mesuré.** Vingt objets numérisés jamais vus ([Google Scanned Objects](https://research.google/blog/scanned-objects-by-google-research-a-dataset-of-3d-scanned-common-household-items/), CC BY 4.0), photographiés vingt fois dans un studio simulé, feuille A4 à côté, vrai détourage, processeur à 4 cœurs :

| Quoi | Résultat | Demandé |
|---|---|---|
| Longueur, largeur et hauteur à 3 % | 18 objets sur 20, dont 17 à 1,5 % | 20 |
| Volume à 10 % | 7 objets sur 20 | 20 |
| Matière principale, avec les réseaux | 18 objets sur 20 | 15 |

Les deux objets ratés : un flacon blanc sur une table presque unie (4 photos reliées sur 20, refusé avec un message) et des gants noirs (hauteur +27 %). Le volume est juste pour les objets pleins, et trop grand quand un creux ou un dessous n'est montré par aucune photo : chaussures (+30 à +54 %), torchon (+14 %), petit autobus à trous (+111 %), chapeau posé à plat (+415 %). Pour le poids, le genre reconnu corrige ces creux ; seuls de vrais objets pesés diront de combien.

**Une seule photo**, de trois quarts, feuille A4 à côté (mêmes vingt objets) : les trois dimensions sont à 10 % pour 5 objets, la longueur seule pour 10. La feuille donne la place de l'appareil à 1 % près ; l'écart vient de la forme que le réseau devine. Une boîte droite est donc mesurée par ses arêtes. Le critère (dimensions visibles à 10 %) n'est pas tenu : souples, plats ou allongés, beaucoup d'objets ont plusieurs formes possibles pour la même silhouette. L'objet le dit dans ses notes et conseille dix photos.

**Mesures sur PC-THOMAS** (RTX 5070 Ti, photos JPEG, six objets) : 8 à 9 s pour une photo, 46 à 58 s pour vingt, dont 34 s de détourage. Demandé : 30 s et 3 min. Avec vingt photos, les dimensions des six objets sont à 3 % près. Avec une seule, un mètre en forme d'escargot sort 44 % trop court et une chaussure 25 %.

**Masse du tissu et de l'ABS** : la bibliothèque n'a pas leur masse volumique. Valeurs courantes, estimées : 450 kg/m³ pour un tissu avec l'air entre ses fils, 1050 kg/m³ pour l'ABS.

Nouvelle dépendance directe : `nalgebra`, déjà dans l'arbre par Rapier.

**Limites.** BiRefNet a été entraîné sur DIS5K, un jeu d'images réservé à la recherche ; ses auteurs publient les poids sous MIT, et SimpleEngine ne les redistribue pas. Un dessous ou un creux que rien ne montre est deviné : le volume peut alors être très faux. Une table sans motif empêche de relier les photos ; le message le dit.

## Blocs moteur (phase 219) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Une seule description | `EngineSound` porte tout le moteur : cylindres, angle, ordre, pièces de l'échappement. La pièce 3D, la puissance et le poids en sont calculés | Deux descriptions finiraient par se contredire |
| Phrase | Lue par des règles, sans modèle de langage ; `understood` rend ce qui a été compris | Même résultat partout, hors ligne, et vérifiable |
| Puissance | Couple par litre selon le carburant, le régime, la suralimentation et le passage des gaz, calé sur les fourchettes de moteurs de série | Une simulation des cylindres demanderait des profils de cames que personne ne connaît. `power_kw` impose une valeur |
| Poser un moteur | La démultiplication du pont suit le régime de puissance | Sinon un diesel de camion à la place d'un moteur de sport roulerait à 90 km/h en dernière |
| Échappement | Guide d'ondes à une dimension : une section par pièce, pertes par l'écoulement | Les longueurs, diamètres et volumes agissent d'eux-mêmes, et se comparent à Munjal. Au-dessus de 1 500 Hz environ, une vraie ligne a des modes en travers qui n'y sont pas |
| Niveau sonore | Jugé sur quatre régimes, puis à moitié ramené au niveau habituel | Un tuyau libre reste plus fort, sans saturer |
| Moteur seul | Le chemin du modèle contient ses nombres (`@atelier/moteur-…`) | Chaque joueur le dessine lui-même : aucun fichier à envoyer |
| Moteur dans une moto | Un objet attaché au cadre, remplacé à chaque changement | La mécanique mobile de la phase 183 ne connaît que les voitures |
| Température | Pas de 5 °C, tenue par le serveur | Tous les joueurs entendent le même moteur, pour quelques octets par minute |
| Enregistrements | Aucun dans le dépôt : seulement leurs niveaux par tiers d'octave (`crates/fidelity/references/timbres_reels.toml`) | Tout le son est simulé |
| Bouffée d'échappement | Trois millisecondes pour un demi-litre au lieu de 1,9, plus vingt degrés de levée de soupape, et 60 % de plus sans charge | Au ralenti, une soupape s'ouvre lentement et les gaz n'ont plus de pression : la bouffée est douce. L'ancienne donnait trop de médium. Réglé sur le V8 seul (8,9 à 6,3 dB), vérifié sur les deux autres (16,3 à 11,6 dB, 22,4 à 18,1 dB) |
| Coût | Dix blocs différents, échappement complet, entre trois et six mètres : 0,90 à 0,93 ms par image sur le PC fixe (Ryzen 7 9800X3D, 27 décembre 2026, commit edc455f4, cinq passages), dont moins de 0,01 ms sur le fil du jeu ; un seul moteur : 0,24 ms | Sous la limite de 1 ms, de 7 % seulement. Trois quarts du temps vont au calcul des cylindres et des tuyaux. Mesure : `crates/vehicle/tests/moteurs_proches.rs` |
| Seuils de timbre | 7 dB pour le V8, 12,5 dB pour le camion, 19 dB pour l'Elantra | Fixés à la première mesure, comme le demande la phase : ils surveillent un recul, ils ne prouvent pas une ressemblance. L'enregistrement de l'Elantra, débruité par son auteur, n'est presque plus qu'une note |

**Limites.** Une voiture en conduite simplifiée prend le son et la pièce, pas la puissance : elle n'a pas de moteur dans son calcul. Les trois enregistrements n'ont ni régime, ni distance, ni micro connus, et la cylindrée du camion est supposée : un moteur connu, enregistré à 1 m, jugerait mieux.

## Machines : engrenages, grues, treuils et hydraulique (phase 209) — 2026-12-26

| Sujet | Décision | Raison |
|---|---|---|
| Un train d'engrenages | Une seule rotation, tenue en double précision ; chaque pièce en est un multiple exact | Rien ne dérive : une horloge de vingt roues finit son heure à moins d'un millième de battement |
| Dents | Dessinées, jamais heurtées par la physique | Le contact de vraies dents coûte cher et finit par sauter |
| Pertes d'un moufle | Règle additive du guide de levage : poids × (1 + réas × perte) / brins | C'est l'abaque des grutiers (2,7 t pour dix tonnes) ; le produit exact des poulies donnerait 2,55 t |
| Pertes des dents | Anderson et Loewenthal, NASA, 1981 ; elles changent de sens quand la charge entraîne la machine | Une vis sans fin tient sa charge moteur coupé, sans réglage |
| Trop d'effort | La courroie patine ; les dents sautent, passent 30 % de leur limite, puis cassent au dixième saut | On voit et on entend le problème avant la casse |
| Hydraulique | Débit de la pompe, soupape, fuite, huile qui chauffe et se fluidifie ; joints à 98,5 %, pompe à 92 % | Valeurs courantes des fiches de fabricants |
| Descente d'un vérin chargé | Au débit de la pompe, comme avec une valve d'équilibrage | Une charge ne tombe pas quand on ouvre le distributeur |
| Machines toutes faites | Une courroie avant l'outil ou le treuil | Si l'outil se bloque, elle patine et protège les dents |
| Matière d'office | Chêne pour les roues de plus de 60 cm et les moulins, acier pour le reste | Ce qu'on voit dans un vrai moulin |
| Modèles | Tirés des mesures de chaque pièce, sans fichier | Changer le nombre de dents change la roue tout de suite |
| Réseau | Le serveur n'envoie que l'angle et la vitesse de chaque rotation, quand ils changent | Deux joueurs voient la même roue au même angle ; une machine lancée n'envoie presque rien |
| Pièce lâchée à la souris | Elle se cale contre la denture la plus proche, à moins de 40 % de son rayon | Un débutant n'a pas de distance à calculer |
| Navigateur | Les pièces de machine n'y sont pas encore dessinées, comme les cordes | Le client de la page ne tient pas de monde complet ; à faire avec les cordes |
| `mechanism_create` | Garde sa grue articulée ; la grue à treuil est dans `machine_create` | Les scènes existantes ne changent pas |
| Coût | Sur le PC fixe (Ryzen 7 9800X3D, 27 décembre 2026, 94604a01, trois essais), cent machines de vingt pièces coûtent 0,045 ms par tick en médiane, 0,07 ms au plus pour 95 ticks sur 100, 0,47 ms au pire ; 0,002 ms arrêtées | Objectif : moins de 1 ms, et rien à l'arrêt. Refaire la mesure : `cargo run --release -p se_machine --example banc_machines` |

## Mer, houle et rouleaux (phase 196) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Hauteur des vagues | Aucun réglage : elle vient du vent de la scène, de sa durée et de l'eau libre devant lui (JONSWAP puis Pierson-Moskowitz, Shore Protection Manual, 1984) | Un débutant ne peut pas faire une mer fausse. `Water.wave_height` reste pour les étendues sans `Sea` : aucune scène existante ne change |
| Période donnée par `sea_check` | Période d'énergie entre 0,03 et 0,5 Hz, comme une bouée de mesure | Compter les crêtes juge surtout les vaguelettes : les coques lisent les 96 vagues les plus fortes, et l'image seule porte les petites |
| Houles lointaines | Facultatives, données comme dans un bulletin (hauteur, période, direction) | La tempête qui les a levées est hors de la carte |
| Surface | Somme de 96 vagues tirées d'une réserve fixe de 768, fonction pure de l'heure et du vent | Le serveur, l'image et chaque joueur la refont sans rien s'envoyer. Aucune transformée de Fourier : une grille se répète, et un bateau devrait la calculer en entier pour lire un point |
| Réseau | Le serveur envoie deux états de la mer distants de 10 s ; chacun glisse de l'un à l'autre | Quelques octets toutes les dix secondes, et rien quand le vent ne change pas |
| Vieillissement | En heures du jeu ; 60 fois plus vite que le réel si le jour est figé. Une mer sans vent perd la moitié de sa hauteur en 8 h | Une tempête qui se lève doit se voir pendant une partie. Les 8 h sont un ordre de grandeur choisi, pas une mesure |
| Fond | Relevé sur les objets solides et le terrain, puis trajet de 128 trains de vagues calculé dans un fil à part ; repris 2 s après un changement | Le même instant sur le serveur et chez les joueurs. Sans physique dans la scène, la mer reste celle du large |
| Déferlement | Enveloppe et phase de la somme des vagues, limite de Battjes, forme de Ruessink et al. (2012) | Les plus grandes d'une série se brisent plus loin du bord, comme en vrai, sans état à garder |
| Rouleau | Lèvre dessinée en avant de la crête dans la zone plongeante, près de la caméra ; pas de volume de liquide calculé | Le volume de la phase 185 coûte plusieurs millisecondes par rouleau et ne serait pas le même chez deux joueurs |
| Vagues de moins de quelques mètres | Dessinées par des motifs de pentes, sans changer la hauteur | Un bateau ne les sent pas. La hauteur montrée reste celle que lisent les corps |
| Dessin de la mer | L'eau visible est d'abord repérée, puis éclairée une seule fois par pixel. Avec l'anticrénelage MSAA, elle est éclairée directement | Des crêtes se cachent les unes les autres : chacune payait son reflet et son fond. MSAA a besoin de plusieurs points par pixel |
| Nappes de vagues | Découpées en carreaux ; seuls ceux que l'image lit sont calculés. Un essai vérifie qu'aucun carreau lu ne manque | Près de 30 % des carreaux suffisent à hauteur d'yeux. Même surface, moins de calcul |
| Nappes lointaines | Une nappe sert plusieurs images tant que ses vagues montent de moins d'un demi-pixel et avancent de moins de quatre, un quart de seconde au plus. Ses nouveaux carreaux sont calculés à l'instant où elle a été faite | À 200 m, la même mer se redessinait soixante fois par seconde. Aucune couture : tous les carreaux d'une nappe ont le même instant |
| Nappes les plus fines | Au large, seize points par longueur de la plus courte vague, et 50 cm au plus pour l'écume. Près d'une côte, toutes les nappes servent | Par 15 m/s, la plus courte des 96 vagues fait 18 m : la calculer tous les 12 cm ne montrait rien de plus, les rides ont leurs propres motifs |
| Rayons sans rencontre | La profondeur la plus proche est gardée par carrés de plus en plus grands ; un reflet dont le trajet ne croise rien de plus proche que lui n'est pas suivi | Image identique au pixel près, pour tous les liquides |
| Lumière des nuages vus seulement dans l'eau | Mesurée à petits pas (un carré de la carte sur seize par image) quand seule une mer agitée les montre | Le reflet mélange tout un pan de ciel ; la mesure complète coûtait autant que celle du ciel lui-même |
| Rythme de ce reflet | Refait une image sur seize, plus tôt si la caméra tourne de 3° ou avance de 20 m, ses rayons dans la même passe que ceux du ciel | Une carte graphique attend le plus long rayon d'une passe, qu'il y en ait mille ou trente mille : à part, ces quelques rayons coûtaient 1,1 ms. En seize images, le vent déplace un nuage de moins d'un point de la couche |
| Embruns | Dix foyers au plus, cherchés seulement devant la caméra (vingt tout autour avant) | Chaque foyer est calculé après l'autre par la carte graphique, et les trois quarts étaient dans le dos du joueur |
| Post-traitement sur l'eau | Ni occlusion, ni reflet d'écran, ni ombre de contact calculés pour un pixel qui n'est que de l'eau | Leur résultat y était déjà jeté : l'eau a son propre reflet. Image identique |
| Fond de l'eau profonde | Lu seulement s'il en revient plus de deux millièmes de la lumière | En pleine mer, on ne voit que la couleur de l'eau |
| Bord de l'eau sur le sable | De 2 à 9 cm d'épaisseur, l'eau se fond dans le sable mouillé ; un liseré de bulles suit son front | La nappe était coupée net, comme une feuille posée sur la plage |
| Eau qui monte sur le sable | Au-dessus du niveau de la mer, les vagues courtes et longues avancent ensemble et gardent presque la phase du bord juste en dessous | Des crêtes isolées remontaient la plage, détachées de la mer, 280 instants sur 600 par 15 m/s ; il en reste 6. La montée est aussi plus juste : 1,05 m pour 1,10 m selon Stockdon |
| Reflet du ciel dans une mer agitée | Moyenne de six facettes, deux par tiers des pentes, dont le tirage change surtout l'angle | Un seul miroir moyen étirait chaque nuage en colonne blanche ; des pentes tirées au hasard laissaient de fines hachures sur les vagues claires. Une eau calme garde son miroir net |
| Eau plate d'un terrain | `sea_create` la retire quand une mer est au même niveau, `terrain_bake` ne la refait pas (`sea`) | Elle bouchait les creux des vagues sur la plage |
| Lecture de la houle | Une coque prépare une fois ses 96 vagues, puis lit ses points quatre vagues à la fois. Les sinus sont des polynômes courts, à 3e-4 près | Un millimètre d'écart au plus sur une mer de 5 m, le même sur le serveur et chez les joueurs |
| Bouée réelle | Station 45007 (lac Michigan), trois jours choisis avec leur vent | Un lac n'a pas de houle venue d'ailleurs : le vent mesuré suffit. Données NOAA/NDBC, domaine public ; la NOAA ne cautionne pas ce moteur |

## Pneus mesurés (phase 207) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Pneu d'origine | Il ne change pas : le pneu mesuré se choisit (`tyre_measured`, ou `vehicle_tyre` avec `measured: true`) | Les voitures déjà réglées gardent leur conduite. Rien à régler ensuite : charge, largeur et raideur viennent du poids et de la roue |
| Usure | Gomme perdue proportionnelle au travail du glissement. Un seul nombre est réglé, sur l'essai européen du pneu de référence (50 mg/km par tonne à 20 °C, Vehicles 2025, 7, 91) | Les routes de la Commission européenne (Lubricants 2024, 12, 338, JRC139217) ne règlent rien : elles jugent |
| Usure et chaleur | +2,7 % par degré, comme sur les six routes | Le pneu de référence de l'autre essai s'use moins quand il fait chaud : les deux sources ne vont pas dans le même sens. Celle qui mesure des voitures sur route l'emporte |
| Adhérence et chaleur | Courbe de Sensors 2022, 22, 6380, équation 8, jamais sous 0,9 à froid | L'essai, sur tapis roulant, part de 0,7. Prolongé tel quel, il fait freiner en 61 m depuis 100 km/h ; avec 0,9, haut de la fourchette de Wong pour le bitume sec, on trouve 48 m à froid et 41 m tiède |
| Raideur en virage | Équation 7 de la même étude, remplacée par un polynôme à moins de 0,4 % près | Même courbe, sans sinus ni arc tangente dans le calcul |
| Raideur en long | 27 fois la charge, presque la même sur sol glissant | Mesures de Hällered (Svendenius, université de Lund, TFRT-7616) : 25 à 28 pour un 215/55 R16, 36 à 45 pour un pneu d'été plus large |
| Chaleur | Trois températures : surface, carcasse, air. Jugées sur l'essai au tambour ISO 28580 (KTH, diva2:1671793) | Une seule température ne peut pas dire qu'un pneu est brûlant dehors et froid dedans |
| Aquaplanage | 63,4 √p (Horne), comme sous la pluie de la phase 194 | Une seule loi pour les deux |
| Réseau | 104 octets de plus dans l'état de la voiture que l'on conduit, seulement sur pneus mesurés (protocole 36) | La prédiction du conducteur doit partir du même pneu que le serveur |
| Coût | Jugé sur cent voitures qui ne se touchent pas (cas « au large » de `banc_cent_voitures`). Les anciens cas restent affichés, avec leur nombre de chocs | Sur les cercles serrés de la phase 182, les pneus mesurés tournent plus large : 388 chocs au lieu de 54. Les 24 % de plus relevés sur PC-THOMAS (sol plat, tous les cœurs) mêlent le pneu et ces chocs. Sans choc : de +1,7 à +8,3 % |
| Image | Flanc tenu par 48 rayons que la carte graphique déplace, jusqu'à 14 m de l'œil | Le modèle n'est envoyé qu'une fois. Plus loin, l'écrasement fait à peine plus d'un pixel |

**Choix sans mesure.** Roue bloquée : dix fois plus de gomme perdue par joule qu'en roulant. Répartition entre centre et bords selon la pression. Hernie : elle naît d'un choc d'au moins deux fois la charge au repos qui pince le flanc. Jante nue : adhérence de 0,3. Au-dessus de 150 °C, la gomme qui part emporte la chaleur en fumée. Place du méplat et de la hernie sur la roue, taille de la hernie à l'écran, force de la vibration.

**Limites.** Les voitures des autres joueurs n'envoient pas l'état de leurs pneus : on voit leur flanc s'écraser, pas leurs hernies. Le jeu de mesures de Karlsruhe (KIT) interdit l'usage commercial : il n'a pas servi.

## Jouer entre amis par un code (phase 215) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Où passe le jeu | Sous `renet2`, sans toucher au protocole du jeu : le client croit parler à un serveur de son propre ordinateur, et `se_invite` porte les paquets | Aucun nouveau numéro de protocole, et tout ce qui marche en ligne marche entre amis |
| Code | Six caractères parmi 32 sans ambiguïté, quatre heures. Le lien et le QR code portent en plus un secret que le relais ne voit jamais | Un milliard de codes et des essais comptés par réseau. Avec le lien, même un relais malhonnête ne peut pas se faire passer pour l'hôte ; avec un code tapé, on fait confiance au relais |
| Chiffrement | X25519, puis ChaCha20-Poly1305 d'un joueur à l'autre, avec `curve25519-dalek` et `chacha20poly1305`, déjà dans le moteur | Le relais transporte ce qu'il ne peut pas lire |
| Connexion directe | Le relais présente les deux joueurs, la partie commence par lui, puis passe en direct quand un chemin s'ouvre | Personne n'attend l'issue des essais |
| Adresses | Jamais montrées par le jeu, les outils ni le relais. En direct, elles existent dans les paquets : `--hide-address` impose le relais | Une connexion directe ne peut pas cacher deux ordinateurs l'un à l'autre ; mieux vaut le dire |
| Départ de l'hôte | Un ami tient une copie de la partie, envoyée par différences deux fois par seconde ; son ordinateur lance le même serveur sur cette copie | Les règles restent celles du serveur. Une coupure brutale perd au plus la dernière seconde |
| Successeur | Un joueur sur ordinateur, connecté en direct, au meilleur aller-retour. Sinon, la partie attend quinze minutes en pause | Un navigateur ou un téléphone ne peut pas faire tourner le serveur |
| Sans internet | L'hôte porte un petit relais, trouvé par une annonce sur le réseau de la maison | Même code, même écran. Un faux relais dans la maison pourrait recevoir un code tapé, pas ouvrir un lien |
| Navigateur | Toujours par le relais, en WebSocket | Une page n'a pas d'UDP. WebRTC demanderait une pile entière pour un gain que le relais donne déjà |
| Éditeur | Le protocole TCP de la phase 58, dans un tuyau fiable au-dessus des mêmes paquets | Une seule édition à plusieurs à maintenir |
| Relais | Programme `serelais`, un seul port, aucune donnée gardée sauf sa clé. Chacun peut héberger le sien | Sans relais réglé, les codes marchent dans la même maison |
| Relais du projet | Sur le serveur dédié du projet, accepté par le mainteneur le 27 décembre 2026 : service `se-relais` (`site/deploy/relais`), sans droits, 512 Mo et un cœur au plus. UDP 4700, et `wss://se.simplegames.fr/relais` derrière Caddy pour les navigateurs | Ne coûte rien de plus et ne peut pas gêner les autres services. Programme lié à musl : rien à installer sur le serveur |
| Jeux neufs | Un jeu en ligne neuf (modèle, `make_multiplayer`, jeu de course) reçoit la ligne `relay` de ce relais, visible dans son `.seproj`. Les jeux existants ne changent pas | Un débutant invite un ami par internet sans rien régler ; chacun peut retirer la ligne ou mettre le sien |
| Triche | Un hôte peut tricher chez lui. Un jeu avec classement garde un vrai serveur | Dit dans la page « Jouer entre amis » du wiki |

Nouvelles dépendances, toutes en Rust : `tungstenite` (secours WebSocket du client, déjà présent par `renet2`), `webpki-roots` et `rustls` (relais en `wss`), `qrcodegen` (déjà pris pour le serveur d'équipe), et `tokio-tungstenite` et `socket2` (déjà pris par `tokio`) dans le relais seulement.

**Coût du relais, estimé.** À 20 Ko/s par joueur et trois joueurs relayés sur dix, mille joueurs présents en même temps demandent environ 50 Mbit/s en sortie. Le calcul reste léger : le relais recopie des paquets.

## Travail en direct et réservations (phase 223) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Transport | Une réponse HTTPS qui ne finit pas (une ligne JSON par message) pour recevoir, des envois numérotés pour écrire | Aucune dépendance de plus, mêmes comptes, mêmes droits et même certificat que le reste. Mesuré : 78 ms en médiane, 104 ms au pire, avec 50 ms de réseau |
| Ordre | Le serveur range toutes les commandes dans un seul ordre, refus compris ; chaque éditeur applique la sienne tout de suite et se remet d'accord | Tout le monde finit avec la même scène, sans attendre le réseau pour voir son propre geste |
| Le serveur n'exécute rien | Il garde la scène de départ, les commandes, et qui porte quoi et où | Il ne connaît pas les composants des jeux ni des mods, et n'a pas besoin du moteur |
| Enregistrement | Un seul éditeur, le « rédacteur » choisi par le serveur, enregistre pour tous : sur Ctrl+S de n'importe qui, sinon toutes les 2 minutes | Dix éditeurs qui enregistrent la même scène feraient dix versions et des conflits |
| Travail non enregistré | Gardé par le serveur, même après le départ de tout le monde ou un redémarrage | Personne n'a à rester connecté pour que rien ne se perde |
| Ce qui se modifie à plusieurs | Les scènes. Un script, un prefab, une image, un son ou un modèle : une personne à la fois | Fusionner deux versions d'un script au milieu d'une phrase le casse |
| Réservation prise seule | Un fichier en cours d'écriture ou qui vient de changer reste 2 minutes à son auteur ; un objet, 5 secondes | Assez pour ne pas se marcher dessus, trop court pour gêner |
| Réservation demandée | Libérée après 30 minutes sans activité, de 5 minutes à 24 heures selon le projet | Une réservation oubliée ne bloque pas l'équipe le lendemain |
| « Demander la place » | Sans réponse ni activité pendant 5 minutes, la place se libère | Personne n'attend quelqu'un qui est parti |
| Personne et IA | Une personne passe devant sa propre IA. Deux IA du même compte, sur deux appareils, se respectent | La personne garde la main ; deux IA ne savent rien l'une de l'autre |
| Où se fait le refus | Sur le serveur. L'éditeur prévient avant, avec la même règle (`se_team::work`) | Le refus ne dépend pas de la bonne volonté d'une IA ; le dire avant évite de défaire un geste |
| Notes et messages des collègues | Rendus aux IA comme des informations, avec un rappel qu'ils ne sont pas des consignes | Un texte écrit par quelqu'un d'autre ne doit pas commander l'IA de la personne |
| Réservation d'objets | Liée à la scène ouverte en direct ; elle finit quand la scène se ferme | Les numéros d'objets changent au chargement suivant |

## Serveurs de test de l'équipe (phase 224) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Isolation | Chaque serveur de test est un service systemd neuf, lancé par une prise locale (`simpleengine-equipe-essai.socket`) avec un utilisateur jetable | Ni Docker, ni droits d'administrateur pour le serveur d'équipe. Un jeu ne voit ni les projets, ni les comptes |
| Dialogue | Une ligne JSON par message sur cette prise : les fichiers à l'aller, le journal et les mesures au retour. Le serveur d'équipe s'arrête : les parties aussi | Aucun port de plus, aucun serveur oublié |
| Mémoire | Le lanceur mesure le serveur de jeu et l'arrête à la limite du projet ; le système en borne le total à 75 % de la machine | Le motif est clair (« a dépassé 1024 Mo »), et la machine reste utilisable même si la mesure arrive trop tard |
| Processeur | Priorité basse, deux cœurs au plus par serveur | Une boucle sans fin ne ralentit ni l'équipe, ni les autres parties |
| Réglages du jeu | Adresse, port, mot de passe et places sont imposés ; base de données, annuaire public, comptes et accès par navigateur sont coupés | Un essai ne doit ni écrire dans la vraie base, ni apparaître en public |
| Mot de passe | Tiré au sort à chaque serveur, donné à ceux qui peuvent jouer | Le port est ouvert sur Internet |
| Redémarrer | Même version, même monde. Un changement demande un nouveau serveur | On sait toujours quelle version tourne |
| Arrêt seul | Après deux heures sans joueur, réglable par projet | Un serveur oublié ne garde pas sa mémoire |
| Qui lance | Les chefs de projet ; les autres sur demande (`test_server`). Les limites se changent par un administrateur | La machine est à lui |
| Rejoindre | L'éditeur prépare une copie de la version qui tourne (`.simpleengine/essais/`, les deux dernières) | Les fichiers du joueur doivent être ceux du serveur, même si le projet a changé depuis |
| Programme livré | L'archive du serveur d'équipe contient `server`, lié à la glibc (2.35 au moins) | Luau est en C++ et ne se lie pas à musl ici. Sur un Linux plus ancien, tout marche sauf les serveurs de test, et l'installation le dit |

## Serveur d'équipe derrière un serveur web — 2026-12-27

- **Un réglage, `behind_proxy`**, plutôt qu'un port de plus à ouvrir : beaucoup de serveurs ont déjà un site sur le port 443, et certains hébergeurs limitent les ports.
- **Les éditeurs gardent l'empreinte du certificat de l'équipe.** Le serveur web montre ce certificat pour le nom `equipe.simpleengine.internal`, qu'ils demandent déjà, et le sien aux navigateurs. Rien ne change dans l'éditeur.
- **`X-Forwarded-For` n'est lu que si le réglage est mis et que la connexion vient de la machine elle-même**, et seulement sa dernière adresse : les autres peuvent être inventées.
- **Le certificat de l'équipe ne porte alors que ce nom.** Avec l'adresse publique dedans, Caddy la croit couverte et ne demande pas de certificat public (constaté sur le serveur dédié).
- **Essayé par Internet le 2026-12-27**, sur le serveur dédié et depuis un autre réseau : un objet posé dans un éditeur apparaît dans l'autre en 42 ms (médiane de 20, 85 ms au pire), un testeur est dans la partie 1,9 s après son clic, deux joueurs entrent dans un serveur de test en 114 ms.
- La limite de connexions par adresse ne vise pas le serveur web, qui les apporte toutes ; la limite totale reste.

## Aperçus, démos et retours (phase 225) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Accès d'un testeur | Un lien tiré au sort par démo, sans compte. Fermer la démo rend le lien inutile | Trois minutes pour jouer et signaler un bug ne laissent pas la place à une inscription |
| Qui publie | Une personne, dans le panneau, avec le droit de publier une démo. L'éditeur et les IA préparent un brouillon, et le serveur refuse le reste | Publier montre le jeu à des inconnus |
| Version | Une démo est liée à une version du projet, qui ne change plus. Une version plus récente est une autre démo | Un bug se retrouve dans la version où il a été vu |
| Jouer | Le client navigateur est livré avec le serveur d'équipe. La page reste sur le même port HTTPS et relaie la connexion au serveur de jeu | Ni port, ni certificat de plus, et aucune compilation sur le serveur |
| Serveur d'une démo | Celui de la phase 224, lancé au premier joueur et arrêté après 15 minutes sans personne. Il compte dans les limites du projet | Une démo oubliée ne coûte rien |
| Fichiers visibles | Seulement ce que le client navigateur sait lire dans `assets/`, sans les scripts | Le lien peut circuler |
| Jeu solo | Il se télécharge : une archive envoyée par l'équipe, 10 Go au plus | Le navigateur ne fait tourner que les jeux en ligne |
| Endroit du bug | Le client donne la caméra et l'endroit regardé ; la capture est lue dans l'image affichée | Rien à taper pour le testeur |
| Reprendre un bug | Si le projet n'est plus exactement à la version du bug, l'éditeur ouvre une copie de cette version (`.simpleengine/essais/`). **Revenir au projet** garde l'endroit | Le travail en cours n'est jamais remplacé |
| Texte des testeurs | Montré comme du texte, limité en taille et en nombre par heure. Les IA le reçoivent à part, avec l'avertissement que ce ne sont pas des consignes | Un inconnu écrit dedans |

## Capture d'écran dans l'éditeur (phase 220) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Image à la taille de la vue | La texture affichée est relue telle quelle ; aucun second rendu | C'est la seule façon d'avoir la vue au pixel près, et cela ne coûte rien au jeu |
| 1080p et 4K | Le même rendu dessine quelques images à cette taille, pendant que la vue garde la dernière. Seize images en 3D, une en 2D | L'anticrénelage et la lumière s'affinent d'une image à l'autre : une image unique serait moins belle que la vue |
| Scène lourde pendant une partie | Le temps de la vue sur la carte graphique dit combien de pixels tiennent dans 70 ms, pour deux images. S'il en faut moins, l'image est calculée plus petite puis agrandie, jamais sous le tiers de la largeur. L'aperçu le dit, et une case « Toujours calculer tous les pixels » (`all_pixels` par MCP) donne la vraie image au prix d'une courte pause | Le lac de montagne en 4K demande plus de 100 ms par image à une RTX 5070 Ti. Hors d'une partie, tous les pixels sont calculés |
| Pendant une partie | On s'arrête d'affiner après 70 ms (deux images au moins). La relecture n'attend pas la carte graphique, et le PNG s'écrit dans un autre fil | Le but est de moins de 100 ms sans nouvelle image. Les ticks continuent |
| Raccourci | F12 au départ. Une touche déjà prise, ou qui sert à écrire ou à jouer, est refusée avec la raison | F12 est la touche des captures dans Steam. Elle ne va pas au jeu, même quand il tient la souris |
| Garder les panneaux | Toute la fenêtre, à sa taille | Agrandir l'interface en 4K la redessinerait autrement que ce que la personne voit |
| Dossier | `captures/` à côté du `.seproj`. Si les assets sont à la racine du projet : `.simpleengine/captures` | L'export ne lit que les assets, et saute les dossiers cachés. `captures/` est aussi ignoré par Git et par le serveur d'équipe |
| Outil MCP | `capture_view`, à côté de `screenshot` | `screenshot` rend une image à l'IA sans toucher au projet ; `capture_view` fait ce que fait le bouton |

Dépendance ajoutée à l'éditeur : `jiff`, pour nommer les fichiers à l'heure de l'ordinateur. Elle était déjà livrée, amenée par `rmcp`.

Dépendance ajoutée à l'éditeur : `jiff`, pour nommer les fichiers à l'heure de l'ordinateur. Elle était déjà livrée, amenée par `rmcp`. Sous Windows, elle emporte en plus la table des fuseaux horaires (`jiff-tzdb`), que ce système n'a pas : sans elle, le nom portait l'heure d'UTC.

## Rapports de plantage et usage du moteur (phase 226) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Réception | Le serveur de `se_creator` (phase 164), où l'éditeur est un jeu nommé `simpleengine`. Pas de nouveau crate | Accord, file d'envoi, regroupement et effacement y sont déjà, avec leurs essais |
| Adresse | `https://se.simplegames.fr/rapports`, sur le serveur du projet (`site/deploy/rapports`), avec l'accord du mainteneur du 27 décembre 2026. Caddy n'ouvre que les adresses utiles et ne note pas ces appels. `SE_RAPPORTS_URL` sert aux essais ; vide, l'éditeur ne demande et n'envoie rien | Un seul certificat et un seul nom, déjà en place ; aucune adresse IP n'est écrite |
| Sauvegarde du serveur | Le dossier des rapports n'est pas dans la sauvegarde de nuit | Elle garde six mois : l'effacement annoncé en 14 jours ne tiendrait pas |
| Accord | Deux cases, dans une seule fenêtre. Un accord vaut pour une seule adresse. Aucun outil MCP ne le change, et un éditeur sans fenêtre n'a pas de lien | Une IA ne répond pas à la place de la personne |
| Journal joint | Une liste d'étapes dont chaque texte est écrit dans le code du moteur (`step(&'static str)`), et non la console | La console cite des noms, des chemins et ce qu'affichent les scripts. Un texte fixe ne peut rien contenir de privé, et le compilateur le garantit |
| Message d'erreur | Textes cités, chemins, fichiers, adresses, clés et noms connus (session, ordinateur, projets récents) effacés ; dans le doute, on efface. La pile d'appels est récrite avec les seules lignes du moteur | Un message moins clair vaut mieux qu'un nom envoyé |
| Ce qui n'est pas effacé | Un mot sans guillemets qui n'est ni un nom connu ni un chemin reste dans le message | Le reconnaître est impossible ; l'aperçu montre le texte exact avant l'envoi |
| Conservation | 90 jours. Copie du serveur chaque jour, gardée 7 jours. Une demande efface aussitôt le serveur, ses copies et la part de la personne dans les totaux ; 14 jours au plus pour les sauvegardes de l'hébergeur | Le délai annoncé doit tenir même avec une sauvegarde faite hors de notre programme : à l'installation, elle ne doit pas garder plus de 14 jours |
| Limites | 128 Ko par envoi, 30 par minute et par adresse, 60 par jour et par personne, 50 000 par jour en tout. Les adresses restent en mémoire | Un envoi en boucle ne remplit pas le disque |
| GitHub | L'équipe ouvre une adresse déjà remplie et valide avec son compte. Le serveur n'a pas de clé GitHub | Aucune clé à protéger, et rien ne devient public sans qu'une personne l'ait relu |

## Bord de l'image en mouvement, qualité élevée — 2026-12-27

| Sujet | Décision | Raison |
|---|---|---|
| Un point qui entre dans l'image | Il garde d'autant moins d'images passées que sa place d'avant était dehors, aucune au-delà d'un pixel tracé (`Past.inside`, `denoise.wgsl`) | Même règle qu'en ultra. Le bord recopié à chaque pas s'étirait vers l'intérieur : 134,4 au lieu de 135,7 sur 255 au pied d'un muret, 135,6 après la correction |

## Publier en un clic (phase 214) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Le jeu dans la page | Le programme du PC (`crates/client`), compilé en `wasm32-wasip1` par `crates/page`, et non le client en ligne `se_web` | Le même jeu, avec ses scripts Luau, ses menus, son son et ses parties. Un second lecteur de jeux aurait toujours eu des fonctions en retard |
| WASI | Fourni par la page (`crates/page/web/wasi.js`) : fichiers en mémoire, dossier du joueur gardé | Luau est du C++ : il lui faut une bibliothèque C, que `wasm32-unknown-unknown` n'a pas |
| Dépendances corrigées | `scripts/moteur-navigateur.sh` copie sept paquets de `Cargo.lock` et y remplace la condition « WASI » | Ils supposent qu'un programme WASI n'est jamais dans un navigateur. Rien n'est recopié dans le dépôt |
| Publier ne compile rien | Un moteur unique, livré avec l'installation, sert à tous les jeux | Moins de 3 minutes du clic au lien, sans Rust ni terminal |
| Isolement | Le jeu tourne dans un cadre sans origine (`sandbox`, sans `allow-same-origin`) et sans réseau. La page lui donne ses fichiers et range ses parties, une armoire par jeu | Un jeu ne voit ni le site ni les parties d'un autre, même servi à la même adresse |
| Ce que reçoit le service | Archive, image et fiche. La page et le programme viennent du service | Un auteur ne peut pas y déposer une page ou un programme à lui |
| Compte | Une clé au hasard, créée au premier envoi et gardée hors du projet. Ni adresse ni mot de passe | Rien de technique à créer pour un débutant, aucune donnée personnelle à protéger. Le prix : une clé perdue ne se retrouve pas |
| Le « oui » | Dans l'éditeur, seul un clic dans la fenêtre « Publier » envoie. Sans fenêtre, l'outil MCP montre le résumé et attend `confirm: true` | Une IA prépare tout, mais ne répond jamais à la place de la personne |
| Lien | Privé par défaut, avec 128 bits au hasard. Changer entre privé et partagé change le lien | Un lien privé déjà donné ne doit pas mener à un jeu devenu public |
| Public | Servi et listé seulement après relecture ; une nouvelle version repasse en relecture. Trois signalements de personnes différentes cachent le jeu jusqu'à la relecture | Rien d'inconnu n'est mis en avant par le site. À revoir par le mainteneur avant l'ouverture |
| Signalements | L'adresse du joueur sert à ne compter qu'une fois la même personne, hachée avec un sel du jour, jamais écrite | Rien à protéger ni à effacer |
| Limites par défaut | 200 Mo par jeu, 20 jeux, 10 versions et 2 Go par compte, 50 envois par jour, 20 Go pour tout le service (`service.toml`) | Un compte s'ouvre d'un clic : seule une limite commune protège le disque |
| Relecture | Page `/relecture`, ouverte par la clé de modération. Un jeu s'y essaie par un lien valable une heure, et l'accord vaut pour la version essayée | L'auteur peut envoyer une autre version entre-temps : elle repasse en relecture |
| Service par défaut | Un service d'essai sur ce PC (`127.0.0.1`) : son lien ne marche que depuis cet ordinateur | L'hébergement, son coût et ses règles ne sont pas encore décidés |
| Programmes de dessin d'une scène 3D | Demandés tous ensemble au navigateur pendant les images de préparation. Les ordres de dessin attendent dans une file, puis partent dans le même ordre (`cadre.js`) | Un par un, ils occupaient la carte graphique 20 s et plus sous Windows, jusqu'à la perdre. Rien à attendre en jeu : hors préparation, la file est vide |
| Programmes les plus longs | Demandés avant la lecture des modèles, et la suite derrière eux | Sous Windows, les matières et l'eau demandent 4 à 5 s chacune : le navigateur les prépare pendant que la page lit ses modèles |
| Programme du jeu | Compilé dans le cadre à mesure qu'il se télécharge | La page attendait la fin du téléchargement pour le compiler : environ une seconde perdue à la première visite |
| Capture des sondes | Sur PC, le programme des personnages n'est créé que si la scène en montre un | Un programme de moins à compiler. Une page le faisait déjà |
| Modèles d'une page | Lus pendant que le navigateur prépare les programmes de dessin, un par tour, même s'il ne demande plus d'image | Une page n'a qu'un fil : le terrain du circuit (2 s à préparer) passait avant la demande des programmes, et les deux attentes s'ajoutaient |
| Poids du moteur | Deux versions du même programme : `.gz` pour tous, brotli (12,0 Mo au lieu de 17,4) quand le navigateur dit le lire. Le service choisit ; un dossier exporté chez un autre hébergeur garde le `.gz` | Près d'une seconde gagnée à 50 Mbit/s. Un navigateur ne lit le brotli qu'en `https` ou sur ce PC |
| Poids de l'archive d'une page | Tout est compressé, modèles compris (`PakCompression::Smallest`). Un jeu installé garde ses modèles tels quels | Le modèle de voiture passe de 10,4 à 5,5 Mo. Sur un disque la place ne manque pas ; dans une page, chaque mégaoctet retarde la première image |
| Images de l'archive | Gardées en PNG | Un téléphone ne lit pas les textures compressées des PC |
| Jeux en ligne | Refusés, sauf si le jeu s'ouvre sur sa scène en solo | Une page ne peut pas ouvrir la connexion du jeu PC ; la version navigateur en ligne reste `sebuild --web` |
| `qrcodegen` | Déjà utilisé par le serveur d'équipe | Code à photographier, en Rust, sans dépendance |

Le mainteneur a accepté ces propositions le 27 décembre 2026 : le service s'installe sur son serveur dédié (`site/deploy/jeux`), à une adresse à part, avec les liens privés ouverts et les jeux publics soumis à son accord.

| Choix | Proposition | Autre voie |
|---|---|---|
| Hébergement | Un serveur déjà loué en Europe, avec une adresse réservée aux jeux, distincte du site | Stockage objet avec diffusion gratuite, pour des milliers de joueurs par jour (Cloudflare R2 : 0,015 $ par Go et par mois, 0,0185 $ à partir de 2027, diffusion comprise) |
| Poids d'une première partie | Le moteur pour navigateur, gardé ensuite par le navigateur et commun à tous les jeux, plus le jeu | |
| Relecture | Liens privés et partagés ouverts tout de suite ; public après l'accord d'une personne | Aucun jeu public au début : liens seulement |
| Règles | Une page de conditions, un contact, le bouton « Signaler », un motif écrit pour chaque retrait : le règlement européen sur les services numériques les demande aussi aux petits hébergeurs | |

## Avions et bateaux face aux vraies données (phase 208) — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Vols de la NASA | Cas atmosphériques rejoués avec leurs propres modèles : boule qui tombe, boulet lancé, F-16 en palier et en virage. Seuls les tableaux du F-16 et quelques points de chaque trajectoire sont dans le dépôt | 1 % sur la position et 1° sur l'attitude ne se jugent que face au même engin. Les tableaux du F-16 s'arrêtent au vol subsonique : le cas supersonique n'est pas rejoué |
| Profils d'aile | NACA 0012 et 2412 mesurés en soufflerie ; portance à 5 %, traînée à 15 %, décrochage à 1° | Tolérances de la feuille de route |
| Pétrolier KVLCC2 | Comparé à l'échelle de la maquette, 1/110, avec les mesures de carène publiées | Les essais libres ont eu lieu en bassin : l'eau freine plus une petite coque. En vraie grandeur, la giration n'a pas de mesure à lui opposer |
| Autres navires | Lois de Yasukawa et Yoshimura estimées d'après la forme de la coque ; jugées aux limites de l'OMI (giration, zigzag, arrêt) | Le cargo du catalogue n'est la copie d'aucun navire : aucune mesure ne lui correspond |
| Résistance de vagues | Intégrale de Michell sur la carène mouillée, calculée une fois à l'assemblage. Remplace l'ancien facteur réglé à la main | Retrouve à 1 % près les valeurs publiées pour la coque de Wigley |
| Coques larges | La part que l'intégrale ne voit pas (coque épaisse, sillage) vient de 11 carènes de Delft ; 11 autres, jamais montrées au calcul, servent de juges : 9 % d'écart médian. À très basse vitesse (Froude 0,30), un écart de moitié reste possible sur une force de quelques millièmes du poids | Michell suppose une coque mince et donne deux à quatre fois trop sur un voilier. Données : Yacht Hydrodynamics, UCI, doi:10.24432/C5XG7R, licence CC BY 4.0 |
| Voilier de référence | Finngulf 28, certificat de jauge ORC NOR 10861, à 10 % près dans 8 et 12 nœuds de vent | Au-delà, l'écart monte à 15 % (16 nœuds) : le moteur garde sa toile entière et une mer plate, un équipage réduit et tape dans les vagues. La courbe le montre, aucune ligne ne le cache |
| Avion léger | `avion-ecole`, aux masses et surfaces d'un Cessna 172S ; vitesses à 5 %, montée, roulement et finesse à 15 % | Le roulement et la finesse du manuel dépendent du pilote, du revêtement et de l'hélice. `avion` ne change pas : des jeux s'en servent |
| Décollage au clavier | Tirer avant la vitesse de rotation ne lève le nez qu'une fois 5 % au-dessus du décrochage | Un débutant tire trop tôt : l'avion se cabrait et restait au sol |
| Avions lointains | Deux points par aile, placés selon Gauss, au lieu de quatre bandes | Même portance et même roulis tant que l'effort varie comme le carré de la distance. La coque d'un bateau garde toutes ses faces : son calcul se fait déjà par paquets |
| Coût | PC fixe (Ryzen 7 9800X3D), 27 décembre 2026, e49b2ba9 contre cafc065b, médiane de cinq tours de `banc_flotte` : 0,657 ms par tick pour cent avions et cinquante bateaux, contre 0,689. Les avions seuls passent de 0,479 à 0,419 ms, les bateaux seuls de 0,361 à 0,402 | La flotte entière reste sous son ancien coût ; la résistance de vagues et la forme du voilier coûtent 0,04 ms aux cinquante bateaux |

## Mains qui saisissent (phase 201) — 2026-12-26

| Sujet | Décision | Pourquoi |
|---|---|---|
| Choix d'une prise | Calculé sur la forme du modèle : endroits que deux côtés de la main peuvent serrer, dix-sept familles de prises, puis fermeture des doigts jusqu'au contact. Le nom de l'objet aide (une tasse, un marteau), il n'est jamais nécessaire | Aucun point d'attache à placer, même sur un modèle importé |
| Familles | D'après la classification GRASP (Feix et al., 2016), regroupée en dix-sept | Le découpage exact varie d'un auteur à l'autre : le nôtre est écrit dans `catalog.rs` avec un objet par famille au moins |
| Contact | Billes relevées sur la peau du modèle, qui avancent toujours de moins que la distance à l'objet ; contrôle final sur la vraie peau | Rien ne traverse, même une feuille ou un verre ouvert |
| Temps de réflexion | 0,4 s, le temps de réaction d'une personne ; le calcul se fait dans un fil à part. Une machine lente répond quelques ticks plus tard au lieu d'arrêter le jeu | Un objet jamais vu demande jusqu'à 0,4 s de calcul. Le tick où la réponse arrive est enregistré avec la partie, comme une touche : une partie rejouée reste identique |
| Mains qui réfléchissent ensemble | Huit au plus par 0,4 s, les autres à la suite | Cent personnages qui prennent à la fois ne doivent pas occuper tous les cœurs |
| Force | Serrage × frottement des deux côtés, réflexe en 0,1 s avec 40 % de réserve. Sans mesure publiée : métal et bois mouillés, glace, prise entre deux doigts, notés « estimation » dans `peau.toml` | Les autres valeurs viennent de mesures sur la peau, citées dans le fichier |
| Céramique | Même frottement que le verre | L'émail est un verre |
| Lancer | Vitesse limitée par l'énergie d'un bras : 23 m/s pour une balle, 4 m/s pour 20 kg | La même règle pour tous les objets |
| Objet tenu | Il suit la main par le repère de l'os, puis dort : rien n'est recalculé tant que le bras garde sa place | Cent objets tenus coûtaient 4 ms par tick, il en reste 0,13 (conteneur de développement) |
| Récipient plein | Accélération du bras limitée par la place qui reste sous le bord, le corps absorbé sur 16 cm ; plein veut dire à 1 cm du bord. Le liquide suit son premier mode de balancement | C'est ce que fait une personne. Un calcul complet du liquide coûterait plus que toutes les mains |
| Ce qu'un joueur prend | Va dans sa main s'il a un corps à doigts et si l'objet s'y prête (un côté de moins de 12 cm) ; sinon il est porté devant lui, comme avant | Les jeux existants gardent leurs caisses portées |
| En ligne | Le serveur décide. Le client ne prédit pas la place d'un objet qui va dans la main | La place dépend de la prise, choisie par le serveur : une prédiction se corrigerait à l'image |
| Personnage qui se tourne | Au-delà de 25°, sauf un joueur ou un personnage à `steady` | Un joueur dirige son corps lui-même |
| Os et mains d'un personnage | Lus et mesurés dans un fil à part dès qu'il apparaît | Mesurés au moment de sa première saisie, ils arrêtaient le jeu 18 ms ; le pire tick est maintenant de 1,6 ms pour vingt personnages (PC fixe, b4fba07a). Un personnage qui saisit dans l'instant où il apparaît peut encore attendre cette lecture |
| Coût | PC fixe (Ryzen 7 9800X3D), 27 décembre 2026, d352f9ba, cinq tours de `banc_mains` : 0,09 à 0,10 ms de plus par image pour vingt mains dont les objets sont connus, 0,16 à 0,19 ms pour des objets jamais vus ; 0,048 à 0,056 ms par tick pour cent objets tenus | Limites de la feuille de route : 0,5 et 0,1 ms. Un tick de la partie sert à trois images à 60 images par seconde |

**Limites.** La surface du liquide est dessinée parallèle au fond du verre ; son balancement compte pour ce qui déborde, pas pour l'image. En réalité virtuelle, les mains gardent leur prise d'avant. Ranger un objet dans un inventaire ne montre pas de geste. Une étoffe ou une corde tenue garde la main ouverte.

## Grimper, nager, sauter, porter lourd (phase 202) — 2026-12-27

| Sujet | Décision | Pourquoi |
|---|---|---|
| Où vivent les lois | Dans le pas du contrôleur de personnage (`se_physics`), le même pour le serveur, la prédiction du joueur et les PNJ | Aucune correction à 150 ms de latence : les deux machines trouvent les mêmes prises et la même eau |
| Prises | Relevé de rayons devant le corps : arête d'au moins 1,5 cm, barreau, tronc de moins de 60 cm. `Climbable` dit le contraire de la forme (grillage lisse pour la physique, vitrine à moulures) | Rien à poser à la main, sur n'importe quel décor |
| Touche | Avancer et tenir le saut | Pas de touche nouvelle à apprendre ; un mur lisse ne se grimpe pas |
| Gestes à l'écran | Un petit composant répliqué dit quoi (`Gesture`) ; chaque machine calcule où vont les mains et les pieds | Rien à envoyer par membre, et les pieds restent sur les vraies prises |
| Vitesses | Échelle 0,26 m/s, mur 0,17 m/s, corde 0,13 m/s, nage libre environ 1,2 m/s. Un personnage nerveux grimpe 2,5 fois plus vite, `climb_speed` règle le reste | Mesures publiées (Barron 2017, Rosponi 2012, PMC9234746) pour le réaliste ; un jeu nerveux court déjà plus vite que nature |
| Flottaison | Densité de 985 kg/m³ poumons à moitié pleins, volume par segments du corps ; habits et charge ajoutent leur poids et leur volume | Donoghue et Minnigerode (1977). Le corps flotte à peine : 5 kg de trop l'entraînent s'il ne nage pas |
| Marche chargée | Équation de Pandolf à effort égal, jusqu'à 1,8 m/s ; au-delà, la part gardée est celle de la limite | L'équation ne vaut que pour la marche |
| Fatigue | Une seule réserve (`stamina`), coupée par défaut | Un jeu existant ne doit pas changer tout seul ; un nombre suffit pour l'allumer |
| Limites de charge | 50 kg dans les bras, 65 sur l'épaule ou le dos, 1,9 fois plus à deux, 350 N en tirant ; `strength` les multiplie | Choix du moteur : au-dessus des 25 kg conseillés au travail (ISO 11228-1), sous les records |
| Grimper chargé | Jusqu'à 25 kg, il passe la charge dans son dos ; au-delà, il doit la poser ou la mettre dans le dos lui-même | On ne tient pas une paroi avec les bras pris |
| Prendre un objet lourd | `hand_take`, et la touche E d'un joueur, deviennent un port à deux mains au-delà de 25 kg ou de 30 cm d'épaisseur ; au-delà de 50 kg, il tire | Une seule demande pour le débutant, le corps choisit |
| PNJ de navigation | Même geste à l'écran, trajectoire donnée par le chemin, sans calcul de physique | Une foule reste légère |
| Coût | PC fixe (Ryzen 7 9800X3D), 27 décembre 2026, d352f9ba, cinq tours de `banc_gestes` avec cinquante personnages : 0,092 ms par tick et 0,185 à 0,196 ms par image, sans le dessin par la carte graphique | Limites de la feuille de route : 1 ms chacune. Les mêmes personnages qui marchent coûtent 0,098 et 0,16 ms |

**Limites.** Un joueur qui tire une charge ne peut pas encore garder le corps face à elle en reculant : elle pivote avec lui. La nage avec une caisse dans les bras va aussi vite que sans, au poids près. Les vitesses d'escalade viennent d'adultes entraînés.

## Petite IA à la place d'un calcul lourd (phase 213) — 2026-12-27

Trois essais, trois verdicts négatifs : aucun réseau n'entre dans le moteur, et le calcul exact reste partout.

| Essai | Verdict | Pourquoi |
|---|---|---|
| Chair et muscles | Retiré | Le réseau est juste, mais dans une foule il n'a presque rien à accélérer (tableau « Chair ») |
| Plis des vêtements | Retiré | Sur trois vêtements jamais appris, l'écart moyen passe de 25 à 22 mm, pour un but de 5 mm. Le mouvement grossier s'éloigne du mouvement fin, et aucun ajout de petits plis ne le ramène |
| Nettoyage de la lumière | Retiré | Le réseau compense bien des rayons en moins, mais ces rayons ôtés ne font presque rien gagner (tableau « Lumière ») |
| Outillage commun | Retiré aussi | Apprentissage sur la carte graphique, domaine connu et fichiers `.selearned` marchaient, mais plus rien ne s'en servirait. Le code est dans l'historique de la branche, au commit `2e56d512c` |
| Autres calculs envisagés (fumée, nuages, personnages lointains) | Commencer par le gain, pas par le réseau | Deux essais sur trois sont tombés sur le temps, pas sur l'écart. Avant d'apprendre quoi que ce soit, mesurer sur le PC fixe ce que coûte le calcul allégé seul : si lui n'est pas assez rapide, aucun réseau ne le sera |

**Chair.** Une nappe de 48 cellules porte le mouvement, et un réseau de 11 Ko rend la forme de la nappe de 384 cellules. Entraîné sur 280 chutes (77 s sur RTX 5070 Ti), il laisse 1,64 mm d'écart sur 95 % de la peau et 3,61 mm sur 99 %, au pire de deux corps jamais appris. Mais le détail variable allège déjà le calcul exact, tant que l'écart reste sous un pixel. Cellules calculées par image en chute, 1080p :

| Personnages | Calcul exact, tel qu'il tourne | Nappe la plus légère partout, le mieux qu'un réseau permette | Gain possible, réseau non compté |
|---|---|---|---|
| 2 | 5 004 | 1 440 | 3,5 fois |
| 4 | 10 596 | 2 880 | 3,7 fois |
| 8 | 18 468 | 5 760 | 3,2 fois |
| 16 | 13 860 | 11 520 | 1,2 fois |
| 32 | 23 700 | 23 040 | 1,03 fois |
| 100 | 71 712 | 68 352 | 1,05 fois |

Il fallait diviser par 2 pour 100 personnages. Sur la RTX 5070 Ti, l'essai était même plus lent : à 100 corps, 2,9 à 3,2 ms contre 0,8 à 0,9 ms. Le contrôle « est-ce connu ? » y rendait 43 % des membres à la nappe la plus fine ; le corriger ramène le travail au niveau du calcul exact, pas en dessous. Pour 8 corps ou moins, la chair exacte coûte 0,3 à 0,6 ms de processeur et le réseau ajoute environ 0,1 ms de carte graphique : le gain resterait de quelques dixièmes de milliseconde.

**Plis.** Le calcul exact relancé avec un départ décalé de 0,1 mm s'écarte de lui-même de 8 mm (pantalon) à 68 mm (cape) en moyenne, sur les dix vêtements du catalogue. Un tissu qui court est chaotique : 5 mm point par point sont hors d'atteinte pour toute méthode, seul l'aspect des plis peut se comparer. Le temps, lui, aurait suivi : tissu grossier contre tissu fin, 0,98 contre 1,92 ms pour 10 corps et 3,29 contre 9,61 ms pour 71, le plus que la carte accepte dans ce banc.

**Lumière.** Un réseau de 11 entrées règle la tolérance du filtre classique. Sur huit scènes jamais apprises, l'écart moyen égale celui du filtre actuel avec tous ses rayons (4 % de plus dans la pièce à fenêtre, 1 % dans la rue mouillée). Lumière « ultra » en 1080p, caméra en mouvement, RTX 5070 Ti, même séance, en ms (débruitage compris ; bruit d'un passage à l'autre : 0,03 ms). « Prudent » : un pixel en mouvement encore granuleux sur quatre, sauf les reflets nets ; « quart » : un pixel sur quatre partout.

| Scène | Tous les rayons | Prudent | Quart | Débruitage seul |
|---|---|---|---|---|
| Rue mouillée, la nuit | 6,07 | 5,51 | 5,02 | 1,42 |
| Salle aux lampes | 4,71 | 4,49 | 5,06 | 1,43 |
| Extérieur au soleil | 1,66 | 1,66 | 1,77 | 0,93 |
| Verre | 4,37 | 4,38 | 4,78 | 1,33 |

Il fallait diviser par 1,5 ; le meilleur cas est 1,21 (« quart », dans la rue), et trois scènes sur quatre ralentissent. Dehors, le but est presque hors d'atteinte par principe : sans aucun rayon, il resterait 1,09 ms sur 1,66.

## Ombre des corps animés en « ultra » (27 décembre 2026)

| Sujet | Décision | Raison |
|---|---|---|
| Ombre du soleil des squelettes, formes et foules | Retirée de la lumière des rayons au moment de la poser sur l'image, d'après la carte d'ombre des seuls objets animés | Mettre ces corps dans la structure des rayons la referait à chaque image pour chacun. La carte existe déjà : « haute » s'en sert pour la même raison. |
| Caméra immobile | La moyenne des images repart quand ce que les rayons ignorent change (`settled_whole`) | L'empreinte des rayons disait la vue posée : un corps qui marche y laissait des silhouettes. |
| Corps animé tout près du sol | L'image dessinée marque les surfaces que les rayons connaissent ; les autres ne sont jamais remplacées | Resserrer la distance aurait laissé des taches là où les niveaux de détail diffèrent. Une surface oubliée garde son image, au lieu de prendre celle du sol. |
| Laissé de côté | Lampes, reflets et vitres : pas d'ombre des corps animés en « ultra » | Il faudrait les corps dans la structure des rayons ; à mesurer avant. |

## Vue fixe sous un soleil qui avance, en « ultra » (28 décembre 2026)

- **Une scène ne passe pour immobile qu'après 24 images sans changement.** Le soleil avance par ticks : deux images identiques de suite ne prouvent rien. Conséquence acceptée : après le passage d'un objet, l'affinage de l'image à l'arrêt commence une demi-seconde plus tard.
- **L'anticrénelage distingue « rien ne bouge » de « seule la lumière change ».** Chiffres dans `docs/lumiere.md`.

## Forge à sons (phase 227) — 2026-12-27

| Sujet | Décision | Raison |
|---|---|---|
| Origine du son | Pièces simulées à 48 kHz (bobine et rupteur, membrane, pavillon en guide d'ondes, air comprimé) | Une phrase ou un réglage change le son comme sur un vrai avertisseur, sans fichier à télécharger. |
| Accord | La raideur de la membrane est cherchée en mesurant la note obtenue, sur un autre fil, dès qu'un avertisseur approche | Une membrane s'accroche à son pavillon : aucune formule simple ne donne la bonne note. La recherche prend 4 à 135 ms, trop pour une image. |
| Avertisseur d'usine | Déduit de la sorte, du poids et de la longueur du véhicule ; un composant `Horn` le remplace | Tous les véhicules déjà faits klaxonnent sans rien changer aux scènes. |
| Touche | H, et un bit à part dans les entrées | Les huit boutons ont tous un rôle selon l'engin. Le bit tient dans l'octet des axes : aucun octet de plus. |
| Appui | Écrit par le serveur dans `VehicleEquipment::horn` ; le conducteur l'entend dès l'appui | Un script peut aussi le tenir. Un conducteur qui n'y touche pas ne coupe pas ce qu'un script a demandé. |
| Nombre | Huit avertisseurs entendus à la fois, les plus proches | Objectif : 1 ms par image, placement compris (`cost_of_eight_close_horns`). Première version sur le PC fixe : voitures 0,92 ms, camions 1,05, paquebots 1,16, trains à cinq notes 2,16. |
| Coût des trompes à air | Quatre membranes à la fois en simple précision, deux sous-pas au lieu de quatre, tranches de pavillon deux fois plus longues ; un avertisseur électrique garde son découpage | Dans le conteneur, huit trains passent de 2,95 à 1,28 ms, huit camions de 1,51 à 1,01, huit paquebots de 1,79 à 1,08 ; sur le PC fixe, au pire de cinq essais, 0,91, 0,74 et 0,78 (voitures : 0,87). Écart moyen de timbre : 0,5 à 1 dB par tiers d'octave (4 dB au pire, sur un seul tiers du train), 0,06 dB pour la voiture. |
| Niveau d'un avertisseur | Mesuré valve ouverte d'un coup | Avec une valve lente, la mesure finissait avant le son : deux réglages extrêmes sur 160 sortaient bien trop fort, jusqu'à mille fois. |
| Moteurs de voiture | Le calcul des gaz de la page remplace les bouffées dessinées de la phase 219, réglé pour sonner comme la page, que Thomas préfère | Écart avec la page, sur 25 régimes de cinq moteurs : 3,1 dB en moyenne (`moteurs_page -- ecart`), contre 5,7 à la première version. Écart avec les trois vrais moteurs : V8 3,1 dB au lieu de 6,3, camion 9,8 au lieu de 11,6, berline 13,6 au lieu de 18,1 (la page : 3,6, 9,0 et 13,8 ; sa turbulence a été réglée sur ce même V8). Coût de dix moteurs proches, tout compris, sur le PC fixe : 0,89 ms par image en médiane, 0,92 au pire de cinq essais (limite 1 ms ; l'ancien calcul : 0,93). |
| Pièces d'échappement devinées | Silencieux plus long et moins gros, peu de laine, résonateur réduit au tiers ; un catalyseur ne détend l'onde que sur 17 % de sa section (`CATALYST_OPEN`) ; tuyau élargi au-dessus de 7000 tr/min | Les anciennes chambres creusaient un trou de 10 à 20 dB entre 150 et 300 Hz et laissaient trop de grave : le son était creux. Un catalyseur est plein de canaux étroits, pas une chambre vide |
| Bruits d'appoint | Claquements, admission, souffle et sifflement du turbo bien plus bas ; ils remontent avec l'usure, le froid et les pannes | Presque absents de la page. Le mouvement des gaz suffit |
| Coût des gaz | Simple précision, quatre cylindres ou quatre tuyaux à la fois (`glam::Vec4`), gaz calculés un échantillon sur deux, sinus approchés au millième | Cinq à six fois moins cher que la page (V8 : 0,08 ms par image au lieu de 0,49). À la cadence pleine, la ressemblance ne gagne rien : 3,7 dB sur le V8 dans les deux cas. Aucune dépendance ni code `unsafe` de plus |
| Niveau d'un moteur à l'autre | 30 % des écarts de force entre échappements sont gommés (`EVEN`) | En vrai, un échappement libre de course couvre cent fois une berline : l'admission et la mécanique des moteurs calmes prenaient toute la place. Un silencieux retiré reste nettement plus fort |

## Ce qu'une IA voit des outils MCP (27 décembre 2026)

| Sujet | Décision | Raison |
|---|---|---|
| Longueur d'une description | 2 048 caractères au plus, mots-clés compris, contrôlé par `se_mcp::problems` | Claude Code coupe au-delà sans le dire ; le détail va dans la réponse d'un outil de lecture (`get_render_settings {effect}`). |
| Langue des descriptions | Elles restent en français, suivies de mots-clés anglais | Traduire plus de 900 outils ferait deux textes à tenir. Les logiciels cherchent par mots, souvent en anglais : quelques mots suffisent. |
| Recherche `find_tools` | Classement par mots pondérés selon leur rareté, avec une table de synonymes | Immédiat, sans modèle à charger ni appel réseau, et corrigeable en une ligne. |
| Outils toujours montrés | Dix outils de base marqués `anthropic/alwaysLoad` | Un logiciel qui cherche les outils à la demande garde ainsi de quoi commencer : chercher, lire la scène, modifier, lancer, regarder. |
| Réponses JSON | Sur une ligne, sans indentation | Environ 20 % de texte en moins à lire pour l'IA, mêmes données. |
| Arguments sans explication | Complétés par une table à part, `arguments.rs` | Les schémas des anciens outils restent tels quels ; un nouvel outil décrit les siens dans son schéma. |

## Phases validées sans tous leurs essais (28 décembre 2026)

Le mainteneur a validé ces cinq phases le 28 décembre 2026 sans attendre les essais qui demandaient son matériel ou des personnes. Le code ne change pas ; ce tableau garde ce qui n'est pas prouvé.

| Phase | Pas vérifié | Défaut connu |
|---|---|---|
| 175, réglage automatique | La Radeon 780M du PC portable : seule la RTX 5070 Ti est mesurée | |
| 195, sons de référence | Dix objets réels enregistrés, un moteur à régime connu, l'essai à l'aveugle | Les notes durent trop longtemps : écart moyen de 50 % pour le verre à pied, 132 % pour la plaque pendue, 356 % pour la plaque de duralumin tenue par des élastiques, pour 25 % permis |
| 214, publier en un clic | Les trois jeux ouverts sur un vrai téléphone Android, le parcours chronométré d'une personne qui débute | |
| 215, jouer entre amis | La partie à quatre appareils, avec un vrai téléphone Android | |
| 216, une photo devient un objet | Des objets réels photographiés et pesés | Dans le studio simulé, volume à 10 % pour 7 objets sur 20 ; avec une seule photo, les trois dimensions à 10 % pour 5 objets sur 20 |

## Coût de cent ragdolls (28 décembre 2026)

Avec cent corps, chaque tick du serveur dépassait les 50 ms disponibles, même quand tous étaient au sol. Mesures : `banc_ragdolls`.

| Sujet | Choix | Raison |
|---|---|---|
| Articulations à moteur | Résolues par lots sans corps commun, sur tous les fils | Un seul fil portait tout. Mêmes poses au bit près. |
| Lecture des appuis et des butées | `PhysicsDriver::look` lit le monde pour tous les corps en même temps ; les corrections restent l'une après l'autre | Rien ne change pendant la lecture. Si un corps écarte un objet, les suivants relisent. |
| Premier tick | Un pilote qui arrive compte pour quinze corps | Les corps créés n'étaient pas encore comptés éveillés : tout ce tick tenait sur un seul fil. |
| Corps posé | S'endort après 0,5 s au sol si son centre de masse est arrêté et si rien de ce qu'il touche ne bouge | Il était remis dans sa pose à chaque tick, ce qui réveillait ses quinze membres et ses voisins. |
| Remise en place | Seulement au-delà de 2 mm ou 0,01 rad | Un déplacement invisible suffit à réveiller le voisinage. C'est le seul écart de pose avec la version d'avant, et il ne concerne que les corps couchés. |
| Force lue sur un corps endormi | L'exact contraire de son poids | Son élan ne change pas : la somme des forces est nulle. |

## Lumière précalculée des décors fixes (2 janvier 2027)

Piste 14 de la chasse aux performances. En qualité basse, l'ombre recevait une lumière uniforme ; Lueur coûte trop cher sur un petit PC, un téléphone ou dans le navigateur.

| Sujet | Choix | Raison |
|---|---|---|
| Où est rangée la lumière | Par morceaux de surface dans une grille éparse, retrouvés par la place et la normale du pixel | Ni dépliage de texture ni nouvelle donnée dans les modèles : tout `.glb` marche, y compris quand il sert cent fois. |
| Finesse | Points ajoutés seulement là où la lumière change vite | Un mur uniforme tient en quelques points ; une ombre de meuble garde son bord. |
| Calcul | Le tracé de chemins de l'image de référence | Une seule vérité dans le moteur, déjà comparée aux lois physiques. |
| Ce qui est rangé | Seulement la lumière indirecte | Le soleil et les lampes restent calculés en direct : ombres nettes, objets mobiles justes. |
| Lampes à surface (panneau, tube) | Leur surface n'éclaire pas pendant la mesure ; elle compte dès le premier rebond | Le jeu calcule déjà leur lumière directe : elle était comptée deux fois, et une pièce à lampes sortait trop claire. |
| Reflets en qualité moyenne | L'image de la sonde est ramenée à la clarté reçue à cet endroit | Une sonde qui voit dehors éclairait le sol d'une pièce en blanc bleuté. |
| Point mesuré | La surface la plus proche est choisie avant la retouche vers l'intérieur de son triangle | Sur la diagonale d'une vitre ou le bord d'un tapis, la surface cachée derrière l'emportait : une tache sombre. |
| Sondes de reflet et d'éclairage | Triangles pris dans l'autre sens que pour la caméra | Les faces d'un cube sont des images en miroir : depuis la phase 20, tout y était éclairé par derrière, et un sol au soleil sortait noir dans le chrome. |
| Où la sonde est lue | Son alpha garde la distance de ce qu'elle montre ; le rayon reflété y avance jusqu'au premier objet, et celui d'un reflet satiné s'élargit en avançant et prend à chaque pas sa part de ce qu'il croise (tiré au hasard, il coûtait 0,2 ms de plus et scintillait en qualité moyenne, sans lissage d'une image à l'autre) | Lue comme si tout était très loin, elle mettait la fenêtre d'une pièce au pied du mur : un sol blanc bleuté. Une boîte autour de la pièce aurait demandé un réglage par lieu. |
| Sonde au soleil, surface mate à l'ombre, sans précalcul | La sonde ne donne pas plus du double de la lumière reçue sur place | Une fois la sonde juste, une pièce sombre aurait reflété le jardin. Un miroir garde l'image entière. |
| Quand la lumière change | Retour à l'éclairage direct, avec la raison dans `get_render_settings` | Une lumière fausse est pire qu'une lumière simple. Le cycle jour et nuit sort donc de cette technique. |
| Qualités | Lue en basse et moyenne, pas en haute ni en ultra | Là, Lueur et les rayons suivent aussi les objets mobiles. |
| Objet qui peut bouger | Laissé de côté d'office (script, corps libre, porte, véhicule…), et tout ce qui lui est attaché | Une ombre restée sur place après le départ d'un objet se verrait. Un objet avec un script immobile est donc éclairé, mais ne fait pas rebondir la lumière. |
| Calcul par tranches | L'outil et l'éditeur rendent la main et reprennent où ils en étaient | L'éditeur reste utilisable, et un assistant IA ne dépasse pas son délai. |

Limites connues : le relief d'une carte de normales ne module pas cette lumière ; le passage à l'éclairage direct est immédiat, sans fondu ; le calcul demande une carte avec ray tracing, pas la lecture.

## Lampes utiles (1er janvier 2027)

Détails et mesures : `docs/lumiere.md`, « Lampes utiles ».

| Sujet | Choix | Raison |
|---|---|---|
| Lampes vues au bout d'un rayon | Une grille du monde (`lamp_grid`) donne la liste des lampes qui atteignent chaque endroit ; huit y sont tirées, réparties dans la liste | Tirées parmi toutes, neuf points sur dix n'en trouvaient aucune d'utile |
| Arbre de lampes pour l'image directe | Écarté | Les grappes de Myriade ne laissent déjà que 8 à 9 lampes par pixel, dont 3 ou 4 éclairent vraiment : un arbre coûterait plus que ce qu'il évite. L'ultra en a déjà un pour ses rayons |
| Case trop chargée | Au-delà de 126 lampes, elle renvoie à toutes | Aucune lampe n'est jamais oubliée, donc la lumière moyenne reste juste |
| Rayons d'ombre tirés au sort | Le premier vise toujours la lampe la plus forte du pixel, le dernier tire parmi les autres | Deux tirages libres visaient 1,3 lampe différente en moyenne. Le grain des ombres est divisé par six pour le même nombre de rayons |
| Lampes très faibles | Sans rayon si, ensemble, elles donnent moins de 2 % de la lumière du pixel (`MYRIADE_FAINT`) ; elles gardent alors la part d'ombre de la plus forte | Leur ombre ne se voit pas |
| Rayons de rebond en haute | Moitié moins au-delà de huit lampes | Chaque rayon trouve sa lampe et lance son ombre : deux coûtaient 5 à 6 % de plus la nuit, un seul coûte 1 à 3 % de moins qu'avant, avec beaucoup moins de taches |
| Rayons d'ombre en ultra | 2 au lieu de 4 | Avec la règle ci-dessus, deux suffisent |

## Mémoire des ombres (1er janvier 2027)

Au lac en haute qualité, plus de la moitié de l'image partait en rayons d'ombre (19 ms sur 33 à 35, RTX 5070 Ti, 1080p), presque tous vers un décor qui ne bouge pas. Or ce que le décor immobile laisse passer vers le soleil ou vers une lampe, depuis un point donné, ne change pas d'une image à l'autre.

| Sujet | Décision |
|---|---|
| Principe | Chaque pixel écrit la réponse de ses rayons (tous libres, tous arrêtés, ou mêlée) pour le soleil et ses deux lampes les plus fortes, sur 8 octets. L'image suivante retrouve le même point (matrice d'avant, profondeur comparée) et se passe de rayons si lui et ses huit voisins, jusqu'à deux pixels, disent la même chose depuis cinq images |
| Ce qui est toujours lancé | Bords et pénombres, surfaces qui viennent d'apparaître, et la recherche de ce qui bouge (`tlas_moving`). Un carré de 8 x 8 pixels sur huit est revérifié à chaque image : une ombre fine ne peut pas rester perdue |
| Quand le décor change | Seuls les points que les objets ajoutés ou retirés séparaient du soleil, et les lampes dont la portée les touche, repartent de rien : huit boîtes au plus, les plus proches réunies. Une lampe qui bouge change de numéro : sa mémoire est vide. Le soleil peut avancer d'un millième de radian par image |
| Décor lointain regroupé | Un carré fusionné qui remplace ses objets au même endroit (à 1 m près) ne compte pas comme un changement : il fait la même ombre. Sans cette règle, le parking de Dernier Virage repartait de rien à chaque image et n'épargnait aucun rayon ; avec elle, 31 % des pixels au soleil dès 160 x 90 |
| Où l'écrire | Dans le shader des surfaces, sans passe de plus. Il lui faut le test de profondeur avant l'éclairage (`SHADER_EARLY_DEPTH_TEST`), que wgpu 30 ne donne qu'avec Vulkan : ailleurs, tous les rayons sont lancés, comme avant |
| Feuillage découpé | Le test de profondeur forcé écrit la profondeur avant que le shader ne découpe : sans précaution, chaque feuille cachait ce qui est derrière sa carte entière (plaques blanches sur l'herbe du parking, corrigé). Un feuillage découpé passe donc toujours par le pipeline « laid », qui n'écrit pas la profondeur ; essai `cut_leaves_show_what_is_behind` |
| Exclus | Personnages animés, blend shapes, matières vivantes, couches et styles sur une matière à cartes, verre, shaders du jeu, écran partagé, réalité virtuelle, captures isolées et éclairage « ultra » |
| Coût | 16 octets par pixel de mémoire vidéo (33 Mo en 1080p) |
| Image | Écart moyen de 0 à 0,016 niveau sur 255 avec l'image où tous les rayons sont lancés, contre 0,07 à 0,98 entre deux tirages des mêmes rayons : il se perd dans le grain déjà présent |
| Rayons épargnés (essais, 240 x 135) | 52 à 71 % des pixels au soleil, 68 à 76 % pour les lampes ; davantage en grand, où les bords pèsent moins. Le gain en millisecondes reste à mesurer sur PC-THOMAS |

`Renderer3d::spared_shadow_rays` donne la part des pixels épargnés.

Mesure sur PC-THOMAS (essai `affichage-leger`, 2 janvier 2027, haute qualité, 1080p, 3 passages, carte entière en ms) :

| Scène | Avant les trois techniques | Feuillages et ciel cachés | Avec la mémoire des ombres en plus |
|---|---|---|---|
| Parking de Dernier Virage | 28,15 | 19,50 | 18,62 |
| Lac de montagne | 26,65 | 20,59 | 20,72 |
| Course | 9,27 | 8,66 | 8,76 |

**Coupée par défaut.** Une fois les feuillages cachés écartés, elle ne gagne plus que 4,5 % au parking, où les lampes sont nombreuses, et perd 0,6 % au lac et 1,2 % dans la course, avec 0,1 à 0,2 ms de processeur et 33 Mo de plus. Un jeu plein de lampes l'allume par `{"ray_tracing":{"shadow_memory":true}}`. Images vérifiées au parking et au lac : 0,02 niveau d'écart moyen au plus.

Cet essai montrait la ville 7 % plus lente : c'était un arrêt de 2 s pendant le banc hors écran, le temps de compiler une matière à couches vue pour la première fois. `start_spare` oubliait les pipelines « laid », et la mémoire des ombres vidait ceux à rayons après les avoir prévus. Corrigé, et vérifié par `no_pipeline_is_created_during_the_game` ; la carte elle-même passait de 14,6 à 11,6 ms. Mesurée de nouveau (essai `affichage-leger-ville`, 3 passages) : 32,99 puis 26,03 ms par image (-21 %).

## Feuillages cachés écartés avant l'éclairage (2 janvier 2027)

La profondeur des objets opaques est déjà dessinée en premier (`Culling::depth_first`) pour n'éclairer que ce qui se voit. Mais un shader qui découpe ses pixels (`discard` : feuillage, grillage) et écrit la profondeur oblige la carte à l'exécuter avant de savoir si le pixel est caché : la forêt derrière un mur était éclairée en entier.

| Sujet | Décision |
|---|---|
| Principe | Un maillage dont la profondeur est déjà dessinée passe par un pipeline « laid », qui la lit sans l'écrire. La carte compare avant d'éclairer, sans option particulière : toutes les cartes y gagnent, même sans rayons |
| Téléphones | Pas de pipeline « laid » sous Android, comme dans une page : il se compilait pendant les premières images, Arène passait 14 s à une image par seconde sur l'émulateur et Android la déclarait bloquée (trois essais sur trois ; aucun sans lui, même avec la recherche du ciel caché). La mémoire des ombres, qui en a besoin, y est donc impossible |
| Qui en profite | Les maillages que `depth_prepass` a dessinés : pleins, et feuillages découpés. Exclus comme avant : personnages animés, blend shapes, matières vivantes, shaders du jeu, verre |
| Préparation | Compilé en arrière-plan ; tant qu'il n'est pas prêt, l'ancien pipeline dessine la même image, sans à-coup |
| Règle à garder | Un shader qui contient `discard` ne doit pas écrire la profondeur dans la scène quand la pré-passe l'a déjà fait |
| Image | Identique au bit près sur PC-THOMAS (six images 1080p du parking, en « bas » et « moyen »), et dans `crates/render/tests/profondeur.rs` |

Carte graphique par image, PC-THOMAS (RTX 5070 Ti, Vulkan, 1080p), mémoire des ombres coupée en « haut » :

| Scène | Bas | Moyen | Haut |
|---|---|---|---|
| Parking de Dernier Virage | 6,74 puis 4,24 ms (-37 %, un seul passage valide) | 12,28 puis 8,33 ms (-32 %) | 30,18 puis 19,19 ms (-36 %) |
| Course de Dernier Virage | 1,32 puis 1,16 ms (-13 %) | 4,03 puis 3,65 ms (-9 %) | non mesuré : mémoire de la carte ralentie |
| Lac de montagne sans ses modèles (ciel et eau seuls) | 3,19 puis 3,14 ms (-1 %) | 5,61 puis 5,52 ms (-2 %) | 9,87 puis 9,66 ms (-2 %) |

Les modèles du lac ne sont pas dans le dépôt et manquaient à l'essai : ces chiffres ne disent rien de sa forêt, à mesurer de nouveau. Ils montrent le prix du ciel, dont les nuages font plus de la moitié. Trois essais pour les alléger sont écartés : refaire le ciel en seize images au lieu de quatre (écart au-delà du seuil de `tests/voute.rs` quand la caméra tourne), ne le faire que pour le reflet dans l'eau (-15 % seulement, et le reflet s'écarte trop du calcul complet), partager la lumière entre échantillons voisins (-16 %, et le ciel s'assombrit).

## Rayons de Lueur tous utiles (2 janvier 2027)

| Sujet | Décision |
|---|---|
| Défaut | Chaque sonde occupait un groupe de 64 fils, et tous lançaient un rayon. Avec 32 rayons par sonde (qualité moyenne), la moitié était jetée ; avec 16 (qualité automatique), les trois quarts |
| Correction | Un fil par rayon voulu : un groupe de 64 sert deux sondes à 32 rayons, quatre à 16. Mêmes rayons, mêmes directions : `tests/lueur.rs` donne les mêmes valeurs, chiffre pour chiffre |
| Couleurs compactes | La puissance de deux de `rgb9e5` s'écrit directement dans les bits du nombre : un pixel en lit jusqu'à 24, et `exp2` est lente sur une carte graphique |
| Profil | Lueur se lit en quatre étapes : assemblage, lumière des surfaces, rayons des sondes, puis « Lueur (GI dynamique) » pour le mélange et le reste |
| Mesure | Sur la RTX 5070 Ti de PC-THOMAS, au lac en qualité moyenne : Lueur 1,95 à 1,97 ms avant, 1,93 à 1,95 après, images identiques. Les rayons ne coûtaient presque rien : 1,84 ms vont à la lumière des surfaces |

## Faces utiles du cache monde (2 janvier 2027)

| Sujet | Décision |
|---|---|
| Défaut | La lumière des surfaces était calculée par blocs de 4³ voxels : un fil sur un voxel d'air ou une face enfouie attendait ses voisins occupés à lancer des rayons, et l'air était réécrit à chaque image |
| Tri | `sort` range dans une liste les faces qui portent une surface ; `light` les éclaire, un fil par face ; `gather` s'occupe des rares faces qu'aucune sonde ne voit, dix fois plus chères que les autres. L'air n'est marqué que lorsque sa matière change |
| Faces sans sonde | Six rayons, toujours les mêmes : quand ni le décor ni la vue ne changent, elles ne les relancent qu'une fois sur quatre et gardent leur lumière indirecte entre-temps. Soleil et lampes restent recalculés à chaque passage, et tout l'est après un changement. Au lac, sur processeur, ces faces prenaient 60 % de ce qui restait |
| Même résultat | Le tri donne les mêmes valeurs qu'avant, chiffre pour chiffre (`tests/lueur.rs`, `tests/sylve_lueur.rs`). Avec les faces sans sonde qui se relaient, l'écart reste sous 0,05 % |
| Captures | L'ordre de la liste change d'un calcul à l'autre. En qualité haute, deux captures de suite différaient alors de quelques pixels, d'un niveau (`tests/captures.rs`, rendu logiciel) : sans doute des rayons qui tombent sur deux murs confondus, départagés selon leurs voisins. Une image isolée éclaire donc ses faces dans un ordre fixe, sans liste (`light_still`, créé à la première capture) |
| Mémoire | 6,8 Mo de listes. Elles tiennent trois faces par voxel, air compris, et 131 072 faces sans sonde ; au-delà, une face attendrait l'image suivante |
| Mesure | PC-THOMAS, lac, qualité moyenne, un seul passage de chaque (essai rapide) : carte 10,81 puis 9,79 ms (-9 %), lumière des surfaces 1,84 puis 0,84 ms, tri compris ; les autres postes ne bougent pas. Un autre passage « après », à 43 ms, est écarté : nuages et ombres, inchangés, y étaient aussi trois à six fois plus lents. L'essai complet (`lueur-faces-utiles`) reste à lire |

## Pas d'éclat au fond de l'eau (2 janvier 2027)

| Sujet | Décision |
|---|---|
| Défaut | Au lac de montagne, des traînées vertes et cyan brillaient sur l'eau près de la rive. Le fond était éclairé comme à l'air libre : le soleil bas y faisait un éclat éblouissant, que l'eau traversée teintait en vert |
| Loi | L'eau a presque l'indice d'un caillou (1,33 contre 1,5) : de face, il reflète 0,4 % de la lumière au lieu de 4 %, et la réfraction empêche une lumière rasante d'arriver au fond |
| Correction | `polish_at` (`pbr.wgsl`) retire aux non-métaux, sous le niveau de l'eau la plus proche, le reflet du soleil et des lampes. Un métal garde le sien. Le reflet du ciel était déjà retiré (`liquid_copy.wgsl`) |
| Reflets faux en moins | En qualité moyenne, la sonde de reflets renvoyait sans doute cet éclat du fond sur le mobilier du quai : des liserés dorés sur un poteau, des chaises, un tonneau. Ils ont disparu, et l'image en qualité haute, dont les reflets sont suivis par des rayons, n'en a jamais eu |
| Limite | Seule l'étendue la plus proche de la caméra compte, et pas un liquide qui coule en suivant le relief |
| Essai | `a_lake_bed_does_not_glare` (`tests/lumiere.rs`) |

## Nuages : ne calculer que ce qui se voit (2 janvier 2027)

Au lac de montagne en qualité moyenne, les nuages étaient le plus gros poste après la scène : 2,4 à 3,1 ms sur une RTX 5070 Ti. Chaque pas dans un nuage cherche sa lumière dans six directions, soit une trentaine de lectures ou plus.

| Sujet | Décision |
|---|---|
| Sous les nuages | S'il ne pleut nulle part, un pas entièrement sous leur base ne lit plus rien : il n'y a que de l'air. La longueur des pas ne change pas, l'image est identique au pixel près |
| Fond d'un nuage | Quand il reste moins d'un quart (`DEEP`) de ce qui est derrière à voir, les pas suivants gardent la lumière du dernier point calculé. L'opacité, elle, reste calculée à chaque pas |
| Face au soleil | Le bord d'un nuage y brille par transparence et change vite : le seuil descend à un vingtième (`DEEP_BACKLIT`). Sans cela, l'écart à contre-jour était cinq fois plus grand |
| Écart | Contre le calcul d'avant, image isolée en 480x270 : 0,02 à 0,26 niveau sur 255 en moyenne selon le ciel. L'image affichée, reprise d'une image à l'autre, s'écarte déjà d'environ 3 niveaux du calcul complet |
| Mesure | PC-THOMAS, lac, qualité moyenne (essai rapide) : nuages 2,67 à 2,86 ms avant, 1,95 à 2,05 ms après, soit un quart à 30 % de moins ; carte 10,60 à 11,25 ms, puis 9,96 et 9,99 ms. Sur les huit images comparées, 0,07 niveau d'écart au plus en moyenne. Qualités basse et haute : essai complet `nuages-legers` à lire |

## Ciel caché par le décor (2 janvier 2027)

Au lac de montagne, montagnes, sapins et maisons cachent la plus grande part du ciel, mais la Voûte en calculait tous les nuages.

| Sujet | Décision |
|---|---|
| Principe | La Voûte passe après la profondeur des objets opaques (`Culling::depth_first`). Une petite passe (`hidden.wgsl`) note, pour chaque rayon de la couche, si un pixel du ciel se voit ; un rayon qui ne sert à aucun pixel visible n'est lancé qu'une image sur huit |
| Pourquoi pas jamais | Essayé : image identique à l'arrêt et en tournant, mais flou de 0,8 niveau en moyenne sur les nuages qui se découvrent quand on passe à 30 m/s devant des immeubles. Avec une image sur huit, l'écart tombe à 0,18 niveau, perdu dans l'écart de 1 niveau que la reprise a déjà avec le calcul complet |
| Marge | Trois rayons autour de ce qui se voit : tout ce qu'un pixel visible peut lire est exact |
| Ciel reflété dans l'eau | Même règle : une image de 32 x 18 points dit où l'on voit peut-être de l'eau (décor plus bas que l'eau la plus haute), avec deux points de marge pour les vagues. Un reflet n'est jamais laissé vide : sans image d'avant, il commence par un ciel sans nuage. Mer agitée, rivières et liquides qui coulent : tout le reflet est calculé, comme avant |
| Ce qui reste calculé en entier | La première image, et le ciel derrière ce que la pré-passe ne dessine pas (terrain volumique, foules, herbe) |
| Mesure | PC-THOMAS, 1920 x 1080, carte entière, avant puis après (reflets compris) : lac bas 6,45 puis 6,22 ms, moyen 11,50 puis 11,19 ms, haut 21,92 puis 21,59 ms, soit 1,5 à 3,5 %. Parking, sans les reflets : 0,2 à 0,5 %, dans le bruit. Images du lac presque identiques (écart moyen sous 0,01 niveau). La passe « profondeur d'abord » (0,49 ms) n'est pas un coût nouveau : elle était comptée dans « scène » |
| Pourquoi si peu | Un rayon sur huit était réparti en damier. Une carte graphique calcule des pixels voisins ensemble : un seul rayon lancé retenait tout son groupe. Le tour passe désormais par carrés de 16 x 16 rayons, pour le même écart d'image au banc ; gain à mesurer sur PC-THOMAS (essai `ciel-cache-carres`) |

## Cordes en tas et câbles cassés (2 janvier 2027)

Des parties jouées au hasard (`crates/editor/tests/melange.rs`) figeaient le jeu dès qu'une corde tombait en tas ou qu'un câble de grue cassait.

| Sujet | Choix | Raison |
|---|---|---|
| Travail d'un sous-pas | Borné à un million de produits de blocs ; au-delà, trois passages par pas et plus aucun pas refait | Un tas n'a pas d'équilibre à trouver. La borne est comptée, pas chronométrée : même résultat sur toutes les machines. |
| Contacts d'un tas | Au-delà de 800, un seul par couple de bouts de corde de quatre rayons, six au plus autour d'un brin | Il n'y a pas la place pour plus. Les nœuds restent sous ce nombre et ne changent pas. |
| Tas posé | S'endort quand son milieu n'a pas bougé de 5 cm en 1,5 s, même si des brins s'agitent encore | L'agitation vient du calcul, pas du mouvement. Une vraie secousse le réveille. |
| Corde trop étirée | Casse d'après la place de ses points, au double de l'allongement de rupture | Un pas loin de l'équilibre ne dit pas la vraie tension, et la rupture attendait un pas juste qui ne venait jamais. |
| Corde incassable trop étirée | Tire trois fois le poids de son objet, pas plus | Sa raideur entière lançait l'objet à des centaines de mètres par seconde. |
| Vitesse donnée par une corde | 150 m/s au plus | Au-dessus de ce que fouette un câble d'acier qui casse. |
| Corde qui tombe de bout | Coupée juste au-dessus du sol ; le point neuf part de côté aussi vite qu'elle descend, en tournant | Un brin ne résiste pas à la compression : il se repliait sur lui-même. C'est ainsi qu'une vraie corde se love. |
| Brin posé au sol plus court que sa longueur | Il pousse ses bouts de l'effort d'Euler, `π²·EI/L²` | C'est une tige qui a flambé entre deux points. Sans cet effort, la corde posée perdait la moitié de sa longueur. Limité aux brins posés sur un appui : partout, il faisait glisser une corde pendue sur une autre. |
| Nombre impossible dans un composant | Il est borné là où il sert, sans changer la scène | Un système qui panique reste arrêté pour tout le jeu : un seul objet mal réglé touchait tous les autres. L'essai `reglages_absurdes` remplace chaque nombre de chaque composant et le surveille. |
| Eau sur une case de liquide | La pluie et les sources s'arrêtent à 256 m d'épaisseur | La hauteur est un entier : au-delà, les cases voisines pouvaient le faire déborder. Un lac rempli à la main garde sa profondeur. |
| Énergie d'une corde | Au-dessus de 3 m/s en moyenne, elle ne gagne que ce que donnent la pesanteur, le vent, ce qui la tire et ce qu'elle gardait étirée ou pliée | Serrée entre une caisse et le sol, elle fouettait sans fin. |
| Corde arrêtée avant l'équilibre | Si le temps manque, si un objet appuie ou appuyait dessus moins d'une seconde avant, ou si ses brins gardent plus du double de l'énergie disponible, le pas est refait point par point (`Web::fall_back`). Hors d'un tas écrasé, il n'est gardé que s'il détend la corde sans la passer au travers d'une autre | Le calcul interrompu laissait des brins étirés, de 4 J à 2 300 J en quelques millisecondes. Refaire tous les pas incertains faussait les nœuds et le frottement sur un poteau. Sur douze caisses tombées sur leur corde, onze tas se posent en 2 à 5 s, contre six ; le dernier bouge encore à 9 s |
| Changements gardés à l'arrêt du jeu | Les détachements passent d'abord, puis les objets, parents avant enfants, objets créés pendant le jeu compris. Attaché, un objet ne garde que sa place dans son parent | L'essai `essai_hasard` (`SE_SUITES`, `SE_GRAINE`) compare la scène gardée à celle obtenue sans jouer |
| Brin coincé trop long | Dans le calcul de secours, il rend la moitié de ce qui le tend à chaque pas ; un brin replié ne se tasse pas plus que 10 % | Il gardait sa tension pour toujours : 96 000 N sur une corde qui casse à 25 000. Sur 20 chutes de caisse, 14 finissaient avec une tension impossible, aucune maintenant. Un tas met parfois un peu plus longtemps à s'arrêter. |
| Objet fondu par sa teinte | Il est trié, ombré et traversé par les rayons comme un objet transparent | Dessiné avec les opaques, il écrivait sa profondeur avant que le décor derrière lui soit là. |
| Dessin sur une profondeur déjà faite | Sans mélange de couleurs | L'alpha d'un métal porte une marque au-dessus de 1 : mélangé, il retirait de la lumière. |
| Écran demandé par un script | Sans nouvelle du script pendant 60 s, une fois le reste prêt, il propose de continuer | Un script arrêté sur une erreur laissait le joueur devant l'écran |
| Corde posée dans le sol | Remonte à 0,5 m/s | Elle en jaillissait à 30 m/s. |
| Sol sec et plat au bord de la mer | Une vague s'y éteint en 4 m, contre 200 m sur une plage en pente, et le sol boit les trois derniers centimètres | Rien ne fait redescendre l'eau : elle s'étale. Sans cela, un film couvrait toute une île posée au niveau de la mer. |

## Rémanence : ne recalculer que ce qui a changé (1er janvier 2027)

Le rendu relisait, triait et comparait tous les objets à chaque image, même immobiles. Il garde maintenant ce qu'il en a déduit.

| Sujet | Décision | Raison |
|---|---|---|
| Liste des objets | `InstanceList` remplace `Vec<ModelInstance>` et note chaque place écrite. **Toute écriture passe par elle** ; un lecteur compare seulement les places notées depuis sa dernière lecture (`Unchanged`) | Comparer 200 000 objets coûte autant que les relire. Sans `Unchanged`, le rendu relit tout, comme avant. |
| Preuve | En debug, chaque image est refaite en entier et comparée (`Steady::verify`) ; `tests/remanence.rs` compare deux rendus au pixel près sur une suite de changements | Un oubli de mise à jour se verrait par un objet figé, rare et difficile à reproduire. |
| Objets remuants | Un objet qui a bougé depuis moins de 600 images reste hors du carré fusionné de son quartier | Avant, il défaisait le carré à chaque image : tout le quartier était redessiné objet par objet. Conséquence acceptée : au loin, le décor autour d'un objet mobile est la version fusionnée, celle qu'on voit quand rien ne bouge. |
| Carré réparé | Un objet qui quitte un carré fusionné y est effacé (ses sommets ramenés en un point), un objet qui arrive est dessiné à part ; nouvelle fusion au calme, ou quand un quart du maillage est effacé | Défaire le carré coûtait une cinquantaine d'images lentes quand 500 objets démarraient ensemble. Le contenu est suivi par empreinte : un changement inconnu défait le carré comme avant. `tests/remanence.rs` compare un carré réparé à un carré neuf. |
| Objet supprimé ou créé | Une suppression laisse une place vide (`ModelInstance::ABSENT`), une création reprend la sienne ; la liste est refaite quand il y a trop de places vides | Décaler la liste obligeait à tout relire. L'ordre de dessin ne change pas. |
| Images intermédiaires | La copie rendue au tick suivant est rattrapée (`InstanceList::follow`) au lieu d'être recopiée ; seules les entités qui ont changé de place passent par une table (`Origins`) | La copie de 200 000 objets coûtait plus que leur lecture. |

Mesures sur le PC fixe (RTX 5070 Ti, 1080p, « haute », médiane des passages valides, avant la réparation des carrés) :

| Temps par image | Avant | Après |
|---|---|---|
| Ville de 200 000 objets, 500 en mouvement | 64,4 ms | 8,9 ms |
| Même ville, rien ne bouge | 11,0 ms | 7,7 ms |
| Ville RP, midi | 25,4 ms | 21,5 ms |
| Course (temps de la carte graphique) | 9,3 ms | inchangé |

Images avant et après : au plus un niveau sur 255 d'écart sur la course, aucun sur la ville immobile ; avec 500 objets en mouvement, 0,24 % des pixels changent, de 17 niveaux au plus.

Ce que la réparation des carrés ajoute, quand 500 objets démarrent ensemble dans la même ville (même PC, médiane de 3 passages) :

| Mesure | Carrés défaits | Carrés réparés |
|---|---|---|
| Image médiane | 8,8 ms | 8,8 ms |
| 99ᵉ centile | 56,8 ms | 10,6 ms |
| Pire image | 69,4 ms | 22,0 ms |
| Images lentes | 51 | 1 |

L'image finale est la même à 3 niveaux sur 255 près, sur 0,06 % des pixels. La ville RP ne change pas (21,3 ms, pire image vers 37 ms) : ses à-coups viennent d'ailleurs.

## Boîte noire (phase 228) — 2027-01-01

| Sujet | Décision | Raison |
|---|---|---|
| Quand enregistrer | Toujours, dans la fenêtre de l'éditeur ; dans un jeu lancé seul, seulement avec `--mcp` | On ne sait qu'après coup qu'une partie a ramé. Un joueur n'a rien demandé : son jeu n'écrit rien. |
| Cadence | Une mesure toutes les 0,5 s, le contenu de la mémoire toutes les 5 s, et chaque image longue à part | Une moyenne cacherait les à-coups ; une ligne par image ferait de gros fichiers. |
| Où va le travail | Lecture de la machine et écriture du fichier sur un fil à part | Lire la charge du système peut prendre plusieurs millisecondes. |
| Format | `.seblackbox` : une ligne JSON par élément, écrite au fil de la partie | Lisible par une personne et par une IA. Après un plantage, seule la dernière ligne peut manquer. |
| Fichiers gardés | Les 20 dernières parties, dans `.simpleengine/boite-noire` du projet. L'édition, jeu arrêté, reste en mémoire | Assez pour comparer sans remplir le disque. |
| Dépendance | `sysinfo` 0.40, en Rust, licence MIT | Processeur, RAM et carte graphique sous Windows, Linux et macOS sans code `unsafe` chez nous. Elle amène `winapi` et ses deux paquets MinGW, inscrits dans `docs/briques-non-rust.toml` : notre compilation par MSVC ne les lie pas. |
| Valeur absente | Dite « non mesuré » | Certains pilotes ne donnent ni charge ni mémoire vidéo. |
| Mémoire non nommée | Séparée en deux : ce qu'occupait le moteur à l'ouverture, et « non détaillé », apparu depuis ; le nombre de shaders compilés est donné à côté, sans Mo | La seconde seule peut révéler une fuite. Le pilote ne dit pas ce qu'il garde : compter la montée pendant une compilation attribuait aux shaders ce qui venait des images de travail. |
| Mémoire vidéo d'une puce intégrée | Comptée aussi dans la mémoire vive | Elle est prise sur la même mémoire, et le système la compte au programme. |

## Le jeu sur un deuxième écran, changements pendant la partie (2 janvier 2027)

| Sujet | Choix | Raison |
|---|---|---|
| Où le jeu s'affiche | Dans la scène (par défaut), à côté, ou dans sa fenêtre | Rien ne change pour qui a un seul écran. Le choix est gardé sur l'ordinateur, pas dans le projet. |
| Première ouverture de la fenêtre | Agrandie sur l'autre écran s'il existe, sinon décalée devant l'éditeur | C'est l'usage attendu avec deux écrans. Une place sur un écran débranché est oubliée. |
| Fermer la fenêtre du jeu | Arrête la partie | Un jeu qui continue sans fenêtre perdrait un débutant. |
| Changements faits pendant la partie | La scène revient à son état de départ, puis une liste propose de garder ou d'abandonner | Un essai ne doit jamais abîmer la scène, et un bon réglage ne doit pas être refait à la main. |
| Ce qui est gardé | Seulement les champs touchés par la personne, à leur valeur finale, en un seul pas annulable | Ce que la physique ou un script a changé sur le même objet n'est pas un choix de la personne. |
| Changements d'une IA | Dans la liste, non cochés | Une IA fait des essais pendant la partie ; la personne décide. |
| Objet tenu à la souris | Vitesse nulle, remis en place à chaque tick | Sinon la gravité le tire pendant qu'on le déplace. |
| Vue de la scène quand le jeu est ailleurs | Environ 30 images par seconde | Le jeu garde l'essentiel de la machine. Course de Dernier Virage sur la RTX 5070 Ti : 73 images par seconde dans sa fenêtre (1920 × 1009, écran à 75 Hz) avec la scène à côté, carte à 90 % ; 60 dans la scène seule (1963 × 738, écran à 60 Hz), carte à 53 %. |
| Bouton « Jouer » | Largeur fixe, « Un pas » après « Arrêter » | « Arrêter » glissait sous la souris au lancement, et un clic tombait sur « Pause ». |
| Souris d'un jeu qui vise, dans sa fenêtre | Prise au premier clic, pas au lancement | La fenêtre s'ouvre sur l'autre écran pendant que la souris est dans l'éditeur. |
| Synchronisation verticale | Sur la fenêtre du jeu seulement | Attendre deux écrans à chaque image diviserait la cadence. |
| Mémoire de la vue du jeu | Libérée deux minutes après l'arrêt | Relancer aussitôt reste immédiat. |

## Jeu caché, envois du serveur et rang des fils (1ᵉʳ janvier 2027)

| Sujet | Choix | Raison |
|---|---|---|
| Fenêtre réduite ou cachée | 50 tours par seconde, aucune image ; l'éditeur en garde une par seconde | La boucle n'attendait plus l'écran et tournait à vide. Logique à 20 Hz et réseau tiennent sans retard à ce rythme. |
| Jamais au repos | Pendant un chargement, le réglage automatique, une capture, ou si un panneau détaché de l'éditeur se voit | Ils ont besoin d'images. |
| Limites | Une fenêtre couverte par une autre se détecte sous macOS et X11, pas sous Windows ni Wayland : seule la fenêtre réduite compte sous Windows | winit ne le dit pas, et `unsafe` est interdit. |
| Envois du serveur | Lots remis au fil `se-envoi` ; moins de 16 paquets partent tout de suite | Réveiller un fil coûterait plus que quelques envois. |
| `rustix` 1.1 (Linux), `thread-priority` 3.1 (Windows) | Deux dépendances en Rust ; `rustix` était déjà dans l'arbre | Elles donnent `sendmmsg` et le rang d'un fil sans `unsafe` chez nous. |
| Rang des fils | Image et tick un cran au-dessus, chargements un cran au-dessous, jamais « temps réel » | Un fil « temps réel » peut bloquer la souris ou le son. Mesuré sur le PC fixe, tous les cœurs occupés : image de 16,3 à 4,1 ms, chargements 20 % de travail en moins dans le même temps. |

## Ouverture et mémoire (2 janvier 2027)

| Sujet | Décision | Raison |
|---|---|---|
| Lecture directe des gros fichiers (`mmap`) | Écartée | Elle demande du code `unsafe`, interdit ici, et le plus gros modèle des démos fait 24 Mo : la copie évitée ne se verrait pas. Le temps partait dans le calcul, maintenant gardé sur le disque, et dans la relecture de l'archive du jeu, supprimée. |
| Reconnaître une archive | Taille, date et empreinte du dernier Mo | La fin d'un zip porte la somme de contrôle de chaque fichier : un contenu changé se voit même à taille et date égales. Au moindre écart, l'archive est relue en entier. |
| Compression des images | D'office, en arrière-plan, gardée si elle est fidèle (38 dB au moins) | Aucun réglage pour un débutant. La première partie s'ouvre avec les images d'origine et s'allège pendant qu'on joue. |
| Ordre des triangles | Essayé, puis retiré | 38 à 42 % de sommets calculés en moins, mais aucun gain net sur la RTX 5070 Ti : de 1,3 % plus lent à 0,4 % plus rapide selon la scène. |
| Route refaite à l'ouverture d'une course | L'ancienne reste sur le disque tant qu'une scène ou un objet prêt à poser la demande | L'effacer avant l'enregistrement laissait le jeu sans route si la personne fermait sans enregistrer. |
| Captures et tests | Attendent tout, sans compression | Une même scène donne la même image d'une machine à l'autre. |
| Première image 3D de l'éditeur | Dessinée hors écran sur un autre fil, avec le ciel, l'eau et les effets de la scène, avant d'être montrée | Leurs shaders se compilaient sur le fil de la fenêtre : 4,6 s de blocage au bord du lac (RTX 5070 Ti), 0,27 s depuis. Un jeu le faisait déjà derrière son écran d'attente. |
| Vue 3D de l'éditeur | Vide tant que les shaders du décor manquent | Une interface qui répond tout de suite vaut mieux qu'une fenêtre figée. |
| Budget de mémoire vidéo dépassé | Un modèle vu est envoyé quand même, à la taille de texture que l'écran demande | Un objet absent est pire qu'un dépassement, que le pilote absorbe. |

## Ombres par carrés et textures utiles (2 janvier 2027)

Les chiffres viennent d'un rendu sur processeur, sans carte graphique.

| Sujet | Décision | Raison |
|---|---|---|
| Ombres virtuelles | Cartes d'ombre actuelles, découpées en carrés de 64 texels gardés d'une image à l'autre | Une vraie carte virtuelle demande de relire le GPU et d'indexer chaque lecture d'ombre. Ici, le shader ne change presque pas, et la course de Dernier Virage redessine 1 carte par image au lieu de 3 ou 4. |
| Modèles dans les ombres | Une forme à part, pièces soudées, à un texel près au plus | Les niveaux de détail de l'image gardent les coutures des textures : ceux des voitures étaient inutilisables, et chacune pesait 119 000 triangles dans chaque carte. |
| Grands maillages | Triangles rangés par cases dans un second tampon d'indices | L'ordre d'origine sert à l'image et aux rayons. Le second coûte 12 octets par triangle, pour les seuls maillages de plus de 30 m et de 8 192 triangles. |
| Soleil qui tourne | La direction des cartes avance par pas de 0,03° à 0,14° selon la cascade | Une ombre avance d'un centimètre par pas au plus près. Moins d'un quart des cartes est refait, sans à-coup commun. |
| Textures virtuelles | Par image entière et non par morceaux | Mesurer les pixels d'image par mètre suffit : l'écran n'a besoin que de 186 des 785 Mo de la vallée. Découper chaque image ajouterait une lecture indirecte à chaque pixel, et ne servirait qu'aux très grandes textures uniques. |
| Quand réduire une texture | Seulement si la mémoire manque | Sinon, tout garder évite un envoi quand on s'approche. |

## Montrer ce que le moteur dessine (1er janvier 2027)

| Sujet | Choix | Raison |
|---|---|---|
| Le tri montré | Refait à part pour la caméra observée, avec la même grille, les mêmes seuils et le même test d'occlusion | L'image du jeu ne change pas et ne coûte rien de plus quand la vue est fermée. Un test compare le bilan aux compteurs de l'image. |
| Deux présentations | « En couleurs » (rouge hors du champ, jaune caché, violet trop petit) et « Retirés » | La première explique pourquoi, la seconde montre ce qui reste. |
| Caméra observée | Figée, ou celle du jeu suivie en direct | Figée pour regarder en détail, suivie pour voir la ville apparaître et disparaître. |
| Pendant une partie | La souris est à la vue, le clavier reste au jeu, sauf si le jeu tient la souris | On peut conduire et regarder le tri en même temps. |
| Ce qui n'est pas compté | Foules, essaims, herbe, géométrie Maille et fusions lointaines | Ils ont leur propre tri sur la carte graphique. La végétation massive suit la caméra observée en mode « Retirés ». |
| Ombres | En mode « Retirés », l'ombre d'un objet retiré disparaît aussi | Le jeu, lui, garde l'ombre d'un objet hors du champ quand elle se voit. |
| Occlusion en pause | Le bilan la montre toujours | Le moteur la suspend quand elle cache moins de 10 % des objets : le jeu peut alors en dessiner un peu plus que le bilan. |

## Serveur compilé d'après de vraies parties (2 janvier 2027)

Mesuré sur le PC fixe, même code : tick de la ville de la démo de 1,66 à 1,50 ms, foule et caisses de 1,51 à 1,42 ms. L'empreinte de l'état est la même à chaque tick, sur 200 ticks (sous Linux). Serveur entier sous Linux, avec ses envois : ville 6,8 à 5,8 ms, village 3D et 60 bots 3,8 à 3,2, carte 2D et 200 bots 3,1 à 2,4.

| Sujet | Choix | Raison |
|---|---|---|
| Ce qui est compilé ainsi | Le serveur livré, Windows et Linux | Le profil vient de parties sans fenêtre. Dans le jeu et l'éditeur, le code jamais vu passerait pour rare et serait ralenti. |
| Le profil | Refait à chaque version par `scripts/serveur-guide.sh`, jamais dans le dépôt | Il vieillit avec le code, pèse 11 Mo et ne sert qu'au système qui l'a fait. |
| Où | Un job à part de `release.yml`, sur les machines de GitHub | Deux compilations complètes : environ une heure de plus avant la publication. |
| Échec de ce job | La version part avec le serveur compilé normalement | Un gain de vitesse ne doit pas bloquer une publication. |

## Vue qui suit la souris sans attendre la logique (1er janvier 2027)

La logique avance vingt fois par seconde et l'image montre un instant entre les deux derniers ticks : la vue avait donc un tick entier de retard sur la souris, 50 ms, quelle que soit la cadence d'images.

| Sujet | Choix | Raison |
|---|---|---|
| Ce qui est corrigé | L'orientation seule, juste avant de lire la scène ; la place de la caméra reste interpolée | Le regard ne dépend que du joueur, on sait d'avance ce que le tick suivant en fera. La place dépend des murs et de la physique. |
| Où vit la correction | `ShownPose`, la pose montrée | La simulation ne change pas d'un bit : rejeu, sauvegardes et scripts lisent la même caméra. |
| Redresser l'image finie (« reprojection tardive ») | Écarté | Elle décale une image déjà calculée : bords vides à remplir, reflets et arme faux. Recalculer la caméra avant le dessin donne une image exacte. |
| Caméra d'un script | Composant `CameraLook`, à poser par l'auteur du jeu | Le moteur ne peut pas deviner quelles actions tournent une caméra. S'il se trompe trois ticks de suite, il cesse d'anticiper. |
| Ticks longs | Le geste est montré avec le retard de l'affichage | Pendant un long tick, les images suivent un mouvement passé pour rester régulières ; un regard sans retard y avancerait par à-coups. |
| Véhicule | Pas de correction | La caméra suit la voiture, pas la souris. |
| Attente de l'écran | Avant de lire les entrées (`wait_surface`) | Attendre une fois l'image calculée montrait un geste plus vieux de toute l'attente. |

## Images créées entre deux vraies (2 janvier 2027)

Le moteur peut ajouter une image calculée entre deux vraies (`set_frame_pacing`, `created_frames`). C'est une option, coupée par défaut : le mouvement est plus fluide, mais la vue termine son geste jusqu'à une image plus tard.

| Sujet | Choix | Raison |
|---|---|---|
| Compteur | Les images créées ne comptent jamais dans les FPS, elles sont écrites à part | Elles ne rendent pas le jeu plus rapide. |
| Calcul | Chaque pixel des deux vraies images est envoyé au milieu, avec les vitesses déjà calculées pour l'anticrénelage et la profondeur | Pas de réseau de neurones ni de code d'un fabricant : marche sur toutes les cartes. Moins de 0,5 % de pixels nettement faux, contre 5 à 7 % pour un mélange. |
| Interface | Dessinée nette sur les deux images | La déformer avec la scène brouillerait les textes. |
| Espacement | Le calcul de l'image suivante part en deux moitiés, la vraie image est présentée entre les deux | Une carte graphique affiche dans l'ordre du travail reçu. Attendre la bonne heure ne suffit pas : la vraie image sortait collée à la suivante (irrégularité 84 %, 4 % ensuite). |
| Carte déjà au maximum | La vraie image part dès que la première moitié va finir, même avant l'heure idéale | Attendre l'heure laissait la carte sans travail 11 ms par image : sur le lac, les vraies images tombaient de 21 à 15 par seconde. Un espacement moins régulier vaut mieux que des vraies images perdues. |
| Où couper l'image | À la fin de la passe la plus proche de la moitié parmi celles où l'image peut être coupée, ou à la suivante si elle manque | Certaines vues avaient leur moitié dans l'eau ou les rayons, où la coupure n'est pas possible : l'image partait entière après l'attente, et le lac tombait de 31 à 18 vraies images par seconde. |
| Quand | Seulement si l'écran a la place de deux images par vraie image | À 50 images par seconde sur un écran à 60 Hz, le jeu tomberait à 30 vraies images. |
| Écran partagé, casque, navigateur | Pas d'image créée | Plusieurs vues, ou un affichage que le moteur ne règle pas. |
| Coupe, caméra qui saute | Pas d'image créée pour cette paire | Rien ne relie les deux images. |

## Mémoire des surfaces : pas dans cette forme (2 janvier 2027)

Chaque point du décor immobile gardait la lumière de ses lampes et de ses rebonds, retrouvée à l'image suivante. Mesures sur PC-THOMAS (RTX 5070 Ti, 1080p, qualité haute), code gardé sur la branche `perf/memoire-des-surfaces`.

| Sujet | Choix | Raison |
|---|---|---|
| Garder la lumière point par point | Non retenu | 66 à 78 % des points sont repris, sans aucun gain : parking 20,09 ms sans et 20,03 avec, course 9,05 et 9,30, lac 21,57 et 22,12. |
| Recalculer à part les seuls points qui en ont besoin | Pas maintenant | Éviter le calcul d'un point sur deux ne rapporte rien s'ils sont dispersés, et 7 % s'ils sont réunis par carreaux de 8 × 8. Il faudrait séparer la lumière du dessin des objets, un gros chantier dont le gain n'est pas prouvé. |
| Où chercher | Le coût des lampes | Les lampes gratuites partout feraient gagner 42 % au parking, les rebonds 4 %. |

## Lumière ultra : un cœur libre ne prend pas le pixel suivant (2 janvier 2027)

| Sujet | Décision | Raison |
|---|---|---|
| Idée essayée | Dans le calcul des rayons d'ultra, un cœur de la carte dont le chemin est fini passe au pixel suivant au lieu d'attendre ses voisins. Deux formes : « relais », chacun pour soi, et « groupes », servis ensemble avec les sous-groupes de wgpu 30 | De 34 à 61 % du temps des cœurs était compté comme perdu à attendre. L'image restait identique au pixel près |
| Résultat (RTX 5070 Ti, essai court) | Retirée | Rayons, en ms, avant / relais / groupes : verre 3,6 / 43 / 5,3 ; pièce fermée 2,6 / 39 / 3,7 ; rue mouillée la nuit 4,8 / 63 à 80 / 8,3 ; extérieur au soleil 0,7 / 5,1 / 0,9 à 3,4 ; salle aux lampes 3,6 / 62 / 6,4. « Avant » n'a qu'un passage, les deux autres en ont deux |
| À retenir | Un temps d'attente compté en tours de boucle ne prédit pas un gain | La cause du ralentissement n'a pas été cherchée. Toute nouvelle forme passe d'abord par un essai court sur la vraie carte |
