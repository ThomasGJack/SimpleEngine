//! Phase 42 : catalogue des outils MCP.
//!
//! - [`tool_group`] range chaque outil dans un groupe, d'après une table puis d'après des
//!   mots du nom : un outil ajouté par un autre module est classé sans rien déclarer.
//! - [`AppTools`] : ressource du monde où une application (éditeur, serveur de jeu) dépose
//!   ses outils propres, pour que `find_tools` et `tool_coverage` les voient aussi.
//! - [`DOMAINS`] : les domaines que le MCP doit couvrir (`docs/roadmap-archive.md`, phase 42) ;
//!   [`domain_coverage`] dit lesquels ont au moins un outil.

use se_ecs::prelude::{Resource, World};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Outils propres à l'application (éditeur, serveur), en plus de [`crate::tool_defs`].
#[derive(Resource, Debug, Clone, Default)]
pub struct AppTools(pub Vec<ToolDef>);

/// Tous les outils servis : ceux de `se_mcp` puis ceux de l'application.
#[must_use]
pub fn all_tools(world: &World) -> Vec<ToolDef> {
    let mut defs = crate::tool_defs();
    if let Some(app) = world.get_resource::<AppTools>() {
        for def in &app.0 {
            if !defs.iter().any(|d| d.name == def.name) {
                defs.push(def.clone());
            }
        }
    }
    defs
}

