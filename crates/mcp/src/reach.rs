//! Ce qu'une IA voit d'un outil : la forme envoyée à son logiciel, plutôt que celle du code.
//!
//! - [`served`] : description suivie de mots-clés anglais ([`KEYWORDS`]) et schéma complété
//!   ([`arguments`]).
//!   Les logiciels d'IA cherchent un outil dans ces textes, souvent en anglais.
//! - [`problems`] : ce qui empêcherait un logiciel de montrer ou d'accepter un outil. Les tests
//!   le demandent pour chaque outil du moteur, de l'éditeur et du serveur.
//! - [`signature`] : les arguments d'un outil en une ligne, pour s'en servir sans autre lecture.
//! - [`compact`] : une réponse JSON sans l'indentation, que l'IA paierait en contexte.

use serde_json::{Map, Value, json};

use crate::{ToolDef, arguments};

/// Au-delà, Claude Code coupe une description ou les instructions sans le dire (longueur en
/// unités UTF-16, relevée le 27 décembre 2026).
pub const TEXT_LIMIT: usize = 2048;
/// Nom d'outil le plus long : les logiciels y ajoutent `mcp__simpleengine__` et s'arrêtent à 64.
const NAME_LIMIT: usize = 64 - "mcp__simpleengine__".len();
/// Longueur d'une [`signature`], en caractères.
const SIGNATURE_LIMIT: usize = 420;

