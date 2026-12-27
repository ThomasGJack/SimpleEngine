//! Liste des outils MCP : nom, description, schéma des arguments, permission requise.
//!
//! Un outil = une action simple (voir `CLAUDE.md`, section 8).

use serde_json::{Value, json};

use crate::{Permission, ToolHints};

/// Définition d'un outil.
#[derive(Debug, Clone)]
pub struct ToolDef {
    /// Nom de l'outil.
    pub name: &'static str,
    /// Description pour l'IA.
    pub description: &'static str,
    /// Schéma JSON des arguments.
    pub schema: Value,
    /// Permission nécessaire.
    pub permission: Permission,
    /// Ce que l'outil change : annotations MCP.
    pub hints: ToolHints,
}

pub(crate) fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

fn id_prop() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "ID stable de l'entité" })
}

/// Tous les outils, dans l'ordre d'affichage.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes, Scripts};
    let mut defs = vec![
        ToolDef {
            name: "create_entity",
            description: "Crée une entité. `name` : son nom. `components` associe un nom de composant (Name, Transform, Sprite, Script…) à sa valeur JSON, ex. {\"Name\": \"balle\", \"Transform\": {\"translation\": [0, 0]}, \"Sprite\": {\"image\": \"test/smiley_16.png\", \"size\": [1, 1]}}. Une couleur s'écrit \"#3366cc\", \"bleu\" ou [r, g, b, a] en lumière linéaire. Repère : Y vers le haut, 1 unité = 1 m. En 3D : {\"Transform3d\": {\"translation\": [x, y, z], \"rotation\": [degrés X, Y, Z], \"scale\": [1, 1, 1]}, \"Model3d\": {\"model\": \"models/x.glb\"}} ; une scène 3D a aussi une entité {\"Camera3d\": {\"fov\": 50, \"target\": [x, y, z]}} (placée par son Transform3d) et une {\"DirectionalLight\": {\"direction\": [x, y, z], \"intensity\": 3}}. Lumière ponctuelle (torche, lampe ; position du Transform3d) : {\"PointLight\": {\"color\": [1, 0.8, 0.55], \"intensity\": 8, \"range\": 8, \"shadows\": true}} ; sonde de réflexion : {\"ReflectionProbe\": {}} ; cycle jour / nuit : outil set_time_of_day. Animer un modèle à squelette : {\"Animator\": {\"clip\": \"marche\", \"speed\": 1}} (clips listés par inspect_model). Renvoie l'ID. Annulable.",
            schema: object(
                json!({ "name": { "type": "string" }, "components": { "type": "object", "description": "Composants par nom" } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "delete_entity",
            description: "Supprime une entité et toutes celles qui lui sont attachées. `keep_children: true` détache d'abord les enfants directs, qui restent en place. Demande `confirm: true` (suppression). Annulable.",
            schema: object(
                json!({ "id": id_prop(), "keep_children": { "type": "boolean" }, "confirm": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "attach_entity",
            description: "Attache une entité à une autre : `id` suit alors `parent` (roue → voiture, phare → voiture, chapeau → personnage). Sans `local`, elle reste là où elle est ; `local` la place dans le repère du parent ({\"translation\": [x, y, z], \"rotation\": [degrés], \"scale\": [1, 1, 1]} en 3D, {\"translation\": [x, y]} en 2D). Rappeler l'outil avec un autre `local` la déplace (faire tourner une roue). Les enfants sont sauvegardés, répliqués et supprimés avec leur parent. Son Transform / Transform3d reste sa position dans le monde. Annulable.",
            schema: object(
                json!({ "id": id_prop(), "parent": id_prop(), "local": { "type": "object" } }),
                &["id", "parent"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "detach_entity",
            description: "Détache une entité de son parent ; elle reste où elle est dans le monde. Annulable.",
            schema: object(json!({ "id": id_prop() }), &["id"]),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "get_hierarchy",
            description: "Arbre des objets attachés : pour chaque entité, son ID, son nom, sa place dans le repère du parent (`local`) et ses `children`. `id` : seulement cette entité et ses enfants ; sans `id` : toutes les entités qui ont des enfants (200 racines au plus).",
            schema: object(json!({ "id": id_prop() }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_component",
            description: "Ajoute ou remplace un composant d'une entité (valeur JSON complète). Annulable.",
            schema: object(
                json!({ "id": id_prop(), "name": { "type": "string" }, "value": {} }),
                &["id", "name", "value"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "get_component",
            description: "Lit un composant d'une entité, ou tous ses composants si `name` est absent.",
            schema: object(
                json!({ "id": id_prop(), "name": { "type": "string" } }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "query_entities",
            description: "Liste les entités (ID, nom, composants). Filtres facultatifs : `with` (composants requis), `name_contains`. Par ordre d'ID, 200 par page (`limit`, 1000 au plus) ; s'il en reste, `next.after` est à redonner dans `after` pour la page suivante. `total` compte toutes les entités trouvées.",
            schema: object(
                json!({
                    "with": { "type": "array", "items": { "type": "string" } },
                    "name_contains": { "type": "string" },
                    "after": { "type": "integer", "minimum": 0, "description": "Commence après cet ID (`next.after` de la page précédente)" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 1000, "description": "Entités par page (200 par défaut)" }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "load_scene",
            description: "Remplace la scène par un fichier .sescene (chemin relatif au dossier assets, ex. scenes/demo.sescene). Annulable d'un bloc.",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "save_scene",
            description: "Enregistre la scène. Dans l'éditeur, sans `path` : dans son propre fichier, comme Ctrl+S. `path` : fichier .sescene relatif au dossier assets ; écraser un autre fichier que celui de la scène ouverte demande `confirm: true`.",
            schema: object(
                json!({ "path": { "type": "string" }, "confirm": { "type": "boolean" } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "undo",
            description: "Annule la dernière commande (de l'IA ou de l'éditeur).",
            schema: object(json!({}), &[]),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "redo",
            description: "Rétablit la dernière commande annulée.",
            schema: object(json!({}), &[]),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "run",
            description: "Lance la simulation (logique à pas fixe, scripts). `speed` règle la vitesse du jeu en solo : 1 normale, 0.5 deux fois plus lente, 0.1 dix fois ; les calculs restent les mêmes, seul leur rythme change.",
            schema: object(
                json!({ "speed": { "type": "number", "minimum": 0.01, "maximum": 4 } }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "pause",
            description: "Met la simulation en pause.",
            schema: object(json!({}), &[]),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "step",
            description: "En pause : exécute exactement `n` ticks logiques (défaut 1, max 10000) puis rend la main.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": 10000 } }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "screenshot",
            description: "Capture d'écran PNG de la scène. 2D : par défaut cadre toutes les entités ; sinon `center` [x, y] et `view_height` en mètres. 3D (scène avec Model3d ou Camera3d) : vue de la Camera3d de la scène, ou point de vue libre sans modifier la scène avec `eye` [x, y, z] (position de l'œil) et `look_at` [x, y, z] (point regardé). Taille par défaut 960×540. `color_vision` (protanopia, deuteranopia, tritanopia, grayscale) simule ce que voit une personne daltonienne.",
            schema: object(
                json!({
                    "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                    "height": { "type": "integer", "minimum": 16, "maximum": 4096 },
                    "center": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "view_height": { "type": "number", "exclusiveMinimum": 0 },
                    "eye": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "look_at": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "color_vision": { "type": "string", "enum": ["none", "protanopia", "deuteranopia", "tritanopia", "grayscale"], "description": "Simule une vision daltonienne sur la capture (vérifier qu'un jeu reste lisible)" }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_logs",
            description: "Messages des scripts (erreurs avec fichier + ligne) et journal des commandes. `since` : numéro du dernier message déjà lu ; `limit` (défaut 100).",
            schema: object(
                json!({ "since": { "type": "integer", "minimum": 0 }, "limit": { "type": "integer", "minimum": 1 } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_tick_profile",
            description: "Profil CPU du tick logique (phase 98) : durée du tick (dernier, moyenne, p95, max sur les 100 derniers ticks) face au budget du pas fixe, puis chaque étape dans l'ordre d'exécution (systèmes : navigation, physique, scripts, animation…) avec sa part du tick. `ecs_ms` et `ecs_share` : temps et part de l'ECS autour des systèmes (lancement, conditions, commandes ; le parcours des objets reste compté dans les étapes). `top` : ne garder que les N étapes les plus chères. Lecture seule ; pour trouver ce qui ralentit la logique avant d'optimiser.",
            schema: object(json!({ "top": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "sim_lod_config",
            description: "LOD de simulation (phase 99) : lit ou change les réglages (sans argument : lecture). Les entités qui portent le composant {\"SimLod\": {}} sont simulées selon leur distance au joueur le plus proche (composant SimViewer, ajouté aux joueurs réseau) : 20 Hz en deçà de `near` m, 10 Hz en deçà de `mid`, 5 Hz en deçà de `far`, 1 Hz en deçà de `freeze`, gelées au-delà ; elles rattrapent le temps écoulé à chaque passage (navigation, animation, véhicules, mini vies). `enabled: false` : tout à pleine fréquence. Renvoie les réglages et la répartition du dernier tick.",
            schema: object(
                json!({
                    "enabled": { "type": "boolean" },
                    "near": { "type": "number", "minimum": 0 },
                    "mid": { "type": "number", "minimum": 0 },
                    "far": { "type": "number", "minimum": 0 },
                    "freeze": { "type": "number", "minimum": 0 },
                    "slow_period": { "type": "integer", "minimum": 1 },
                    "reassign_every": { "type": "integer", "minimum": 1 },
                    "max_catch_up": { "type": "integer", "minimum": 1 },
                    "freeze_without_viewers": { "type": "boolean" },
                    "cell": { "type": "number", "minimum": 1 }
                }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "get_memory_report",
            description: "Mémoire de l'ECS (phase 101) : octets occupés par chaque type de composant (entités × taille), du plus gros au plus petit, nombre d'entités, d'archétypes et de ressources ; plus les allocations du dernier tick quand un allocateur compteur est branché. `top` : ne garder que les N composants les plus gourmands. Lecture seule ; pour voir ce qui remplit la mémoire avant d'optimiser.",
            schema: object(json!({ "top": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "script_budget",
            description: "Phase 102 : temps des scripts Luau — par fichier : appels au dernier tick, µs du dernier tick, moyenne, pire appel, ticks au-dessus du budget (2 ms par fichier, 5 ms pour tous par défaut) ; compilation native active ou non ; compteurs du cache de bytecode.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "write_script",
            description: "Écrit un script Luau (chemin relatif au dossier scripts, extension .luau), vérifie sa syntaxe puis le recharge à chaud. Écraser un script existant demande `confirm: true`. Le ciel, l'eau, les voitures, les foules, le feu… sont déjà dans le moteur : lire tech_guide avant de les coder. Un script attaché à une entité par le composant {\"Script\": {\"path\": \"x.luau\"}} (plusieurs : \"more\": [\"y.luau\"]) définit `function on_tick(self: number, dt: number)` et, s'il en a besoin, `on_start(self)`, `on_enter(self, other)` / `on_exit(self, other)` (composant Zone : {\"size\": [4, 3, 4]}), `on_contact(self, other)` / `on_contact_end(self, other)` (colliders), `on_click(self, button, by)`, `on_player_join(self, player, name)` / `on_player_leave(self, player, name)`. Attendre : timer.after(secondes, \"fonction\", donnée?), timer.every, timer.cancel ; parler à un autre script : message.on(nom, \"fonction\"), message.send(id, nom, donnée?), message.broadcast(nom, donnée?) ; zone.inside(id)/count(id). La fonction est désignée par son nom (globale, sans `local`) : tout survit au rechargement. API : entity.get/set/patch/create/delete/exists, world.query/tick, input.pressed/just_pressed/just_released/value/axis(action, joueur?) (actions d'input.toml, clavier, souris et manette), input.motion(négatif, positif) (visée en degrés), input.mouse_position() (point du monde 2D sous la souris, ou nil), input.set_context(nom) et input.key_down(touche), audio.play(bus, chemin)/music(chemin)/stop_music()/set_volume(bus, v) (bus : music, effects, ui, voice, ambience, radio, ou un bus créé avec set_audio_bus)/set_mix(mixage) (game, menu, pause, cinematic…), i18n.t(clé, {arguments})/language()/set_language(code), log.info/warn/error.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "source": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "source"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "reload_script",
            description: "Recharge un script depuis le disque.",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "push_assets",
            description: "Publie les assets modifiés (PNG, OGG…) vers les clients connectés : recalcule le manifeste (hash par fichier) du dossier assets, et les clients téléchargent en arrière-plan ce qui a changé puis l'affichent sans redémarrer. Renvoie la révision et les fichiers ajoutés / modifiés / supprimés.",
            schema: object(json!({}), &[]),
            permission: Scenes,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "inspect_model",
            description: "Décrit un modèle 3D .glb (chemin relatif au dossier assets) : taille en mètres, maillages, matériaux (`material_details` : cartes affichées parmi couleur, relief, rugosité et métal, occlusion, émission ; vernis, transmission, découpe ; `hollow` : vrai creux, en part du côté de l'image), couleurs de sommets, os et animations (noms et durées, à utiliser dans le composant Animator). `warnings` dit ce que le fichier contient et que le moteur n'affiche pas : à lire après chaque export depuis Blender.",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Read,
            hints: ToolHints::READ,
        },
        crate::model_relief::def(),
        ToolDef {
            name: "build_game",
            description: "Lance le build de distribution du jeu (runtime release sans éditeur ni MCP + data.sepak + scripts steamcmd) en arrière-plan ; rend la main tout de suite, suivre avec build_status. `project` : fichier .seproj du dossier projet (facultatif s'il n'y en a qu'un) ; `out` : dossier de sortie relatif (défaut dist/<exécutable>) ; `steam` : inclure Steamworks (App ID du .seproj, 480 = test) ; `optimize` (défaut true) : pipeline d'assets (assets inutilisés exclus, atlas, textures KTX2, archive zstd ; réglages dans la section [pipeline] du .seproj) ; `platform` (phase 61) : windows, linux, macos (paquet .app) ou steamdeck (binaire Linux + profil Deck), défaut la machine actuelle, chaque plateforme a son dépôt Steam ; `platform: \"mobile\"` (phase 134) écrit le paquet d'assets pour téléphone (data.sepak avec textures ASTC, ou ETC2 avec `mobile_textures: \"etc2\"`), sans application ; `platform: \"android\"` (phase 147) construit un .apk signé dans dist/android, à copier sur le téléphone (réglages : set_mobile_settings, set_touch_controls ; textures : pipeline.mobile_textures du .seproj) ; Phase 38 : `platform: \"web\"` construit la version navigateur (WebGPU, WebGL2 en secours) dans dist/web (index.html + client wasm) ; `server` met un serveur par défaut dans la page (ex. \"ws=ws://1.2.3.4:5001&ws_socket=1\", donné par le serveur au démarrage quand sa section [web] est ouverte) ; remplacer un build existant demande `confirm: true`.",
            schema: object(
                json!({
                    "project": { "type": "string" },
                    "out": { "type": "string" },
                    "server": { "type": "string" },
                    "steam": { "type": "boolean" },
                    "platform": { "type": "string", "enum": ["windows", "linux", "macos", "steamdeck", "android", "web", "pc", "mobile"] },
                    "mobile_textures": { "type": "string", "enum": ["astc", "etc2"] },
                    "optimize": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "build_status",
            description: "État du build lancé par build_game : idle, running (secondes écoulées), done (dossier du jeu, exécutable, taille et empreinte du .sepak, fichiers Steam) ou failed (erreur détaillée).",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "list_resources",
            description: "Liste les ressources du jeu (façon FiveM : dossier resources/<nom>/ avec <nom>.seres, server/, client/, shared/) : état (started, stopped, broken), version, dépendances, scripts globaux et scripts d'entité, nombre de redémarrages, dernière erreur.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "create_resource",
            description: "Crée une ressource vide (dossiers server/, client/, shared/ + manifeste .seres), arrêtée. Les scripts globaux listés (ex. server_scripts: [\"server/main.luau\"]) définissent `function on_start()`, `function on_tick(dt: number)` et les mêmes événements que les scripts d'entité, sans `self` (ex. `on_player_join(player, name)`) ; les autres .luau sont des scripts d'entité (composant {\"Script\": {\"path\": \"<nom>/server/x.luau\"}}). Écrire ensuite les scripts avec write_script (chemin « <nom>/server/main.luau ») puis appeler restart_resource.",
            schema: object(
                json!({
                    "name": { "type": "string", "description": "minuscules, chiffres, _ ou -" },
                    "description": { "type": "string" },
                    "dependencies": { "type": "array", "items": { "type": "string" } },
                    "server_scripts": { "type": "array", "items": { "type": "string" } },
                    "client_scripts": { "type": "array", "items": { "type": "string" } },
                    "shared_scripts": { "type": "array", "items": { "type": "string" } }
                }),
                &["name"],
            ),
            permission: Scripts,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "start_resource",
            description: "Démarre une ressource et ses dépendances arrêtées. Renvoie les scripts chargés et les erreurs (fichier + ligne).",
            schema: object(json!({ "name": { "type": "string" } }), &["name"]),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "stop_resource",
            description: "Arrête une ressource (et celles qui en dépendent) : ses scripts sont déchargés. Le monde ECS n'est pas modifié.",
            schema: object(json!({ "name": { "type": "string" } }), &["name"]),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "restart_resource",
            description: "Recharge une ressource à chaud (niveau 1) : relit son manifeste, recompile ses scripts serveur/partagés, rappelle on_start() des scripts globaux et envoie ses scripts client/partagés aux clients connectés, sans déconnexion ni perte d'état (l'état vit dans l'ECS). Démarre la ressource si elle est arrêtée.",
            schema: object(json!({ "name": { "type": "string" } }), &["name"]),
            permission: Scripts,
            hints: ToolHints::SET,
        },
    ];
    // Phase 7 : actions d'entrée, traductions, sons.
    defs.extend(crate::inputs::defs());
    defs.extend(crate::game_data::defs());
    defs.extend(crate::pixel::pixel_tool_defs());
    defs.extend(crate::ui::defs());
    defs.extend(crate::ui_world::defs());
    // Phase 165 : accessibilité complète.
    defs.extend(crate::access::defs());
    defs.extend(crate::render::render_tool_defs());
    defs.extend(crate::crowd::defs());
    // Phase 203 : évacuation.
    defs.extend(crate::evacuation::defs());
    defs.extend(crate::pantin::defs());
    defs.extend(crate::tree::defs());
    defs.extend(crate::character::defs());
    defs.extend(crate::anim::anim_tool_defs());
    defs.extend(crate::body::defs());
    defs.extend(crate::gait::defs());
    defs.extend(crate::flesh::defs());
    // Phase 25 : 2D avancée.
    defs.extend(crate::twod::defs());
    defs.extend(crate::code::code_tool_defs());
    defs.extend(crate::debugger::debugger_tool_defs());
    defs.extend(crate::script_events::defs());
    // Phase 114 : un seul monde physique.
    defs.extend(crate::physics::defs());
    defs.extend(crate::joints::defs());
    defs.extend(crate::audio::audio_tool_defs());
    defs.extend(crate::mixer::mixer_tool_defs());
    defs.extend(crate::audio_space::audio_space_tool_defs());
    // Phase 227 : klaxons, trompes et sirènes.
    defs.extend(crate::horn::defs());
    defs.extend(crate::sound_reference::sound_reference_tool_defs());
    defs.extend(crate::generation::defs());
    defs.extend(crate::photo_object::defs());
    defs.extend(crate::gamegen::defs());
    defs.extend(crate::world::world_tool_defs());
    defs.extend(crate::terrain::terrain_tool_defs());
    // Phase 197 : rivières nées du relief.
    defs.extend(crate::river::defs());
    defs.extend(crate::rock::defs());
    defs.extend(crate::building::defs());
    defs.extend(crate::vehicle::vehicle_tool_defs());
    defs.extend(crate::race::race_tool_defs());
    defs.extend(crate::trail::trail_tool_defs());
    // Phase 42 : édition manquante + catalogue.
    defs.extend(crate::editing::defs());
    // Phases 48+ : gameplay prêt à l'emploi (inventaire, économie, fabrication…).
    defs.extend(crate::gameplay::defs());
    // Phase 43 : l'IA voit et joue.
    defs.extend(crate::play::defs());
    // Phase 40 : déploiement et sauvegardes.
    defs.extend(crate::deploy::defs());
    // Phase 192 : tableau de fidélité.
    defs.extend(crate::fidelity::defs());
    // Phase 59 : cinématiques, mode photo, replays.
    defs.extend(crate::cine::cine_tool_defs());
    // Phase 111 : cœur increvable.
    defs.extend(crate::reliability::defs());
    // Phase 60 : pipeline d'assets et prefabs.
    defs.extend(crate::assetpipe::assetpipe_tool_defs());
    defs.extend(crate::prefab::defs());
    defs.extend(crate::asset_links::asset_link_tool_defs());
    defs.extend(crate::upgrade::upgrade_tool_defs());
    // Phase 44 : voir la réflexion de l'IA.
    defs.extend(crate::flow_tools::defs());
    defs.extend(crate::populate::defs());
    defs.extend(crate::senses::defs());
    // Phase 82 : Semis, génération procédurale par graphes.
    defs.extend(crate::proc::defs());
    // Phase 77 : Figure, personnages réalistes.
    defs.extend(crate::figure::defs());
    // Phase 78 : Miroir, capture faciale locale.
    defs.extend(crate::face::defs());
    defs.extend(crate::mirror::defs());
    // Phase 22 : environnement (heure, météo, saison, vent).
    defs.extend(crate::environment::defs());
    // Phase 66 : mini IA locales (cerveaux).
    defs.extend(crate::brain::defs());
    defs.extend(crate::brain_live::defs());
    defs.extend(crate::brain_train::defs());
    // Phase 68 : dialogues IA maison.
    defs.extend(crate::talk::defs());
    defs.extend(crate::materials::defs());
    defs.extend(crate::patine::defs());
    defs.extend(crate::matter::defs());
    defs.extend(crate::fire::defs());
    defs.extend(crate::living_sky::defs());
    defs.extend(crate::rain::defs());
    defs.extend(crate::tyre_bench::defs());
    defs.extend(crate::heavens::defs());
    defs.extend(crate::liquid::defs());
    defs.extend(crate::loose_ground::defs());
    defs.extend(crate::gas::defs());
    defs.extend(crate::heat::defs());
    defs.extend(crate::wear::defs());
    defs.extend(crate::electric::defs());
    defs.extend(crate::hands::defs());
    defs.extend(crate::gestures::defs());
    defs.extend(crate::ropes::defs());
    defs.extend(crate::creatures::defs());
    defs.extend(crate::machines::defs());
    defs.extend(crate::destruction::defs());
    defs.extend(crate::lab::defs());
    defs.extend(crate::detail::defs());
    defs.extend(crate::structure::defs());
    defs.extend(crate::wind::defs());
    defs.extend(crate::clothes::defs());
    defs.extend(crate::space::defs());
    // Phase 42 : lumières et réglage fin des matériaux.
    defs.extend(crate::lights::defs());
    defs.extend(crate::quality::defs());
    defs.extend(crate::auto_tune::defs());
    // Phase 62 : boutique et actualités du launcher.
    defs.extend(crate::community::defs());
    // Phase 63 : debug et performance.
    defs.extend(crate::debug::defs());
    // Phase 64 : traduction par l'IA, accessibilité.
    defs.extend(crate::locale::defs());
    // Phase 61 : plateformes, Steam Deck, fonctions Steam.
    defs.extend(crate::platform::defs());
    // Phase 164 : outils pour les créateurs, parties enregistrées.
    defs.extend(crate::creator::defs());
    // Phase 214 : publier en un clic.
    defs.extend(crate::publish::defs());
    // Phase 147 : jeu sur téléphone.
    defs.extend(crate::mobile::defs());
    // Phase 180 : écran de chargement.
    defs.extend(crate::loading::defs());
    // Phase 86 : Greffe, les mods.
    defs.extend(crate::mods::defs());
    defs.extend(crate::mod_tools::defs());
    defs
}