/// Groupes connus, dans l'ordre d'affichage.
const GROUPS: &[(&str, &[&str])] = &[
    (
        "scène",
        &[
            "create_entity",
            "delete_entity",
            "attach_entity",
            "detach_entity",
            "get_hierarchy",
            "set_component",
            "get_component",
            "remove_component",
            "describe_component",
            "query_entities",
            "load_scene",
            "save_scene",
            "new_scene",
            "undo",
            "redo",
        ],
    ),
    (
        "exécution",
        &[
            "run",
            "pause",
            "step",
            "stop",
            "screenshot",
            "get_logs",
            "get_tick_profile",
            "tick_threads",
            "sim_lod_config",
            "get_memory_report",
        ],
    ),
    (
        "fiabilité",
        &[
            "system_list",
            "system_enable",
            "test_panic",
            "upgrade_files",
            "session_record",
            "session_stop",
            "session_replay",
        ],
    ),
    (
        "scripts",
        &[
            "read_script",
            "write_script",
            "reload_script",
            "check_script",
            "explain_script",
            "get_script_flow",
            "complete_script",
            "script_api",
            "run_script_tests",
            "script_budget",
            "script_events",
            "send_script_event",
        ],
    ),
    (
        "physique",
        &[
            "physics_raycast",
            "physics_sweep",
            "physics_world",
            "physics_reference",
            "physics_trials",
            "physics_load",
            "physics_show",
            "joint_create",
            "joint_set",
            "joint_list",
            "joint_remove",
            "mechanism_create",
            "collider_fit",
        ],
    ),
    (
        "débogueur",
        &[
            "debug_lines",
            "debug_set_breakpoint",
            "debug_clear_breakpoint",
            "debug_state",
            "debug_continue",
            "debug_step",
            "debug_eval",
        ],
    ),
    (
        "versions (git)",
        &["git_status", "git_diff", "git_log", "git_commit"],
    ),
    ("ressources", &["list_resources", "push_assets"]),
    ("build", &["build_game", "build_status"]),
    (
        "plateformes et Steam",
        &[
            "platform_info",
            "deck_check",
            "steam_set_presence",
            "steam_set_stat",
            "steam_submit_score",
            "steam_leaderboard",
            "steam_friends",
        ],
    ),
    (
        "assets",
        &[
            "find_unused_assets",
            "asset_report",
            "build_atlas",
            "compress_textures",
            "import_asset",
            "asset_info",
            "asset_sync",
            "asset_move",
            "asset_import_settings",
            "asset_reimport",
        ],
    ),
    (
        "compatibilité",
        &["project_compat", "upgrade_project", "rollback_project"],
    ),
    (
        "prefabs",
        &[
            "prefab_assemble",
            "prefab_edit",
            "prefab_info",
            "prefab_instantiate",
            "prefab_set",
            "prefab_apply",
            "prefab_revert",
            "prefab_detach",
            "prefab_create",
            "prefab_variant",
        ],
    ),
    (
        "données de jeu",
        &[
            "list_input_actions",
            "set_input_action",
            "apply_input_preset",
            "set_input_context",
            "set_input_settings",
            "setup_local_players",
            "list_translations",
            "set_translation",
            "check_sound",
        ],
    ),
    (
        "serveur",
        &["list_players", "server_metrics", "spawn_bots", "kick_bots"],
    ),
    (
        "interface",
        &[
            "ui_list",
            "ui_get",
            "ui_set",
            "ui_click",
            "ui_input",
            "ui_type",
            "ui_open",
            "ui_get_screen",
            "ui_write_screen",
            "ui_list_templates",
            "ui_import_template",
            "ui_get_theme",
            "ui_set_theme",
            "ui_set_transition",
            "ui_add_minimap",
            "add_map_marker",
            "get_map_view",
            "add_world_panel",
            "show_subtitle",
        ],
    ),
    (
        "accessibilité",
        &[
            "check_accessibility",
            "check_flashes",
            "read_screen_aloud",
            "get_visible_sounds",
            "get_input_assist",
            "set_input_assist",
        ],
    ),
    (
        "éditeur",
        &[
            "select_entity",
            "select_entities",
            "get_selection",
            "search_assets",
            "place_assets",
            "duplicate_entities",
            "move_entities",
            "drop_entities",
            "group_entities",
            "ungroup_entities",
            "set_snap",
            "focus_view",
            "clear_console",
            "list_journeys",
            "run_journey",
            "restore_autosave",
            "discard_autosave",
        ],
    ),
    (
        "collaboration",
        &[
            "collab_host",
            "collab_join",
            "collab_status",
            "collab_leave",
            "invite_open",
            "invite_status",
            "invite_accept",
            "invite_revoke",
            "invite_close",
            "invite_join",
            "team_status",
            "team_connect",
            "team_project_create",
            "team_project_send",
            "team_project_open",
            "team_sync",
            "team_history",
            "team_restore",
            "team_version_name",
            "team_work",
            "team_reserve",
            "team_release",
            "team_ask_place",
            "team_answer",
            "team_note",
            "team_test_servers",
            "team_test_start",
            "team_test_restart",
            "team_test_stop",
            "team_test_join",
            "team_media_add",
            "team_demos",
            "team_demo_prepare",
            "team_bugs",
            "team_bug_open",
            "team_bug_state",
            "team_bug_report",
            "team_install_command",
        ],
    ),
    (
        "génération",
        &[
            "generate_model",
            "generate_model_from_image",
            "photo_object",
            "photo_object_status",
            "photo_models",
            "blender_status",
            "blender_model",
            "generate_texture",
            "generate_sound",
            "generate_music",
            "generate_voice",
            "get_style_guide",
            "set_style_guide",
        ],
    ),
    (
        "jeu complet",
        &[
            "list_game_templates",
            "create_game",
            "list_games",
            "get_game",
            "generate_level",
            "create_npc",
            "create_quest",
            "balance_game",
            "monde modifiable",
            "build_place",
            "build_remove",
            "furniture_place",
            "ground_dig",
            "plant_seed",
            "plant_harvest",
            "tree_spawn",
            "tree_chop",
            "property_create",
            "property_set_owner",
            "property_add_roommate",
            "key_give",
            "building_list",
        ],
    ),
    ("catalogue", &["find_tools", "tech_guide", "tool_coverage"]),
    (
        "boutique",
        &["store_list_items", "store_add_item", "store_purchase"],
    ),
    ("communauté", &["post_news"]),
    (
        "debug et performance",
        &[
            "profile_start",
            "profile_stop",
            "get_profile",
            "export_profile",
            "gpu_timings",
            "get_gpu_recovery",
            "test_gpu_loss",
            "list_crashes",
            "read_crash",
            "golden_capture",
            "golden_check",
            "perf_baseline",
            "perf_check",
            "fidelity_check",
            "fidelity_board",
            "fidelity_accept",
        ],
    ),
    (
        "testeur de jeu",
        &[
            "tester_play",
            "tester_status",
            "tester_stop",
            "tester_report",
            "tester_show",
            "tester_fix",
            "tester_check",
        ],
    ),
    (
        "langues et accessibilité",
        &[
            "translation_coverage",
            "list_missing_translations",
            "set_translations",
            "set_language",
            "get_accessibility",
            "set_accessibility",
        ],
    ),
    (
        "jouer",
        &[
            "view_from",
            "record_video",
            "read_ui",
            "observe",
            "press_action",
            "touch_play",
            "playtest_report",
            "bot_goto",
        ],
    ),
    (
        "animation",
        &[
            "anim_graph_create",
            "anim_graph_set",
            "anim_inspect",
            "anim_set_param",
            "anim_play_emote",
            "anim_events",
            "anim_memory",
            "anim_ragdoll",
            "anim_foot_ik",
            "anim_start_interaction",
            "anim_retarget",
            "ragdoll_push",
            "ragdoll_trip",
            "ragdoll_settings",
            "ragdoll_state",
            "allure_move",
            "allure_state",
            "allure_database",
        ],
    ),
    ("animation (corps)", crate::body::TOOLS),
    ("mains et objets tenus", crate::hands::TOOLS),
    ("grimper, nager, sauter, porter", crate::gestures::TOOLS),
    ("animation (marche)", crate::gait::TOOLS),
    ("animation (chair et chutes)", crate::flesh::TOOLS),
    ("animation (Pantin)", crate::pantin::TOOLS),
    ("arbres", crate::tree::TOOLS),
    (
        "personnages",
        &[
            "character_list_parts",
            "character_create",
            "character_set",
            "character_randomize",
            "character_save",
            "character_preview",
            "character_portrait",
            "cloth_attach",
            "cloth_set_params",
        ],
    ),
    ("personnages réalistes", crate::figure::TOOLS),
    ("visage et parole", crate::face::TOOLS),
    ("capture faciale", crate::mirror::TOOLS),
    ("environnement", crate::environment::TOOLS),
    ("génération procédurale", crate::proc::TOOLS),
    ("matériaux et effets", crate::materials::TOOLS),
    ("matières (Patine)", crate::patine::TOOLS),
    ("matériaux réels", crate::matter::TOOLS),
    ("feu, fumée et explosions", crate::fire::TOOLS),
    ("ciel vivant", crate::living_sky::TOOLS),
    ("pluie et orages", crate::rain::TOOLS),
    ("banc de pneu", crate::tyre_bench::TOOLS),
    ("ciel exact", crate::heavens::TOOLS),
    ("liquides réels", crate::liquid::TOOLS),
    ("sable, neige et boue", crate::loose_ground::TOOLS),
    ("gaz, pression et vérins", crate::gas::TOOLS),
    ("chaleur et feu", crate::heat::TOOLS),
    ("usure et saleté", crate::wear::TOOLS),
    ("électricité", crate::electric::TOOLS),
    ("cordes et ponts suspendus", crate::ropes::TOOLS),
    ("créatures qui marchent", crate::creatures::TOOLS),
    (
        "machines, engrenages, treuils et vérins",
        crate::machines::TOOLS,
    ),
    ("destruction et corps mous", crate::destruction::TOOLS),
    ("laboratoire d'essais", crate::lab::TOOLS),
    ("structures et effondrement", crate::structure::TOOLS),
    ("détail variable et budget de temps", crate::detail::TOOLS),
    ("vent", crate::wind::TOOLS),
    ("vêtements et tissus", crate::clothes::TOOLS),
    ("espace", crate::space::TOOLS),
    ("lumières", crate::lights::TOOLS),
    ("qualité du rendu", crate::quality::TOOLS),
    ("qualité du rendu", crate::auto_tune::TOOLS),
    ("créateur et parties", crate::creator::TOOLS),
    ("publier", crate::publish::TOOLS),
    ("mobile", crate::mobile::TOOLS),
    ("écran de chargement", crate::loading::TOOLS),
    ("Greffe (mods)", crate::mods::TOOLS),
    ("Greffe : création de mods", crate::mod_tools::TOOLS),
];