/// Nom d'un outil, ou début de nom terminé par « _ » → mots anglais qu'une IA emploie pour le
/// chercher. La première ligne qui correspond compte : les plus précises d'abord.
const KEYWORDS: &[(&str, &str)] = &[
    // Scène et exécution.
    ("create_entity", "add object, spawn, cube, light, 3d model"),
    ("delete_entity", "remove object"),
    ("attach_entity", "parent, child, hierarchy, follow"),
    ("set_component", "edit object, move, change property"),
    ("query_entities", "list objects, find entity, scene content"),
    (
        "describe_component",
        "component fields, schema, documentation",
    ),
    ("move_entities", "move object, translate, position"),
    ("run", "play, start game"),
    ("get_logs", "errors, console, debug output"),
    ("screenshot", "capture image, see the scene"),
    (
        "culling_show",
        "frustum culling, occlusion culling, freeze camera, what is rendered, debug view",
    ),
    (
        "set_game_view",
        "second monitor, dual screen, game window, play mode view",
    ),
    (
        "list_play_changes",
        "live edit, play mode changes, tweak while playing",
    ),
    (
        "keep_play_changes",
        "apply play mode changes, save live edits",
    ),
    (
        "discard_play_changes",
        "revert play mode changes, drop live edits",
    ),
    ("press_action", "simulate input, keyboard, play the game"),
    ("record_video", "capture gameplay clip"),
    ("tester_", "automatic playtest, qa bot, find bugs"),
    ("auto_tune", "optimize graphics, improve fps, frame rate"),
    ("get_render_profile", "why slow, gpu cost, fps"),
    (
        "performance_report",
        "why is my game slow, lag, low fps, stutter, frame drops, bottleneck",
    ),
    (
        "performance_timeline",
        "fps over time, frame time graph, cpu ram gpu usage history, statistics",
    ),
    (
        "performance_memory",
        "what uses memory, ram full, vram, memory leak",
    ),
    (
        "performance_compare",
        "before after, faster or slower, regression",
    ),
    (
        "performance_record",
        "recorded play sessions, telemetry, black box, marker",
    ),
    (
        "get_hardware",
        "computer specs, cpu model, gpu, ram size, system info",
    ),
    ("profile_", "performance profiling, slow, cpu time"),
    ("get_profile", "performance profiling, slow, cpu time"),
    ("get_tick_profile", "performance, slow, cpu time"),
    ("gpu_timings", "performance, slow, gpu time"),
    ("set_render_quality", "graphics quality preset, fps"),
    ("compress_textures", "compress, smaller files, memory"),
    (
        "set_render_effect",
        "post processing, bloom, shadows, exposure, fog, depth of field, blur",
    ),
    ("set_upscaling", "resolution, fps, performance"),
    ("set_raytracing", "ray tracing, reflections, path tracing"),
    ("apply_color_look", "color grading, mood, filter"),
    // Scripts.
    ("write_script", "code, luau, lua, gameplay logic"),
    ("add_script", "code, luau, lua, behaviour"),
    ("check_script", "syntax error, lint"),
    ("script_api", "luau functions, documentation, reference"),
    ("debug_", "debugger, breakpoint, step"),
    // Monde.
    ("terrain_", "landscape, ground, mountain, heightmap, cave"),
    ("river_", "river, stream, water, flood"),
    ("rock_", "rocks, cliff, canyon, desert"),
    ("city_", "town, buildings, streets, roads"),
    ("vegetation_", "trees, grass, forest, foliage"),
    ("trees_forest", "forest, woods, many trees"),
    ("trees_", "tree growth, cut, storm"),
    ("plants_", "crops, field, garden, farming"),
    ("animals_", "animals, herd, flock, birds, fish"),
    ("season_", "seasons, winter, spring, calendar"),
    ("set_season", "winter, spring, summer, autumn"),
    ("set_time_of_day", "sunset, sunrise, night, day cycle, sun"),
    ("set_weather", "rain, snow, storm, fog, sunny"),
    ("make_it_rain", "rain, storm, wet, puddles, thunder"),
    ("add_weather", "clouds, storm, weather front"),
    ("set_sky", "clouds, sky, atmosphere"),
    ("place_sky", "real sun, moon, stars, location, date"),
    ("sea_", "ocean, sea, waves, tide, beach"),
    ("liquid_", "water, oil, honey, pour, fluid"),
    ("loose_", "sand, deep snow, mud, footprints, tracks"),
    ("soil_", "sand, snow, mud test"),
    ("proc_", "procedural generation, dungeon, maze, village"),
    ("world_sounds", "ambience, footsteps, impact sounds"),
    ("set_world_sounds", "ambience, footsteps, impact sounds"),
    ("world_", "open world, streaming, level, map"),
    ("nav_path", "find a path, route, way"),
    ("nav_", "navigation mesh, pathfinding"),
    ("crowd_", "pedestrians, people, queue, evacuation"),
    ("build_place", "building, construction, wall, floor"),
    ("furniture_", "house, room, decoration"),
    // Matières et phénomènes.
    ("fire_", "fire, smoke, flames, sparks, explosion"),
    ("heat_", "burn, fire, temperature, melting"),
    ("gas_blast", "explosion, bomb, blast"),
    ("gas_", "pressure, gas, balloon, piston"),
    (
        "electric_",
        "electricity, circuit, light switch, battery, wire",
    ),
    ("wind_cloth", "flag, curtain, cloth, sail"),
    ("set_wind", "wind, breeze, gust"),
    ("rope_", "rope, cable, chain, swing"),
    ("bridge_", "suspension bridge"),
    ("machine_", "gears, crane, winch, hydraulics"),
    ("mechanism_", "door, elevator, piston, moving platform"),
    ("joint_", "hinge, spring, constraint, motor"),
    ("physics_raycast", "line of sight, detect wall, hit test"),
    ("physics_", "collision, rigid body, gravity"),
    ("collider_", "collision shape, physics body"),
    ("destruction_", "break, shatter, glass, fracture"),
    ("structure_", "building collapse, demolition"),
    ("soft_body", "jelly, deformable"),
    ("wear_", "rust, dirt, scratches, aging, weathering"),
    ("patine_", "material, texture, wood, metal, stone"),
    ("material_from_text", "material, texture, shader"),
    ("matter_", "real material properties, density, steel, wood"),
    ("write_shader", "custom shader, wgsl, visual effect"),
    ("effect_from_text", "particles, vfx, magic"),
    (
        "light_bake",
        "baked lighting, lightmap, precomputed global illumination, static light",
    ),
    ("light_", "lamp, spotlight, lighting"),
    ("lights_", "lamp, many lights, lighting"),
    // Personnages.
    ("figure_", "realistic human, person, character"),
    ("character_", "character, avatar, customization, hero"),
    ("clothes_", "outfit, dress, shirt, clothing"),
    ("lipsync_", "talking, speech, mouth, voice line"),
    ("face_", "facial expression, emotion, smile"),
    ("mirror_", "facial capture, face tracking"),
    ("hand_", "grab, pick up, throw, carry"),
    ("gesture_", "climb, swim, jump, parkour"),
    ("ragdoll_", "ragdoll, fall, push"),
    ("body_fall", "ragdoll, falling, stairs"),
    ("anim_", "animation, walk, run, idle"),
    ("pantin_", "keyframe animation editor, pose, rig"),
    ("allure_", "motion matching, walk, run"),
    (
        "creature_",
        "monster, legged creature, walking robot, dragon",
    ),
    // PNJ et systèmes de jeu.
    ("create_npc", "enemy, npc, character, villager"),
    ("npc_remember", "npc memory, remembers conversations"),
    ("npc_memories", "npc memory, remembers conversations"),
    ("npc_", "npc, enemy, villager, chat"),
    ("senses_", "guard, stealth, enemy sees, hears"),
    ("brain_", "neural network, train ai, machine learning"),
    ("talk_", "dialogue model, chatbot npc"),
    ("create_quest", "quest, mission, reward"),
    ("quest_", "quest, mission, objective"),
    ("dialogue_", "conversation, choices"),
    ("inventory_", "items, bag, loot"),
    ("wallet_", "money, coins, gold"),
    ("shop_", "store, merchant, buy, sell"),
    ("craft_", "crafting, recipe"),
    ("skill_", "experience, level up"),
    ("survival_", "hunger, thirst, health"),
    ("lives_", "town life, villagers, schedule, rumors"),
    ("life_", "needs, sims, daily routine"),
    ("mmo_", "class, raid, tank, healer"),
    ("auction_", "auction house, market"),
    ("director_", "difficulty, pacing"),
    ("save_", "save game, progress, slot"),
    // Véhicules.
    (
        "horn_sound",
        "car horn, truck air horn, ship siren, foghorn, honk",
    ),
    ("vehicle_spawn", "car, truck, drive, add vehicle"),
    (
        "vehicle_design",
        "car, plane, boat, helicopter, train, custom vehicle",
    ),
    (
        "vehicle_set_params",
        "tuning, suspension, grip, engine power",
    ),
    ("vehicle_damage", "crash damage, dent, deformation"),
    ("vehicle_", "car, truck, plane, boat, driving"),
    ("race_", "racing game, track, laps, checkpoints"),
    ("space_", "spaceship, planet, orbit, gravity"),
    ("trail_", "recorded path, ghost, replay route"),
    // Image et son.
    ("sprite_", "pixel art, 2d image, draw"),
    ("tilemap_", "2d level, tiles, platformer"),
    ("cine_", "cutscene, cinematic, camera path"),
    ("photo_object", "photo to 3d model"),
    ("photo_", "camera, lens, picture"),
    ("replay_", "replay, record gameplay"),
    ("generate_model", "3d model, mesh"),
    ("blender_", "blender, 3d model, import"),
    ("generate_texture", "texture, image"),
    ("generate_sound", "sound effect, sfx"),
    ("check_sound", "sound effect, sfx, audio file"),
    ("set_music_state", "background music, soundtrack"),
    ("generate_music", "background music, soundtrack"),
    ("audio_", "sound, volume, mixer"),
    ("set_audio_", "sound, volume, mixer"),
    (
        "set_frame_pacing",
        "fps cap, vsync, latency, frame generation, interpolation, smooth",
    ),
    // Interface et touches.
    ("ui_write_screen", "menu, hud, button, score, health bar"),
    ("ui_add_minimap", "minimap, radar"),
    ("ui_import_template", "main menu, pause menu, hud template"),
    ("ui_", "menu, hud, screen, button"),
    ("loading_", "loading screen, progress bar"),
    ("set_input_action", "key binding, controls, remap, gamepad"),
    (
        "set_touch_controls",
        "virtual joystick, on-screen buttons, phone",
    ),
    ("set_accessibility", "colorblind, subtitles, text size"),
    ("check_accessibility", "colorblind, contrast"),
    ("set_translation", "localization, language, translate"),
    ("translation_", "localization, language, translate"),
    // Projet, partage, serveur.
    ("create_project", "new game, start from template"),
    ("create_game", "whole game from a description"),
    ("import_asset", "import model, glb, image, sound file"),
    (
        "asset_folder",
        "folders, directory, subfolder, project files, browse",
    ),
    (
        "asset_organize",
        "organize, tidy up, sort files into folders, clean project",
    ),
    ("asset_move", "move file, rename, folder, organize"),
    ("prefab_", "reusable object, blueprint, template"),
    (
        "build_game",
        "export, exe, windows, linux, android, package",
    ),
    ("publish_", "share game, web page, release"),
    ("play_multiplayer", "online test, two players"),
    ("make_multiplayer", "online, co-op, server"),
    ("invite_", "invite friends, join code"),
    ("deploy_", "host server, production"),
    ("admin_", "moderation, server admin"),
    ("mod_", "modding, workshop"),
    ("git_", "version control, commit"),
    ("collab_", "live editing together"),
    ("team_", "team project, shared work"),
    ("steam_", "achievements, leaderboard"),
];

