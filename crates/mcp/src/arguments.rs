//! Explication des arguments que ni leur schéma ni la description de l'outil ne disent.
//!
//! Une IA devine alors une unité ou une valeur par défaut. Un nouvel outil décrit ses
//! arguments dans son schéma ; cette table complète les anciens, sans alourdir ceux qui
//! parlent d'eux-mêmes ([`OBVIOUS`]).

use serde_json::{Map, Value, json};

use crate::ToolDef;

/// Outils (séparés par des espaces ; `*` : tous), argument, explication.
const ARGUMENTS: &[(&str, &str, &str)] = &[
    (
        "sim_lod_config",
        "slow_period",
        "Ticks entre deux mises à jour au-delà de `far` (20 : une fois par seconde)",
    ),
    (
        "sim_lod_config",
        "reassign_every",
        "Ticks entre deux recalculs des distances",
    ),
    (
        "sim_lod_config",
        "max_catch_up",
        "Retard rattrapé au plus, en ticks ; le reste du temps est perdu",
    ),
    (
        "sim_lod_config",
        "freeze_without_viewers",
        "Sans aucun joueur : true gèle tout, false (défaut) simule tout",
    ),
    (
        "sim_lod_config",
        "cell",
        "Côté des cases qui servent à mesurer les distances (m)",
    ),
    (
        "create_resource",
        "dependencies",
        "Noms des ressources à démarrer avant celle-ci",
    ),
    (
        "create_resource",
        "client_scripts",
        "Scripts joués chez le joueur, ex. client/hud.luau",
    ),
    (
        "create_resource",
        "shared_scripts",
        "Scripts chargés des deux côtés, ex. shared/config.luau",
    ),
    (
        "list_translations translation_coverage list_missing_translations set_translations",
        "fallback",
        "Langue de secours, qui sert de référence (défaut : en)",
    ),
    ("set_translation", "key", "Clé du texte, ex. menu.play"),
    (
        "set_language",
        "language",
        "Code de la langue, ex. fr, en, es",
    ),
    (
        "ui_set_theme",
        "panel_radius",
        "Arrondi des panneaux, en unités de l'écran virtuel",
    ),
    (
        "ui_set_theme",
        "control_radius",
        "Arrondi des boutons et des contrôles, en unités de l'écran virtuel",
    ),
    (
        "add_map_marker",
        "size",
        "Taille du repère, en unités de l'écran virtuel",
    ),
    (
        "crowd_evacuate",
        "guides",
        "Nombre de guides qui mènent les autres vers la sortie",
    ),
    ("pantin_set_ik", "t", "Instant de la clé (s)"),
    ("pantin_set_ik", "layer", "Couche du clip (défaut : base)"),
    (
        "cloth_set_params",
        "friction",
        "Frottement du tissu contre le corps",
    ),
    (
        "anim_set_param",
        "value",
        "Nouvelle valeur du paramètre du graphe",
    ),
    (
        "anim_play_emote",
        "speed",
        "Vitesse de lecture (1 : normale)",
    ),
    (
        "anim_start_interaction",
        "duration",
        "Durée de l'interaction (s)",
    ),
    (
        "anim_start_interaction",
        "distance",
        "Distance entre les deux personnages (m)",
    ),
    (
        "anim_retarget",
        "target",
        "Modèle .glb qui reçoit l'animation",
    ),
    ("body_film", "views", "1 à 4 vues, côte à côte dans l'image"),
    (
        "audio_map",
        "pixels_per_meter",
        "Pixels par mètre, de 1 à 64",
    ),
    ("audio_map", "ear_height", "Hauteur de l'oreille en 3D (m)"),
    ("set_audio_ducking", "targets", "Bus à baisser"),
    ("audio_mix_check", "secs", "Durée mesurée (s), de 0,1 à 10"),
    (
        "world_sound_check",
        "tilt",
        "Inclinaison de l'objet au départ (degrés), de 0 à 45",
    ),
    (
        "generate_model blender_model",
        "lods",
        "Crée aussi les versions allégées pour la distance (défaut : true)",
    ),
    ("blender_model", "timeout_s", "Temps laissé à Blender (s)"),
    (
        "generate_model_from_image",
        "image",
        "Image PNG des assets, ex. textures/chaise.png",
    ),
    ("generate_music", "bars", "Nombre de mesures (défaut : 8)"),
    (
        "balance_game",
        "pay_interval_secs",
        "Temps entre deux salaires (s)",
    ),
    (
        "balance_game",
        "game_hour_secs",
        "Durée réelle d'une heure de jeu (s)",
    ),
    (
        "balance_game",
        "quest_reward_per_step",
        "Argent visé par étape de quête",
    ),
    (
        "world_status",
        "preview_size",
        "Côté de l'image d'aperçu (pixels)",
    ),
    (
        "world_add_interior",
        "map",
        "Nom ou identifiant de la carte (défaut : la carte ouverte)",
    ),
    (
        "terrain_paint",
        "layer",
        "Couche de sol à peindre ; un nom inconnu renvoie la liste",
    ),
    (
        "vehicle_engine destruction_object structure_object test_bench",
        "yaw",
        "Orientation autour de la verticale (degrés)",
    ),
    ("vehicle_design", "seats", "Nombre de places"),
    (
        "asset_move",
        "dry_run",
        "true : montre ce qui changerait sans rien déplacer",
    ),
    (
        "vegetation_brush",
        "kit",
        "Kit de plantes des assets (défaut : celui du moteur)",
    ),
    (
        "nav_path",
        "elevators",
        "false : chemin sans ascenseur (défaut : true)",
    ),
    (
        "senses_guard_create senses_set",
        "range",
        "Portée de la vue (m) ; 0 : aveugle",
    ),
    (
        "senses_guard_create senses_set",
        "angle",
        "Angle total du champ de vision (degrés)",
    ),
    (
        "senses_guard_create senses_set",
        "close_range",
        "Distance à laquelle il sent une présence même dans son dos (m)",
    ),
    (
        "senses_guard_create senses_set",
        "notice_seconds",
        "Temps pour repérer quelqu'un de bien visible à mi-portée (s)",
    ),
    (
        "senses_guard_create senses_set",
        "eye_height",
        "Hauteur des yeux (m) (défaut : déduite du collider, sinon 1,6)",
    ),
    ("senses_guard_create senses_set", "hearing", "false : sourd"),
    (
        "senses_guard_create senses_set",
        "gaze",
        "Tourne la tête vers ce qu'il voit ou entend",
    ),
    (
        "senses_guard_create senses_set",
        "acuity",
        "Finesse de l'ouïe : 10 chien de garde, -10 dur d'oreille",
    ),
    (
        "senses_guard_create senses_set",
        "memory_seconds",
        "Temps passé à chercher avant d'abandonner (s)",
    ),
    (
        "face_film",
        "turn",
        "Rotation de la caméra autour du visage (degrés) (défaut : 15)",
    ),
    ("face_film", "speed", "Vitesse de la parole (1 : normale)"),
    (
        "set_time_of_day",
        "hour",
        "Heure de 0 à 24 ; 14.5 : 14 h 30",
    ),
    ("talk_train", "examples", "Nombre d'exemples d'entraînement"),
    (
        "matter_info matter_apply",
        "material",
        "Matière en français ou en anglais, ex. chêne ; liste : matter_list",
    ),
    (
        "matter_element",
        "element",
        "Élément chimique : symbole ou nom, ex. Fe",
    ),
    ("matter_contact", "a", "Première matière, ex. acier"),
    ("matter_contact", "b", "Seconde matière, ex. glace"),
    (
        "machine_set test_bench",
        "material",
        "Matière réelle, ex. acier ; liste : matter_list",
    ),
    (
        "liquid_optics",
        "liquid",
        "Nom du liquide, ex. eau, miel, huile de tournesol",
    ),
    ("sea_create", "size", "Taille X, Z (m)"),
    ("sea_create", "depth", "Profondeur au large (m)"),
    (
        "soil_bench",
        "load",
        "Masse de la personne (kg), ou charge de la roue (N)",
    ),
    (
        "soil_bench",
        "of",
        "Personnage dont la masse sert à l'essai (id)",
    ),
    ("soil_bench", "slope", "Pente (degrés)"),
    ("gas_volume", "size", "Taille intérieure X, Y, Z (m)"),
    ("gas_volume", "add", "Gaz ajoutés au contenu, en masse"),
    ("gas_piston", "diameter", "Diamètre du piston (m)"),
    ("gas_piston", "rod", "Diamètre de la tige (m)"),
    ("gas_piston", "stroke", "Course (m)"),
    (
        "wear_clean wear_dirty",
        "radius",
        "Rayon de la zone touchée (m)",
    ),
    (
        "wear_scratch wear_clean wear_dirty",
        "pictures",
        "false : sans les images avant et après (défaut : true)",
    ),
    (
        "rope_create rope_set soft_body",
        "friction",
        "Coefficient de frottement",
    ),
    (
        "rope_create bridge_create",
        "unbreakable",
        "true : ne casse jamais, quelle que soit la charge",
    ),
    (
        "destruction_object structure_object",
        "finish",
        "Finition de la matière ; liste : matter_info",
    ),
    (
        "destruction_object",
        "movable",
        "true : l'objet tombe et se pousse",
    ),
    (
        "soft_body",
        "poisson",
        "Coefficient de Poisson (défaut : celui de la matière)",
    ),
    (
        "soft_body",
        "strength",
        "Part de la rigidité réelle (1 : celle de la matière)",
    ),
    (
        "test_bench",
        "size",
        "Longueur entre appuis, largeur, hauteur (m)",
    ),
    ("patine_preview", "size", "Côté de l'image (pixels)"),
    (
        "test_bench",
        "notch",
        "Entaille au milieu du côté tendu (m)",
    ),
    ("test_bench", "rebar", "Armatures, en part de la section"),
    (
        "test_bench",
        "grain",
        "Angle entre l'effort et les fibres du bois (degrés)",
    ),
    ("test_bench", "mass", "Masse lancée (kg), essai de choc"),
    ("test_bench", "speed", "Vitesse de la masse lancée (m/s)"),
    (
        "space_system",
        "home",
        "Nom de l'astre où se trouve le centre du monde",
    ),
    ("store_purchase", "quantity", "Nombre d'exemplaires"),
    (
        "golden_capture publish_page",
        "view_height",
        "Hauteur de monde visible en 2D (m)",
    ),
    (
        "perf_check",
        "ticks",
        "En pause : ticks joués pour mesurer, de 1 à 10000",
    ),
    ("publish_page", "age", "Âge conseillé, à partir de"),
    (
        "publish_page",
        "keys",
        "Commandes du jeu : touches et ce qu'elles font",
    ),
    (
        "mod_set_moddable",
        "item",
        "Nom ou chemin de l'élément, ex. voitures/*.png",
    ),
    (
        "run_journey",
        "allow_errors",
        "true : continue malgré les erreurs de la console",
    ),
    (
        "*",
        "confirm",
        "true : accepte d'écraser ou de supprimer ce qui existe",
    ),
];