/// Mots du nom → groupe, pour les outils absents de la table.
const KEYWORDS: &[(&str, &str)] = &[
    // Phase 66 : Instinct, les mini IA locales.
    ("brain_", "Instinct"),
    ("talk_", "Instinct"),
    // Phases 48+ : services de se_gameplay (préfixe = espace de noms Luau).
    ("inventory_", "gameplay"),
    ("wallet_", "gameplay"),
    ("trade_", "gameplay"),
    ("shop_", "gameplay"),
    ("craft_", "gameplay"),
    ("economy_", "gameplay"),
    ("data_", "gameplay"),
    ("events_", "gameplay"),
    ("quest_", "gameplay"),
    ("dialogue_", "gameplay"),
    ("skill_", "gameplay"),
    ("job_", "gameplay"),
    ("survival_", "gameplay"),
    ("estate_", "gameplay"),
    ("phone_", "gameplay"),
    ("dispatch_", "gameplay"),
    ("police_", "gameplay"),
    ("medic_", "gameplay"),
    ("life_", "gameplay"),
    ("lives_", "gameplay"),
    ("mmo_", "gameplay"),
    ("party_", "gameplay"),
    ("dungeon_", "gameplay"),
    ("auction_", "gameplay"),
    ("npc_", "gameplay"),
    // Phase 138 : vue, ouïe et mémoire des PNJ.
    ("senses_", "gameplay"),
    ("director_", "gameplay"),
    ("tilemap_", "2d"),
    ("cine_", "cinématique"),
    ("photo_", "cinématique"),
    ("replay_", "cinématique"),
    ("sprite_", "pixel art"),
    ("race_", "jeu de voiture"),
    ("vehicle_", "véhicules"),
    ("trail_", "véhicules"),
    ("anim_", "pixel art"),
    ("_resource", "ressources"),
    ("script", "scripts"),
    ("material", "rendu"),
    ("model", "rendu"),
    ("light", "rendu"),
    ("color_look", "rendu"),
    ("render", "rendu"),
    ("lueur", "rendu"),
    ("myriade", "rendu"),
    ("ray_tracing", "rendu"),
    ("camera", "rendu"),
    ("terrain", "monde"),
    ("river_", "monde"),
    ("rock_", "monde"),
    ("vegetation", "monde"),
    ("foliage", "monde"),
    ("world_", "monde"),
    ("city_", "monde"),
    ("nav_", "monde"),
    ("crowd_", "monde"),
    ("season_", "monde"),
    ("plants_", "monde"),
    ("trees_", "monde"),
    ("tree_export", "monde"),
    ("animals_", "monde"),
    ("action_object", "monde"),
    ("action_", "serveur"),
    ("combat_", "serveur"),
    ("endurance_", "serveur"),
    ("net_", "serveur"),
    ("sound", "audio"),
    ("audio", "audio"),
    ("music", "audio"),
    ("ui_", "interface"),
    ("_ui", "interface"),
    ("admin_", "administration"),
    ("anticheat_", "administration"),
    ("moderation_", "administration"),
    ("gdpr_", "administration"),
    ("_reports", "administration"),
    ("resolve_report", "administration"),
    ("bot", "serveur"),
    ("player", "serveur"),
    ("build", "build"),
    ("deploy", "déploiement"),
    ("backup", "déploiement"),
    ("play", "playtest"),
    ("video", "exécution"),
    ("view", "exécution"),
];