/// Outils à montrer d'emblée par un logiciel qui charge les autres à la demande.
const ALWAYS_SHOWN: &[&str] = &[
    "find_tools",
    "tech_guide",
    "query_entities",
    "create_entity",
    "set_component",
    "describe_component",
    "run",
    "stop",
    "get_logs",
    "screenshot",
];

/// L'outil doit-il être montré d'emblée ?
pub(crate) fn always_shown(name: &str) -> bool {
    ALWAYS_SHOWN.contains(&name)
}

/// Mots anglais d'un outil, vides s'il n'en a pas.
pub(crate) fn keywords(name: &str) -> &'static str {
    KEYWORDS
        .iter()
        .find(|(start, _)| name == *start || (start.ends_with('_') && name.starts_with(start)))
        .map_or("", |(_, words)| words)
}

fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Une liste sans `items` est refusée par plusieurs logiciels, avec toute la conversation.
fn complete(schema: &mut Value) {
    let Some(map) = schema.as_object_mut() else {
        return;
    };
    if map.get("type").and_then(Value::as_str) == Some("array") && !map.contains_key("items") {
        map.insert("items".to_owned(), json!({}));
    }
    if let Some(items) = map.get_mut("items") {
        complete(items);
    }
    if let Some(properties) = map.get_mut("properties").and_then(Value::as_object_mut) {
        properties.values_mut().for_each(complete);
    }
    for choice in ["anyOf", "oneOf"] {
        if let Some(list) = map.get_mut(choice).and_then(Value::as_array_mut) {
            list.iter_mut().for_each(complete);
        }
    }
}