/// Arguments qui se comprennent seuls, partout pareils.
const OBVIOUS: &[&str] = &[
    "id", "ids", "seed", "width", "height", "fps", "limit", "active", "enabled", "laps", "x", "y",
    "z", "property",
];

fn explained(def: &ToolDef, name: &str, schema: &Value) -> bool {
    schema.get("description").is_some()
        || def
            .description
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word == name)
}

fn explanation(tool: &str, name: &str) -> Option<&'static str> {
    ARGUMENTS
        .iter()
        .find(|(tools, argument, _)| {
            *argument == name && tools.split(' ').any(|t| t == "*" || t == tool)
        })
        .map(|(_, _, text)| *text)
}

/// Ajoute au schéma envoyé l'explication des arguments qui n'en ont nulle part.
pub(crate) fn explain(def: &ToolDef, schema: &mut Map<String, Value>) {
    let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) else {
        return;
    };
    for (name, value) in properties {
        if !explained(def, name, value)
            && let Some(text) = explanation(def.name, name)
            && let Some(value) = value.as_object_mut()
        {
            value.insert("description".to_owned(), json!(text));
        }
    }
}

/// Nombres et interrupteurs dont rien ne dit l'unité ou l'effet.
pub(crate) fn unexplained(def: &ToolDef) -> Vec<String> {
    let Some(properties) = def.schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    properties
        .iter()
        .filter(|(name, value)| {
            matches!(
                value.get("type").and_then(Value::as_str),
                Some("number" | "integer" | "boolean")
            ) && !OBVIOUS.contains(&name.as_str())
                && !explained(def, name, value)
                && explanation(def.name, name).is_none()
        })
        .map(|(name, _)| name.clone())
        .collect()
}
