//! Outils MCP des foules (phase 33) : réglages `crowd.toml`, statistiques du rendu de foule,
//! foule de test et priorité aux amis.
//!
//! Tout passe par `Command` (annulable) : les réglages par `WriteFile` (le client relit le
//! fichier à chaud), la foule et les amis par des lots de `CreateEntity` / `SetComponent`.

use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{CROWD_SETTINGS_FILE, CrowdPriority, CrowdSettings, CrowdStats};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef};

/// Modèle de la foule de test (généré par `tools/blender/foule.py`, avec `_lod1` et `_lod2`).
pub const TEST_MODEL: &str = "models/personnage_lod0.glb";

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "crowd_settings_get",
            description: "Réglages du rendu de foule (assets/crowd.toml, valeurs par défaut s'il manque) : lod_distances [LOD1, LOD2] et impostor_distance (m, pour 1,8 m vu à 50°), hysteresis, fade_band, detailed_budget (personnages au LOD 0 hors amis), anim_rates (Hz par niveau, 0 = chaque image), max_distance, impostors, shadows, debug_colors (vert LOD 0, jaune LOD 1, orange LOD 2, rouge imposteur, bleu ami), enabled.",
            schema: object(json!({}), &[]),
            permission: Read,
        },
        ToolDef {
            name: "crowd_settings_set",
            description: "Modifie des réglages de foule : `settings` ne contient que les champs à changer (ex. {\"detailed_budget\": 50, \"debug_colors\": true}). Vérifie la cohérence, écrit assets/crowd.toml (relu à chaud par le jeu, annulable par undo). Renvoie les réglages complets.",
            schema: object(
                json!({ "settings": { "type": "object", "description": "Champs de crowd.toml à changer" } }),
                &["settings"],
            ),
            permission: Scenes,
        },
        ToolDef {
            name: "crowd_stats",
            description: "Statistiques de la dernière image du rendu de foule : personnages soumis / hors champ, répartition par niveau [LOD0, LOD1, LOD2, imposteur], amis, rétrogradés faute de budget, appels de dessin, triangles, poses calculées sur le CPU (0 attendu : animation sur GPU), temps CPU de préparation. Rendre une image d'abord (screenshot ou jeu en cours).",
            schema: object(json!({}), &[]),
            permission: Read,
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
                "Transform3d": { "translation": [0.0, 7.0, 17.0] },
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

#[cfg(test)]
mod tests {
    use super::*;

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