/// Description et schéma tels qu'ils partent vers le logiciel d'IA.
pub(crate) fn served(def: &ToolDef) -> (String, Map<String, Value>) {
    let mut description = def.description.to_owned();
    let words = keywords(def.name);
    if !words.is_empty() {
        description.push_str(&format!(" Keywords: {words}."));
    }
    let mut schema = def.schema.clone();
    complete(&mut schema);
    let mut schema = match schema {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    arguments::explain(def, &mut schema);
    (description, schema)
}

fn check_schema(schema: &Value, path: &str, found: &mut Vec<String>) {
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        for (name, value) in properties {
            let plain = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
            if name.is_empty() || name.len() > 64 || !name.chars().all(plain) {
                found.push(format!(
                    "argument « {path}{name} » : 1 à 64 lettres sans accent, chiffres, « _ », « . » ou « - »"
                ));
            }
            check_schema(value, &format!("{path}{name}."), found);
        }
        for name in schema["required"].as_array().into_iter().flatten() {
            if !name.as_str().is_some_and(|n| properties.contains_key(n)) {
                found.push(format!("argument requis {path}{name} absent du schéma"));
            }
        }
    }
    if let Some(items) = schema.get("items") {
        check_schema(items, path, found);
    }
}

/// Ce qui empêcherait un logiciel d'IA de montrer ou d'accepter cet outil. Vide : rien.
#[must_use]
pub fn problems(def: &ToolDef) -> Vec<String> {
    let mut found = Vec::new();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if def.name.len() > NAME_LIMIT || !def.name.chars().all(plain) {
        found.push(format!(
            "nom : {NAME_LIMIT} caractères au plus, lettres sans accent, chiffres et « _ »"
        ));
    }
    let (description, schema) = served(def);
    if length(&description) > TEXT_LIMIT {
        found.push(format!(
            "description de {} caractères, mots-clés compris : au-delà de {TEXT_LIMIT}, la fin \
             n'est pas lue ; mettre le détail dans la réponse d'un outil de lecture",
            length(&description)
        ));
    }
    // Une condition à la racine du schéma est refusée par l'API de Claude.
    for word in ["anyOf", "oneOf", "allOf"] {
        if schema.contains_key(word) {
            found.push(format!("« {word} » à la racine du schéma"));
        }
    }
    let digit = |rest: &str| rest.starts_with(|c: char| c.is_ascii_digit());
    if def.description.split("hase ").skip(1).any(digit) {
        found.push(
            "description : un numéro de phase de la feuille de route n'aide pas une IA".into(),
        );
    }
    check_schema(&Value::Object(schema), "", &mut found);
    for name in arguments::unexplained(def) {
        found.push(format!(
            "argument « {name} » sans explication : une « description » dans le schéma, avec \
             l'unité et la valeur par défaut"
        ));
    }
    found
}

