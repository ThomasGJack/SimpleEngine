//! Outils MCP des foules (phase 33) : réglages `crowd.toml`, statistiques du rendu de foule,
//! foule de test et priorité aux amis.
//!
//! Tout passe par `Command` (annulable) : les réglages par `WriteFile` (le client relit le
//! fichier à chaud), la foule et les amis par des lots de `CreateEntity` / `SetComponent`.

use glam::Vec2;
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{CROWD_SETTINGS_FILE, CrowdPriority, CrowdSettings, CrowdStats};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Modèle de la foule de test (généré par `tools/blender/foule.py`, avec `_lod1` et `_lod2`).
pub const TEST_MODEL: &str = "models/personnage_lod0.glb";

/// Met dans le projet un modèle de foule fourni avec le moteur, et ses versions allégées.
pub(crate) fn bring_model(assets: &std::path::Path, path: &str) -> Result<(), String> {
    crate::dispatch::bring(assets, path)?;
    if path == TEST_MODEL {
        for lod in ["models/personnage_lod1.glb", "models/personnage_lod2.glb"] {
            crate::dispatch::bring(assets, lod)?;
        }
    }
    Ok(())
}

impl ToolContext<'_> {
    /// Démarche d'un modèle animé, ses clips reconnus d'après leur nom. `None` : pas de clip de
    /// marche, ou pas d'animation dans ce moteur.
    pub(crate) fn walking_gait(
        &mut self,
        model: &str,
    ) -> Result<Option<se_anim::CrowdGait>, String> {
        crate::dispatch::safe_path(self.assets_root, model, "glb")?;
        // Le modèle du kit est écrit avec la foule : il peut manquer encore.
        if model == crate::nav::NPC_MODEL || !self.engine.registry.contains("CrowdGait") {
            return Ok(None);
        }
        bring_model(self.assets_root, model)?;
        let skeleton = self
            .anim_assets()
            .skeleton(model)
            .map_err(|e| format!("modèle « {model} » : {e}"))?;
        let names: Vec<&str> = skeleton.clips.iter().map(|c| c.name.as_str()).collect();
        Ok(gait_of(&names))
    }
}

fn gait_of(clips: &[&str]) -> Option<se_anim::CrowdGait> {
    let find = |words: &[&str]| {
        let low = |c: &str| c.to_lowercase();
        words
            .iter()
            .find_map(|w| clips.iter().find(|c| low(c) == *w))
            .or_else(|| {
                words
                    .iter()
                    .find_map(|w| clips.iter().find(|c| low(c).contains(w)))
            })
            .map(|c| (*c).to_owned())
    };
    let walk = find(&["marche", "walk"])?;
    Some(se_anim::CrowdGait {
        idle: find(&["repos", "idle", "stand"]).unwrap_or_else(|| walk.clone()),
        run: find(&["course", "run", "sprint"]).unwrap_or_else(|| walk.clone()),
        walk,
        ..se_anim::CrowdGait::default()
    })
}