/// Groupe d'un outil (« autre » si rien ne correspond).
#[must_use]
pub fn tool_group(name: &str) -> &'static str {
    for (group, names) in GROUPS {
        if names.contains(&name) {
            return group;
        }
    }
    KEYWORDS
        .iter()
        .find(|(word, _)| name.contains(word))
        .map_or("autre", |(_, group)| group)
}

/// Domaine que le MCP doit couvrir, reconnu par des mots dans le nom des outils.
#[derive(Debug, Clone, Copy)]
pub struct Domain {
    /// Nom affiché.
    pub name: &'static str,
    /// Mots cherchés dans le nom des outils.
    pub keywords: &'static [&'static str],
}

/// Domaines de la phase 42 (`docs/roadmap-archive.md`).
pub const DOMAINS: &[Domain] = &[
    Domain {
        name: "rendu",
        keywords: &["screenshot", "render", "camera", "video", "view"],
    },
    Domain {
        name: "matériaux",
        keywords: &["material"],
    },
    Domain {
        name: "lumières",
        keywords: &["light"],
    },
    Domain {
        name: "terrain",
        keywords: &["terrain"],
    },
    Domain {
        name: "végétation",
        keywords: &["vegetation", "foliage", "grass", "tree"],
    },
    Domain {
        name: "animations",
        keywords: &["anim"],
    },
    Domain {
        name: "UI",
        keywords: &["ui_", "_ui"],
    },
    Domain {
        name: "audio",
        keywords: &["sound", "audio", "music"],
    },
    Domain {
        name: "build",
        keywords: &["build"],
    },
];