fn type_name(schema: &Value) -> String {
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        let mut names: Vec<String> = values.iter().take(8).map(Value::to_string).collect();
        if values.len() > names.len() {
            names.push("…".to_owned());
        }
        return names.join("|");
    }
    match schema.get("type") {
        Some(Value::String(kind)) if kind == "array" => match schema.get("items") {
            Some(items) if items.get("type").is_some() => format!("[{}]", type_name(items)),
            _ => "array".to_owned(),
        },
        Some(Value::String(kind)) => kind.clone(),
        Some(Value::Array(kinds)) => kinds
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("|"),
        _ => "any".to_owned(),
    }
}

/// Arguments d'un outil en une ligne, les requis d'abord : `id: integer, speed?: number`.
#[must_use]
pub fn signature(schema: &Value) -> String {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return String::new();
    };
    let required = |name: &str| {
        schema["required"]
            .as_array()
            .is_some_and(|r| r.iter().any(|v| v == name))
    };
    let (needed, optional): (Vec<_>, Vec<_>) =
        properties.iter().partition(|(name, _)| required(name));
    let mut out = String::new();
    for (i, (name, value)) in needed.iter().chain(&optional).enumerate() {
        let mark = if required(name) { "" } else { "?" };
        let one = format!("{name}{mark}: {}", type_name(value));
        // Les requis sont toujours là, même quand le reste ne tient pas.
        if i >= needed.len() && out.len() + one.len() > SIGNATURE_LIMIT {
            out.push_str(&format!(", … ({} de plus)", properties.len() - i));
            break;
        }
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&one);
    }
    out
}

/// Réponse JSON écrite sur une ligne ; tout autre texte reste tel quel. Les nombres et les
/// chaînes sont recopiés au caractère près.
pub(crate) fn compact(text: String) -> String {
    let start = text.trim_start();
    if !start.starts_with(['{', '['])
        || !text.contains('\n')
        || serde_json::from_str::<serde::de::IgnoredAny>(&text).is_err()
    {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let (mut inside, mut escaped) = (false, false);
    for c in text.chars() {
        if inside {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                inside = false;
            }
            continue;
        }
        match c {
            '"' => {
                inside = true;
                out.push(c);
            }
            c if c.is_ascii_whitespace() => {}
            ',' | ':' => {
                out.push(c);
                out.push(' ');
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_reaches_the_ai_whole() {
        let wrong: Vec<String> = crate::tool_defs()
            .iter()
            .flat_map(|d| problems(d).into_iter().map(|p| format!("{} : {p}", d.name)))
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert!(length(crate::server::INSTRUCTIONS) <= TEXT_LIMIT);
        assert!(length(crate::server::SHORT_INSTRUCTIONS) <= TEXT_LIMIT);
    }

    #[test]
    fn keywords_name_tools_that_exist() {
        // Ceux de l'éditeur et du serveur ne sont pas connus ici.
        let elsewhere = [
            "tester_",
            "add_script",
            "move_entities",
            "create_project",
            "play_multiplayer",
            "make_multiplayer",
            "invite_",
            "admin_",
            "collab_",
            "team_",
            "culling_show",
            "set_game_view",
            "list_play_changes",
            "keep_play_changes",
            "discard_play_changes",
        ];
        let defs = crate::tool_defs();
        for (start, _) in KEYWORDS {
            assert!(
                elsewhere.contains(start) || defs.iter().any(|d| d.name.starts_with(start)),
                "mots-clés sans outil : {start}"
            );
        }
        assert!(keywords("river_create").contains("stream"));
        assert_eq!(keywords("run_script_tests"), "");
    }

    #[test]
    fn a_schema_is_completed_and_summed_up() {
        let mut schema = json!({ "type": "object", "properties": {
            "speed": { "type": "number" },
            "ids": { "type": "array" },
            "kind": { "enum": ["a", "b"] },
            "to": { "type": ["integer", "null"] },
        }, "required": ["ids"] });
        complete(&mut schema);
        assert_eq!(schema["properties"]["ids"]["items"], json!({}));
        assert_eq!(
            signature(&schema),
            "ids: array, speed?: number, kind?: \"a\"|\"b\", to?: integer|null"
        );
    }

    #[test]
    fn compact_changes_the_layout_only() {
        let value = json!({ "texte": "a : b,\n \"c\" \\", "n": [1.5, -2, 1e-7], "vide": {} });
        let pretty = serde_json::to_string_pretty(&value).unwrap();
        let short = compact(pretty.clone());
        assert!(
            short.len() < pretty.len() && !short.contains('\n'),
            "{short}"
        );
        assert_eq!(serde_json::from_str::<Value>(&short).unwrap(), value);
        for text in ["{ pas du JSON\n", "une phrase\nsur deux lignes"] {
            assert_eq!(compact(text.to_owned()), text);
        }
    }
}