/// Marche et apparence propres au passant de graine `seed`.
pub(crate) fn walker_components(gait: &se_anim::CrowdGait, seed: u64) -> Map<String, Value> {
    let mut state = seed ^ 0x2545_F491_4F6C_DD1D;
    object_of(json!({
        "Animator": { "clip": gait.idle, "time": unit(&mut state) * 2.0, "speed": 1.0, "looping": true },
        "CrowdGait": gait,
        "CrowdLook": se_ecs::CrowdLook::generate(seed),
    }))
}

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "crowd_settings_get",
            description: "Réglages du rendu de foule (assets/crowd.toml, valeurs par défaut s'il manque) : lod_distances [LOD1, LOD2] et impostor_distance (m, pour 1,8 m vu à 50°), hysteresis, fade_band, detailed_budget (personnages au LOD 0 hors amis), full_distance et full_budget (m et nombre de personnages proches dessinés avec le relief, la rugosité et les images complètes de leur modèle ; 0 = jamais), anim_rates (Hz par niveau, 0 = chaque image), max_distance, impostors, shadows, debug_colors (vert LOD 0, jaune LOD 1, orange LOD 2, rouge imposteur, bleu ami), enabled.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "crowd_settings_set",
            description: "Modifie des réglages de foule : `settings` ne contient que les champs à changer (ex. {\"detailed_budget\": 50, \"debug_colors\": true}). Vérifie la cohérence, écrit assets/crowd.toml (relu à chaud par le jeu, annulable par undo). Renvoie les réglages complets.",
            schema: object(
                json!({ "settings": { "type": "object", "description": "Champs de crowd.toml à changer" } }),
                &["settings"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "crowd_stats",
            description: "Statistiques de la dernière image du rendu de foule : personnages soumis / hors champ, répartition par niveau [LOD0, LOD1, LOD2, imposteur], amis, rétrogradés faute de budget, appels de dessin, triangles, poses calculées sur le CPU (0 attendu : animation sur GPU), temps CPU de préparation. Rendre une image d'abord (screenshot ou jeu en cours).",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "crowd_spawn_test",
            description: "Crée une foule de test en grille : `count` personnages animés (défaut 1000, max 5000) du modèle `model` (défaut models/personnage_lod0.glb, LOD _lod1/_lod2 trouvés seuls), clip `clip` (défaut « marche »), espacement `spacing` m (défaut 1.7), équipements fusionnés `outfit` (défaut chapeau + sac, [] pour aucun), `friends` premiers personnages marqués amis. Ajoute une caméra et une lumière si la scène n'en a pas. Un seul lot annulable.",
            schema: object(
                json!({
                    "count": { "type": "integer", "minimum": 1, "maximum": 5000 },
                    "model": { "type": "string" },
                    "clip": { "type": "string" },
                    "spacing": { "type": "number", "exclusiveMinimum": 0 },
                    "outfit": { "type": "array", "items": { "type": "string" } },
                    "friends": { "type": "integer", "minimum": 0 }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "crowd_set_friends",
            description: "Marque des personnages comme amis (`level` « friend », défaut) ou membres du groupe (« group ») : toujours au LOD maximal, hors budget. `ids` : IDs d'entités ; `clear: true` retire d'abord la marque de tous les autres. Annulable.",
            schema: object(
                json!({
                    "ids": { "type": "array", "items": { "type": "integer", "minimum": 1 } },
                    "level": { "type": "string", "enum": ["friend", "group"] },
                    "clear": { "type": "boolean" }
                }),
                &["ids"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "crowd_spawn_unique",
            description: "Phase 81 (Cohue) : crée une foule de `count` personnages tous différents (défaut 1000, max 5000) qui se promènent : apparence propre à chacun (CrowdLook : teinte de peau, cheveux, couleurs du haut et du bas, taille, carrure, tirées de `seed`), tenues variées (avec ou sans chapeau, sac), boucles de promenade de vitesses différentes (certains s'arrêtent), démarche CrowdGait (clip repos / marche / course et vitesse de lecture choisis d'après le déplacement, sans glissement). Avec un navmesh (nav_build), ils marchent dessus en évitant les obstacles (NavAgent, NavWander) et obéissent à crowd_goto ; sans navmesh, ils suivent des boucles à travers tout. Rendu sur le chemin foule (GPU, LOD, imposteurs recolorés). Ajoute caméra, sol et soleil si la scène est vide. Un seul lot annulable.",
            schema: object(
                json!({
                    "count": { "type": "integer", "minimum": 1, "maximum": 5000 },
                    "seed": { "type": "integer", "minimum": 0 },
                    "model": { "type": "string" },
                    "area": { "type": "number", "exclusiveMinimum": 0, "description": "Côté de la place (m), défaut d'après count" },
                    "outfits": { "type": "array", "items": { "type": "array", "items": { "type": "string" } }, "description": "Tenues possibles (listes de .glb) ; défaut : rien, chapeau, sac, chapeau + sac" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "crowd_look_set",
            description: "Phase 81 : apparence d'un personnage de foule (`id`) : `seed` (nouvelle apparence tirée au sort) ou `look` {skin, top, bottom, hair : [r, g, b] sRGB 0..1, height 0,6..1,5, build 0,6..1,6} (champs absents gardés). Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 }, "seed": { "type": "integer", "minimum": 0 },
                        "look": { "type": "object" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "crowd_uniqueness",
            description: "Phase 81 : compte les personnages de foule (Model3d + Animator) et combien sont uniques (apparence CrowdLook + tenue + modèle) ; liste quelques doublons s'il y en a. Avec crowd_stats (rendu) : vérifier « 1000 personnages tous différents ».",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn text(summary: String, value: &Value) -> Out {
    Ok((
        vec![ToolContent::Text(summary.clone()), json_text(value)],
        summary,
    ))
}

/// Outils de foule ; `None` si `tool` n'en fait pas partie.
pub(crate) fn call(
    ctx: &mut ToolContext<'_>,
    client: &str,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    Some(match tool {
        "crowd_settings_get" => current_settings(ctx).and_then(|s| {
            let value = serde_json::to_value(&s).unwrap_or_default();
            text(format!("réglages de foule ({CROWD_SETTINGS_FILE})"), &value)
        }),
        "crowd_settings_set" => settings_set(ctx, client, args),
        "crowd_stats" => match ctx.engine.world.get_resource::<CrowdStats>() {
            Some(stats) => {
                let value = serde_json::to_value(stats).unwrap_or_default();
                let summary = format!(
                    "{} personnages, niveaux {:?}, {} appels de dessin, {} poses CPU",
                    stats.total, stats.per_level, stats.draw_calls, stats.cpu_pose_samples
                );
                text(summary, &value)
            }
            None => Err(
                "aucune image de foule rendue pour l'instant : créer des personnages \
                 (crowd_spawn_test ou Model3d riggé + Animator) puis appeler screenshot"
                    .to_owned(),
            ),
        },
        "crowd_spawn_test" => spawn_test(ctx, client, args),
        "crowd_set_friends" => set_friends(ctx, client, args),
        "crowd_spawn_unique" => spawn_unique(ctx, client, args),
        "crowd_look_set" => look_set(ctx, client, args),
        "crowd_uniqueness" => uniqueness(ctx),
        _ => return None,
    })
}

fn current_settings(ctx: &ToolContext<'_>) -> Result<CrowdSettings, String> {
    let path = ctx.assets_root.join(CROWD_SETTINGS_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => CrowdSettings::from_toml(&text),
        Err(_) => Ok(CrowdSettings::default()),
    }
}

fn settings_set(ctx: &mut ToolContext<'_>, client: &str, args: &Map<String, Value>) -> Out {
    let Some(Value::Object(changes)) = args.get("settings") else {
        return Err(format!(
            "argument « settings » manquant (objet attendu) ; champs : {}",
            CrowdSettings::FIELDS.join(", ")
        ));
    };
    let mut value = serde_json::to_value(current_settings(ctx)?).unwrap_or_default();
    for (key, v) in changes {
        if !CrowdSettings::FIELDS.contains(&key.as_str()) {
            return Err(format!(
                "champ « {key} » inconnu ; champs : {}",
                CrowdSettings::FIELDS.join(", ")
            ));
        }
        value[key] = v.clone();
    }
    let settings: CrowdSettings =
        serde_json::from_value(value).map_err(|e| format!("réglages de foule invalides : {e}"))?;
    settings.validate()?;
    let path = ctx.assets_root.join(CROWD_SETTINGS_FILE);
    ctx.execute(
        client,
        "crowd_settings_set",
        Command::WriteFile {
            path: path.to_string_lossy().into_owned(),
            contents: Some(settings.to_toml().into_bytes()),
        },
    )?;
    let changed: Vec<&str> = changes.keys().map(String::as_str).collect();
    text(
        format!(
            "{CROWD_SETTINGS_FILE} mis à jour ({}) ; relu à chaud par le jeu",
            changed.join(", ")
        ),
        &serde_json::to_value(&settings).unwrap_or_default(),
    )
}

/// Composants d'un personnage de la grille.
fn agent_components(index: u32, count: u32, spacing: f32, args: &SpawnArgs) -> Map<String, Value> {
    let columns = (count as f32).sqrt().ceil().max(1.0) as u32;
    let (x, z) = ((index % columns) as f32, (index / columns) as f32);
    let half = (columns - 1) as f32 * 0.5;
    let mut components = json!({
        "Name": format!("foule_{index}"),
        "Transform3d": {
            "translation": [(x - half) * spacing, 0.0, -z * spacing * 2.0],
            "rotation": [0.0, (index as f32 * 40.0) % 360.0, 0.0],
            "scale": [1.0, 1.0, 1.0]
        },
        "Model3d": { "model": args.model },
        "Animator": { "clip": args.clip, "time": index as f32 * 0.137, "speed": 1.0, "looping": true },
    });
    if !args.outfit.is_empty() {
        components["CrowdOutfit"] = json!({ "parts": args.outfit });
    }
    if is_friend(index, count, args.friends) {
        components["CrowdPriority"] = json!({ "level": "friend" });
    }
    match components {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Amis de la foule de test : répartis le long de la colonne centrale (du plus proche au plus
/// lointain), pour montrer qu'ils restent au LOD maximal à toute distance.
fn is_friend(index: u32, count: u32, friends: u32) -> bool {
    let columns = (count as f32).sqrt().ceil().max(1.0) as u32;
    let rows = count.div_ceil(columns);
    let friends = friends.min(rows);
    index % columns == columns / 2
        && (0..friends).any(|k| index / columns == (k + 1) * rows / (friends + 1))
}

struct SpawnArgs {
    model: String,
    clip: String,
    outfit: Vec<String>,
    friends: u32,
}

fn spawn_test(ctx: &mut ToolContext<'_>, client: &str, args: &Map<String, Value>) -> Out {
    let count = args.get("count").and_then(Value::as_u64).unwrap_or(1000);
    if !(1..=5000).contains(&count) {
        return Err(format!("« count » = {count} : entre 1 et 5000 attendu"));
    }
    let count = count as u32;
    let spacing = args
        .get("spacing")
        .and_then(Value::as_f64)
        .unwrap_or(1.7)
        .max(0.1) as f32;
    let outfit = match args.get("outfit") {
        None | Some(Value::Null) => {
            vec!["models/chapeau.glb".to_owned(), "models/sac.glb".to_owned()]
        }
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "argument « outfit » : liste de chemins .glb attendue".to_owned())?,
    };
    let spawn = SpawnArgs {
        model: args
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(TEST_MODEL)
            .to_owned(),
        clip: args
            .get("clip")
            .and_then(Value::as_str)
            .unwrap_or("marche")
            .to_owned(),
        outfit,
        friends: args.get("friends").and_then(Value::as_u64).unwrap_or(0) as u32,
    };
    for path in std::iter::once(&spawn.model).chain(&spawn.outfit) {
        crate::dispatch::safe_path(ctx.assets_root, path, "glb")?;
        bring_model(ctx.assets_root, path)?;
        if !ctx.assets_root.join(path).is_file() {
            return Err(format!(
                "modèle « {path} » introuvable dans « {} » (inspect_model pour vérifier)",
                ctx.assets_root.display()
            ));
        }
    }
    let mut commands: Vec<Command> = (0..count)
        .map(|i| Command::CreateEntity {
            id: None,
            components: agent_components(i, count, spacing, &spawn)
                .into_iter()
                .collect(),
            scene_order: None,
        })
        .collect();
    let world = &mut ctx.engine.world;
    let has_camera = world
        .query::<&se_ecs::Camera3d>()
        .iter(world)
        .next()
        .is_some();
    let has_light = world
        .query::<&se_ecs::DirectionalLight>()
        .iter(world)
        .next()
        .is_some();
    let depth = (count as f32 / (count as f32).sqrt().ceil()).ceil() * spacing * 2.0;
    if !has_camera {
        commands.push(Command::CreateEntity {
            id: None,
            components: json!({
                "Name": "camera_foule",
                "Transform3d": { "translation": [0.0, 5.0, 10.0] },
                "Camera3d": { "fov": 50.0, "far": (depth + 60.0).max(300.0), "target": [0.0, 0.0, -depth * 0.4] }
            })
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect(),
            scene_order: None,
        });
    }
    if !has_camera && ctx.assets_root.join("models/sol.glb").is_file() {
        // Scène vide : un sol sous la foule (models/sol.glb fait 120 m de côté).
        let scale = (depth.max(spacing * (count as f32).sqrt()) / 100.0).max(1.0);
        commands.push(Command::CreateEntity {
            id: None,
            components: json!({
                "Name": "sol_foule",
                "Transform3d": { "translation": [0.0, 0.0, -depth * 0.45], "scale": [scale, 1.0, scale] },
                "Model3d": { "model": "models/sol.glb" }
            })
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect(),
            scene_order: None,
        });
    }
    if !has_light {
        commands.push(Command::CreateEntity {
            id: None,
            components: json!({
                "Name": "soleil_foule",
                "DirectionalLight": { "direction": [-0.4, -1.0, -0.3], "intensity": 3.0 }
            })
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect(),
            scene_order: None,
        });
    }
    let out = ctx.execute(
        client,
        "crowd_spawn_test",
        Command::Batch {
            label: format!("foule de test : {count} personnages"),
            commands,
        },
    )?;
    text(
        format!(
            "{count} personnages créés ({}, clip « {} », {} équipement(s), {} ami(s)) ; \
             screenshot puis crowd_stats pour vérifier",
            spawn.model,
            spawn.clip,
            spawn.outfit.len(),
            (0..count)
                .filter(|i| is_friend(*i, count, spawn.friends))
                .count()
        ),
        &out,
    )
}

fn set_friends(ctx: &mut ToolContext<'_>, client: &str, args: &Map<String, Value>) -> Out {
    let ids: Vec<EntityId> = args
        .get("ids")
        .and_then(Value::as_array)
        .ok_or("argument « ids » manquant (liste d'IDs d'entités)")?
        .iter()
        .map(|v| v.as_u64().filter(|id| *id >= 1).map(EntityId))
        .collect::<Option<_>>()
        .ok_or("argument « ids » : entiers ≥ 1 attendus")?;
    let level = args
        .get("level")
        .and_then(Value::as_str)
        .unwrap_or("friend");
    if !matches!(level, "friend" | "group") {
        return Err(format!(
            "« level » = « {level} » : « friend » ou « group » attendu"
        ));
    }
    for id in &ids {
        entity_by_id(&mut ctx.engine.world, *id).map_err(|e| e.to_string())?;
    }
    let mut commands = Vec::new();
    if args.get("clear").and_then(Value::as_bool) == Some(true) {
        let world = &mut ctx.engine.world;
        let marked: Vec<EntityId> = world
            .query::<(&EntityId, &CrowdPriority)>()
            .iter(world)
            .map(|(id, _)| *id)
            .filter(|id| !ids.contains(id))
            .collect();
        commands.extend(marked.into_iter().map(|id| Command::RemoveComponent {
            id,
            name: "CrowdPriority".to_owned(),
        }));
    }
    let removed = commands.len();
    commands.extend(ids.iter().map(|id| Command::SetComponent {
        id: *id,
        name: "CrowdPriority".to_owned(),
        value: json!({ "level": level }),
    }));
    let out = ctx.execute(
        client,
        "crowd_set_friends",
        Command::Batch {
            label: format!("amis de foule : {} entité(s)", ids.len()),
            commands,
        },
    )?;
    text(
        format!(
            "{} entité(s) marquée(s) « {level} » (LOD maximal), {removed} marque(s) retirée(s)",
            ids.len()
        ),
        &out,
    )
}

/// Petit générateur déterministe (SplitMix64) pour placer la foule unique.
fn unit(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

fn object_of(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Composants d'un passant unique (phase 81).
fn unique_components(
    index: u32,
    seed: u64,
    area: f32,
    model: &str,
    outfits: &[Vec<String>],
    gait: &se_anim::CrowdGait,
) -> Map<String, Value> {
    let mut state = seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ u64::from(index);
    let mut r = || unit(&mut state);
    let look = se_ecs::CrowdLook::generate(seed.wrapping_add(u64::from(index) * 7919));
    let half = area * 0.5;
    let center = [(r() - 0.5) * area * 0.8, -half + (r() - 0.5) * area * 0.8];
    let radius = [1.5 + r() * area * 0.15, 1.5 + r() * area * 0.15];
    let speed = if r() < 0.08 { 0.0 } else { 0.8 + r() * 0.9 };
    let pause = if r() < 0.3 { 2.0 + r() * 4.0 } else { 0.0 };
    let outfit = outfits
        .get(((r() * outfits.len() as f32) as usize).min(outfits.len().saturating_sub(1)))
        .cloned()
        .unwrap_or_default();
    let angle = r() * std::f32::consts::TAU;
    let direction = if r() < 0.5 { 1.0 } else { -1.0 };
    let mut components = json!({
        "Name": format!("passant_{index}"),
        "Transform3d": {
            "translation": [center[0] + radius[0] * angle.cos(), 0.0, center[1] + radius[1] * angle.sin()],
            "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]
        },
        "Model3d": { "model": model },
        "Animator": { "clip": if speed > 0.0 { &gait.walk } else { &gait.idle }, "time": r() * 2.0, "speed": 1.0, "looping": true },
        "CrowdLook": serde_json::to_value(look).unwrap_or_default(),
        "CrowdGait": gait,
        "Stroll": { "center": center, "radius": radius, "speed": speed, "angle": angle,
                    "direction": direction, "pause": pause },
    });
    if !outfit.is_empty() {
        components["CrowdOutfit"] = json!({ "parts": outfit });
    }
    object_of(components)
}

/// Remplace la boucle d'un passant par une vraie marche sur le navmesh, à partir d'un point
/// libre de la place, ou de tout le navmesh si la place n'en a pas.
fn walk_on_mesh(components: &mut Map<String, Value>, mesh: &se_nav::NavMesh, area: f32, seed: u64) {
    let mut rng = se_nav::Rng::new(seed);
    let half = area * 0.5;
    let c = mesh.config();
    let zones = [
        (Vec2::new(-half, -area), Vec2::new(half, 0.0)),
        (Vec2::from(c.min), Vec2::from(c.max)),
    ];
    let free = zones.into_iter().find_map(|(low, high)| {
        (0..60).find_map(|_| {
            let p = low + Vec2::new(rng.next_f32(), rng.next_f32()) * (high - low);
            mesh.is_walkable(p).then_some(p)
        })
    });
    let Some(p) = free else {
        return;
    };
    let speed = components
        .remove("Stroll")
        .and_then(|s| s["speed"].as_f64())
        .unwrap_or(0.0);
    components["Transform3d"]["translation"] = json!([p.x, mesh.height(p), p.y]);
    let agent = se_nav::NavAgent {
        speed: if speed > 0.0 { speed as f32 } else { 1.3 },
        ..se_nav::NavAgent::default()
    };
    components.insert("NavAgent".into(), json!(agent));
    // Les immobiles attendent sur place un ordre (crowd_goto).
    if speed > 0.0 {
        let wander = se_nav::NavWander {
            targets: Vec::new(),
            radius: half.max(10.0),
            nearest: 0,
            rng,
        };
        components.insert("NavWander".into(), json!(wander));
    }
}

fn spawn_unique(ctx: &mut ToolContext<'_>, client: &str, args: &Map<String, Value>) -> Out {
    let count = args.get("count").and_then(Value::as_u64).unwrap_or(1000);
    if !(1..=5000).contains(&count) {
        return Err(format!("« count » = {count} : entre 1 et 5000 attendu"));
    }
    let count = count as u32;
    let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(81);
    let model = args
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(TEST_MODEL)
        .to_owned();
    let area = args
        .get("area")
        .and_then(Value::as_f64)
        .map_or_else(|| (count as f32).sqrt() * 2.6, |a| a as f32)
        .max(4.0);
    let outfits: Vec<Vec<String>> = match args.get("outfits") {
        None | Some(Value::Null) => vec![
            Vec::new(),
            vec!["models/chapeau.glb".to_owned()],
            vec!["models/sac.glb".to_owned()],
            vec!["models/chapeau.glb".to_owned(), "models/sac.glb".to_owned()],
        ],
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| "argument « outfits » : liste de listes de .glb attendue".to_owned())?,
    };
    for path in std::iter::once(&model).chain(outfits.iter().flatten()) {
        crate::dispatch::safe_path(ctx.assets_root, path, "glb")?;
        bring_model(ctx.assets_root, path)?;
        if !ctx.assets_root.join(path).is_file() {
            return Err(format!(
                "modèle « {path} » introuvable dans « {} »",
                ctx.assets_root.display()
            ));
        }
    }
    let registry = &ctx.engine.registry;
    for name in ["CrowdGait", "Stroll", "CrowdLook"] {
        if !registry.contains(name) {
            return Err(format!(
                "composant « {name} » non enregistré : l'animation avancée (se_anim) doit être installée"
            ));
        }
    }
    let gait = ctx.walking_gait(&model)?.unwrap_or_default();
    let mesh = (ctx.engine.world)
        .get_resource::<se_nav::NavWorld>()
        .map(|n| &n.mesh);
    let mut commands: Vec<Command> = (0..count)
        .map(|i| {
            let mut components = unique_components(i, seed, area, &model, &outfits, &gait);
            if let Some(mesh) = mesh {
                walk_on_mesh(&mut components, mesh, area, seed.wrapping_add(u64::from(i)));
            }
            Command::CreateEntity {
                id: None,
                components: components.into_iter().collect(),
                scene_order: None,
            }
        })
        .collect();
    let on_mesh = mesh.is_some();
    let world = &mut ctx.engine.world;
    let has_camera = world
        .query::<&se_ecs::Camera3d>()
        .iter(world)
        .next()
        .is_some();
    let has_light = world
        .query::<&se_ecs::DirectionalLight>()
        .iter(world)
        .next()
        .is_some();
    if !has_camera {
        commands.push(Command::CreateEntity {
            id: None,
            components: object_of(json!({
                "Name": "camera_cohue",
                "Transform3d": { "translation": [0.0, area * 0.22 + 3.0, area * 0.18 + 4.0] },
                "Camera3d": { "fov": 55.0, "far": (area * 3.0).max(300.0), "target": [0.0, 0.0, -area * 0.4] }
            }))
            .into_iter()
            .collect(),
            scene_order: None,
        });
        if ctx.assets_root.join("models/sol.glb").is_file() {
            let scale = (area * 1.4 / 100.0).max(1.0);
            commands.push(Command::CreateEntity {
                id: None,
                components: object_of(json!({
                    "Name": "sol_cohue",
                    "Transform3d": { "translation": [0.0, 0.0, -area * 0.5], "scale": [scale, 1.0, scale] },
                    "Model3d": { "model": "models/sol.glb" }
                }))
                .into_iter()
                .collect(),
                scene_order: None,
            });
        }
    }
    if !has_light {
        commands.push(Command::CreateEntity {
            id: None,
            components: object_of(json!({
                "Name": "soleil_cohue",
                "DirectionalLight": { "direction": [-0.4, -1.0, -0.3], "intensity": 3.0 }
            }))
            .into_iter()
            .collect(),
            scene_order: None,
        });
    }
    let out = ctx.execute(
        client,
        "crowd_spawn_unique",
        Command::Batch {
            label: format!("foule unique : {count} personnages"),
            commands,
        },
    )?;
    text(
        format!(
            "{count} personnages tous différents créés (graine {seed}, place de {area:.0} m) ; \
             {} ; run quelques ticks, screenshot puis crowd_stats et crowd_uniqueness",
            if on_mesh {
                "ils marchent sur le navmesh (NavAgent)"
            } else {
                "sans navmesh ils suivent des boucles : nav_build avant cet outil pour qu'ils évitent les obstacles"
            }
        ),
        &json!({ "count": count, "seed": seed, "area": area, "outfits": outfits.len(), "navigation": on_mesh, "batch": out }),
    )
}

fn look_set(ctx: &mut ToolContext<'_>, client: &str, args: &Map<String, Value>) -> Out {
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or("argument « id » manquant ou invalide (entier ≥ 1 attendu)")?;
    let entity = entity_by_id(&mut ctx.engine.world, id).map_err(|e| e.to_string())?;
    let current = ctx
        .engine
        .world
        .get::<se_ecs::CrowdLook>(entity)
        .copied()
        .unwrap_or_default();
    let mut look = match args.get("seed").and_then(Value::as_u64) {
        Some(seed) => se_ecs::CrowdLook::generate(seed),
        None => current,
    };
    if let Some(Value::Object(patch)) = args.get("look") {
        let mut value = serde_json::to_value(look).unwrap_or_default();
        for (k, v) in patch {
            if !["skin", "top", "bottom", "hair", "height", "build"].contains(&k.as_str()) {
                return Err(format!(
                    "champ « {k} » inconnu ; champs : skin, top, bottom, hair, height, build"
                ));
            }
            value[k] = v.clone();
        }
        look = serde_json::from_value(value).map_err(|e| format!("apparence invalide : {e}"))?;
    }
    look.validate()?;
    let value = serde_json::to_value(look).unwrap_or_default();
    ctx.execute(
        client,
        "crowd_look_set",
        Command::SetComponent {
            id,
            name: "CrowdLook".to_owned(),
            value: value.clone(),
        },
    )?;
    text(
        format!("apparence de l'entité {} mise à jour", id.0),
        &value,
    )
}

fn uniqueness(ctx: &mut ToolContext<'_>) -> Out {
    let world = &mut ctx.engine.world;
    let mut query = world.query::<(
        &EntityId,
        &se_ecs::Model3d,
        &se_ecs::Animator,
        Option<&se_ecs::CrowdLook>,
        Option<&se_ecs::CrowdOutfit>,
    )>();
    let mut seen: std::collections::HashMap<String, Vec<u64>> = std::collections::HashMap::new();
    let mut total = 0u32;
    let mut with_look = 0u32;
    for (id, model, _, look, outfit) in query.iter(world) {
        total += 1;
        with_look += u32::from(look.is_some());
        let key = format!(
            "{}|{:?}|{:?}",
            model.model,
            look.map(|l| serde_json::to_string(l).unwrap_or_default()),
            outfit.map(|o| o.parts.clone())
        );
        seen.entry(key).or_default().push(id.0);
    }
    let unique = seen.len() as u32;
    let mut duplicates: Vec<Vec<u64>> = seen.into_values().filter(|ids| ids.len() > 1).collect();
    duplicates.sort();
    duplicates.truncate(5);
    text(
        format!(
            "{total} personnages, {unique} apparences différentes ({with_look} avec CrowdLook)"
        ),
        &json!({ "total": total, "unique": unique, "with_look": with_look, "duplicates": duplicates }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walking_clips_are_found_by_name() {
        let gait = gait_of(&["Idle", "Walk", "Sprint"]).unwrap();
        assert_eq!(
            (&*gait.idle, &*gait.walk, &*gait.run),
            ("Idle", "Walk", "Sprint")
        );
        let gait = gait_of(&["course", "marche", "marche_arriere", "repos"]).unwrap();
        assert_eq!(
            (&*gait.idle, &*gait.walk, &*gait.run),
            ("repos", "marche", "course")
        );
        assert!(gait_of(&["ouvrir"]).is_none());
    }

    #[test]
    fn grid_components_are_complete() {
        let args = SpawnArgs {
            model: TEST_MODEL.to_owned(),
            clip: "marche".to_owned(),
            outfit: vec!["models/chapeau.glb".to_owned()],
            friends: 2,
        };
        let first = agent_components(0, 100, 1.7, &args);
        assert!(!first.contains_key("CrowdPriority"));
        assert!(first.contains_key("CrowdOutfit"));
        assert_eq!(first["Animator"]["clip"], "marche");
        let friends: Vec<u32> = (0..100).filter(|i| is_friend(*i, 100, 2)).collect();
        assert_eq!(
            friends,
            [35, 65],
            "colonne centrale, à 1/3 et 2/3 de la profondeur"
        );
        assert!(agent_components(35, 100, 1.7, &args).contains_key("CrowdPriority"));
    }
}