/// Pour chaque domaine, les outils qui le couvrent (liste vide = manque).
#[must_use]
pub fn domain_coverage(defs: &[ToolDef]) -> Vec<(&'static str, Vec<&'static str>)> {
    DOMAINS
        .iter()
        .map(|d| {
            let tools = defs
                .iter()
                .filter(|t| d.keywords.iter().any(|k| t.name.contains(k)))
                .map(|t| t.name)
                .collect();
            (d.name, tools)
        })
        .collect()
}

fn permission_name(p: Permission) -> &'static str {
    match p {
        Permission::Read => "read",
        Permission::Scenes => "scenes",
        Permission::Scripts => "scripts",
        Permission::Run => "run",
    }
}

/// Première phrase d'une description.
pub(crate) fn summary(description: &str) -> &str {
    description
        .match_indices(". ")
        .find(|(i, _)| !description[..*i].ends_with("ex"))
        .map_or(description, |(i, _)| &description[..=i])
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "find_tools",
            description: "Trouve les outils utiles : renvoie nom, groupe, permission et résumé de chaque outil, filtrés par `query` (mots du nom ou de la description, sans accents requis) et/ou `group` ; sans argument, liste les groupes et leur nombre d'outils. `guides` : la technologie du moteur faite pour ce sujet, à lire avec tech_guide avant de coder soi-même. À appeler en premier quand on ne sait pas quel outil utiliser.",
            schema: object(
                json!({
                    "query": { "type": "string" },
                    "group": { "type": "string" }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "tool_coverage",
            description: "Couverture du MCP : pour chaque domaine du moteur (rendu, matériaux, lumières, terrain, végétation, animations, UI, audio, build), les outils qui le couvrent et ceux qui manquent.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Nombre d'outils proposés pour une recherche.
const MAX_FOUND: usize = 15;

/// Mots sans information dans une demande (déjà sans accents).
const EMPTY_WORDS: &[&str] = &[
    "a", "ajoute", "ajouter", "au", "aux", "avec", "ce", "comment", "creer", "changer", "change",
    "cree", "d", "dans", "de", "des", "du", "en", "et", "faire", "fais", "je", "l", "la", "le",
    "les", "ma", "mes", "mettre", "mon", "nouveau", "nouvelle", "ou", "par", "pour", "qui", "sur",
    "un", "une", "veux", "vers", "the", "add", "create", "make", "to", "of",
];

/// Mots courants et ceux des outils. Un mot entouré de deux sens (« son ») n'est cherché que
/// par ses équivalents.
const SYNONYMS: &[(&str, &[&str])] = &[
    ("ami", &["multiplayer", "multijoueur"]),
    ("arbre", &["trees", "foret", "vegetation", "scatter"]),
    ("argent", &["wallet", "economie"]),
    ("bouton", &["input", "ui"]),
    ("bruit", &["audio"]),
    ("clavier", &["input"]),
    ("clic", &["script", "ui"]),
    ("cliquer", &["script", "ui"]),
    ("compiler", &["build"]),
    ("demarrer", &["start", "run"]),
    ("depart", &["start"]),
    ("dessin", &["sprite"]),
    ("dessiner", &["sprite"]),
    ("deux", &["multiplayer", "multijoueur"]),
    ("ennemi", &["pnj", "npc"]),
    ("enemy", &["pnj", "npc"]),
    ("enregistrer", &["save", "sauvegarde"]),
    ("exporter", &["build"]),
    ("image", &["sprite"]),
    ("jeu", &["project", "game"]),
    ("jouer", &["run", "press", "play"]),
    ("lancer", &["run", "lance"]),
    ("ligne", &["multiplayer", "multijoueur", "net"]),
    ("manette", &["input", "pad"]),
    ("map", &["terrain", "carte"]),
    ("menu", &["ui", "ecran"]),
    ("monstre", &["pnj", "npc"]),
    ("multijoueur", &["multiplayer"]),
    ("musique", &["music", "audio"]),
    ("niveau", &["scene"]),
    ("objet", &["entity", "entite"]),
    ("ombre", &["shadow", "lumiere"]),
    ("ouvrir", &["open", "ouvre"]),
    ("personnage", &["character"]),
    ("cube", &["model3d", "component", "forme"]),
    ("photo", &["screenshot"]),
    ("projet", &["project"]),
    ("reglage", &["set", "config"]),
    ("score", &["uilabel", "ui"]),
    ("son", &["audio", "sound"]),
    ("sound", &["audio"]),
    ("supprimer", &["delete", "remove"]),
    ("tester", &["run", "press"]),
    ("tirer", &["shooter", "tir"]),
    ("touche", &["input"]),
    ("voiture", &["vehicle", "vehicule", "race"]),
];

/// Mots d'une demande, chacun avec ses équivalents. Une demande faite seulement de mots vides
/// est gardée telle quelle.
fn search_words(query: &str) -> Vec<Vec<String>> {
    let all = tokens(query);
    let useful: Vec<&String> = all
        .iter()
        .filter(|w| !EMPTY_WORDS.contains(&w.as_str()))
        .collect();
    let kept = if useful.is_empty() {
        all.iter().collect()
    } else {
        useful
    };
    kept.into_iter()
        .map(|word| {
            let single = singular(word);
            let mut same: Vec<String> = SYNONYMS
                .iter()
                .filter(|(w, _)| *w == single)
                .flat_map(|(_, others)| others.iter().map(|o| (*o).to_owned()))
                .collect();
            if single != "son" {
                same.push(single.to_owned());
            }
            same
        })
        .collect()
}

pub(crate) fn tokens(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn singular(word: &str) -> &str {
    word.strip_suffix(['s', 'x'])
        .filter(|w| w.len() > 3)
        .unwrap_or(word)
}

/// Réponse à un outil inconnu : les noms proches, plutôt que la liste des centaines d'outils.
pub(crate) fn unknown_tool(tools: Vec<ToolDef>, name: &str) -> String {
    let wanted: Vec<String> = tokens(name);
    let mut found: Vec<(usize, &'static str)> = tools
        .into_iter()
        .map(|d| {
            let common: usize = tokens(d.name)
                .iter()
                .map(|t| {
                    if wanted.iter().any(|w| same_word(t, singular(w))) {
                        2
                    } else {
                        usize::from(wanted.iter().any(|w| same_action(t, w)))
                    }
                })
                .sum();
            (common, d.name)
        })
        .filter(|(common, _)| *common > 0)
        .collect();
    found.sort_by_key(|(common, name)| (std::cmp::Reverse(*common), name.len()));
    let near: Vec<&str> = found.into_iter().take(8).map(|(_, name)| name).collect();
    let near = if near.is_empty() {
        String::new()
    } else {
        format!("outils proches : {} ; sinon ", near.join(", "))
    };
    format!("outil « {name} » inconnu ; {near}décrire ce que l'on veut faire à find_tools")
}

/// Verbes qu'une IA emploie l'un pour l'autre en devinant un nom d'outil.
const SAME_ACTIONS: [&[&str]; 6] = [
    &["open", "load"],
    &["add", "create", "new", "spawn", "make"],
    &["remove", "delete", "destroy"],
    &["set", "update", "edit", "change", "modify", "write"],
    &["get", "read", "list", "query", "show"],
    &["start", "run", "play", "launch"],
];

fn same_action(a: &str, b: &str) -> bool {
    SAME_ACTIONS
        .iter()
        .any(|group| group.contains(&a) && group.contains(&b))
}

/// Même mot, au pluriel ou à une terminaison près ; un mot court doit être exact.
pub(crate) fn same_word(token: &str, word: &str) -> bool {
    singular(token) == word || (word.len() >= 4 && token.starts_with(word))
}

/// Nombre de mots de la demande que l'outil couvre, et note : le nom compte plus que le
/// résumé, le résumé plus que la suite de la description.
fn relevance(def: &ToolDef, words: &[Vec<String>]) -> (usize, usize) {
    if words.is_empty() {
        return (0, 0);
    }
    let places = [
        (12, tokens(def.name)),
        (6, tokens(tool_group(def.name))),
        (4, tokens(summary(def.description))),
        (1, tokens(def.description)),
    ];
    let mut matched = 0;
    let mut total = 0;
    for same in words {
        let best = places
            .iter()
            .filter(|(_, tokens)| {
                same.iter()
                    .any(|word| tokens.iter().any(|token| same_word(token, word)))
            })
            .map(|(points, _)| points)
            .sum::<usize>();
        // À égalité, le premier équivalent d'abord : « voiture » vise `vehicle_*` avant `race_*`.
        let first = same
            .first()
            .is_some_and(|word| tokens(def.name).iter().any(|token| same_word(token, word)));
        matched += usize::from(best > 0);
        total += best + usize::from(first);
    }
    (matched, total)
}

pub(crate) fn find_tools(world: &World, args: &Map<String, Value>) -> Out {
    let defs = all_tools(world);
    let query = args.get("query").and_then(Value::as_str).map(fold);
    let group = args.get("group").and_then(Value::as_str).map(fold);
    if query.is_none() && group.is_none() {
        let mut groups: Vec<(&str, usize)> = Vec::new();
        for def in &defs {
            let g = tool_group(def.name);
            match groups.iter_mut().find(|(n, _)| *n == g) {
                Some((_, count)) => *count += 1,
                None => groups.push((g, 1)),
            }
        }
        let list: Vec<Value> = groups
            .iter()
            .map(|(g, n)| json!({ "group": g, "tools": n }))
            .collect();
        let s = format!("{} outils en {} groupes", defs.len(), groups.len());
        return Ok((
            vec![json_text(&json!({ "total": defs.len(), "groups": list }))],
            s,
        ));
    }
    let words: Vec<Vec<String>> = query.as_deref().map(search_words).unwrap_or_default();
    // « créer un projet » : un verbe de création départage les outils sans rien exclure.
    let creates = query.as_deref().is_some_and(|q| {
        tokens(q).iter().any(|w| {
            ["creer", "cree", "nouveau", "nouvelle", "create", "new"].contains(&w.as_str())
        })
    });
    let mut found: Vec<(usize, usize, &ToolDef)> = defs
        .iter()
        .filter(|d| {
            group
                .as_deref()
                .is_none_or(|g| fold(tool_group(d.name)) == g)
        })
        .map(|d| {
            let (matched, mut score) = relevance(d, &words);
            if creates && d.name.starts_with("create") {
                score += 4;
            }
            (matched, score, d)
        })
        .filter(|(matched, ..)| *matched > 0 || words.is_empty())
        .collect();
    // Le nom et le résumé comptent plus qu'un mot perdu dans une longue description ; couvrir
    // toute la demande aussi.
    found.sort_by_key(|(matched, score, _)| std::cmp::Reverse(score + 8 * matched));
    let total = found.len();
    if !words.is_empty() {
        found.truncate(MAX_FOUND);
    }
    let rows: Vec<Value> = found
        .into_iter()
        .map(|(_, _, d)| {
            json!({
                "name": d.name,
                "group": tool_group(d.name),
                "permission": permission_name(d.permission),
                "summary": summary(d.description),
            })
        })
        .collect();
    let guides = args
        .get("query")
        .and_then(Value::as_str)
        .map(crate::tech::advice)
        .unwrap_or_default();
    if rows.is_empty() && guides.is_empty() {
        let mut groups: Vec<&str> = defs.iter().map(|d| tool_group(d.name)).collect();
        groups.sort_unstable();
        groups.dedup();
        return Err(format!(
            "aucun outil ne correspond ; groupes existants : {} (appelez find_tools sans argument pour la liste)",
            groups.join(", ")
        ));
    }
    let s = format!("{total} outil(s) trouvé(s)");
    // La fiche d'abord : elle dit quoi utiliser, la liste dit seulement ce qui existe.
    let mut out = json!({});
    if !guides.is_empty() {
        out["guides"] = json!(guides);
    }
    out["tools"] = json!(rows);
    if total > MAX_FOUND && !words.is_empty() {
        out["more"] = json!(format!(
            "{} autres outils : préciser la demande ou donner `group`",
            total - MAX_FOUND
        ));
    }
    Ok((vec![json_text(&out)], s))
}

pub(crate) fn tool_coverage(world: &World) -> Out {
    let defs = all_tools(world);
    let coverage = domain_coverage(&defs);
    let covered = coverage.iter().filter(|(_, t)| !t.is_empty()).count();
    let rows: Vec<Value> = coverage
        .iter()
        .map(|(d, t)| json!({ "domain": d, "tools": t, "covered": !t.is_empty() }))
        .collect();
    let missing: Vec<&str> = coverage
        .iter()
        .filter(|(_, t)| t.is_empty())
        .map(|(d, _)| *d)
        .collect();
    let s = format!("{covered}/{} domaines couverts", coverage.len());
    Ok((
        vec![
            ToolContent::Text(if missing.is_empty() {
                s.clone()
            } else {
                format!("{s} ; manquent : {}", missing.join(", "))
            }),
            json_text(&json!({ "total_tools": defs.len(), "domains": rows })),
        ],
        s,
    ))
}
