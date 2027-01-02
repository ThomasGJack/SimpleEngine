//! `light_bake` : calcule une fois pour toutes la lumière du décor fixe, et branche le fichier
//! obtenu dans la scène (composant `BakedLighting`).

use std::path::Path;

use se_command::{Command, EntityId};
use se_core::Engine;
use se_ecs::{BakedLighting, LIGHT_EXTENSION, LightBake, LightBakeOrder, LightBakeQuality};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Mémoire vidéo d'une lumière précalculée, par défaut (Mo).
pub const LIGHT_MEGABYTES: f32 = 16.0;
/// Temps de calcul d'un appel, par défaut (s).
const SECONDS: f64 = 15.0;

pub(crate) fn def() -> ToolDef {
    ToolDef {
        name: "light_bake",
        description: "Précalcule la lumière du décor fixe : soleil, ciel et lampes, avec tous leurs rebonds, suivis exactement puis rangés dans un fichier `.selight`. Le jeu la lit ensuite presque gratuitement aux qualités low et medium : petits PC, téléphones, navigateur. Le calcul avance par appels de `seconds` secondes : rappeler l'outil avec les mêmes arguments tant que `finished` est faux (`done` : avancement de 0 à 1). À la fin, le fichier est branché dans la scène (composant BakedLighting, annulable) et une capture est jointe. Les objets qui peuvent bouger (véhicules, portes, personnages, objets qui tombent, objets avec un script) sont laissés de côté tout seuls ; `moving` en ajoute. Ils reçoivent quand même la lumière du décor. À refaire après avoir déplacé un mur, une lampe ou le soleil. Si la lumière change en jeu (jour et nuit), la scène s'éclaire en direct d'elle-même ; get_render_settings (`baked_light`) dit si le fichier est lu, et pourquoi. Calcul : carte graphique avec ray tracing ; lecture : toutes.",
        schema: object(
            json!({
                "quality": { "type": "string", "enum": ["draft", "normal", "fine"], "default": "normal", "description": "draft : essai rapide, un peu tacheté ; normal : pour un jeu ; fine : pour publier, plusieurs fois plus long" },
                "seconds": { "type": "number", "minimum": 1, "maximum": 120, "default": SECONDS, "description": "Temps de calcul de cet appel (s)" },
                "file": { "type": "string", "description": "Fichier .selight à écrire, depuis le dossier des assets ; sans lui, celui de la scène, sinon lumiere/decor.selight" },
                "max_megabytes": { "type": "number", "minimum": 1, "maximum": 256, "default": LIGHT_MEGABYTES, "description": "Mémoire vidéo au plus en jeu (Mo) ; moins = lumière moins détaillée" },
                "moving": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "description": "Identifiants d'objets à traiter comme mobiles" },
                "restart": { "type": "boolean", "default": false, "description": "Repartir de zéro au lieu de continuer" }
            }),
            &[],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::CHANGE,
    }
}

/// Lumière précalculée de la scène : son entité et ses réglages.
fn current(engine: &mut Engine) -> Option<(EntityId, BakedLighting)> {
    let world = &mut engine.world;
    (world.query::<(&EntityId, &BakedLighting)>().iter(world))
        .min_by_key(|(id, _)| **id)
        .map(|(id, light)| (*id, light.clone()))
}

/// Fichier où ranger la lumière de la scène ouverte : le sien, sinon un nom encore libre.
#[must_use]
pub fn light_file(engine: &mut Engine, assets: &Path) -> String {
    if let Some((_, light)) = current(engine)
        && !light.file.is_empty()
    {
        return light.file;
    }
    let first = BakedLighting::default().file;
    let stem = first.trim_end_matches(&format!(".{LIGHT_EXTENSION}"));
    (2..1000)
        .map(|n| format!("{stem}-{n}.{LIGHT_EXTENSION}"))
        .fold(None, |found: Option<String>, next| {
            found.or_else(|| (!assets.join(&next).exists()).then_some(next))
        })
        .filter(|_| assets.join(&first).exists())
        .unwrap_or(first)
}

/// Commande qui branche `file` dans la scène ; `None` s'il l'est déjà.
#[must_use]
pub fn light_command(engine: &mut Engine, file: &str) -> Option<Command> {
    let light = BakedLighting {
        file: file.to_owned(),
        enabled: true,
    };
    let value = json!({ "file": file, "enabled": true });
    match current(engine) {
        Some((_, known)) if known == light => None,
        Some((id, _)) => Some(Command::SetComponent {
            id,
            name: "BakedLighting".to_owned(),
            value,
        }),
        None => Some(Command::CreateEntity {
            id: None,
            components: [
                ("Name".to_owned(), json!("lumière précalculée")),
                ("BakedLighting".to_owned(), value),
            ]
            .into_iter()
            .collect(),
            scene_order: None,
        }),
    }
}

fn number(args: &Map<String, Value>, key: &str, default: f64, most: f64) -> Result<f32, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default as f32),
        Some(v) => (v.as_f64())
            .filter(|n| (1.0..=most).contains(n))
            .map(|n| n as f32)
            .ok_or_else(|| format!("« {key} » : nombre de 1 à {most} attendu, reçu {v}")),
    }
}

impl ToolContext<'_> {
    pub(crate) fn light_bake(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let file = match args.get("file") {
            None | Some(Value::Null) => light_file(self.engine, self.assets_root),
            Some(_) => arg_str(args, "file")?.to_owned(),
        };
        safe_path(self.assets_root, &file, LIGHT_EXTENSION)?;
        let quality = match args.get("quality") {
            None | Some(Value::Null) => LightBakeQuality::default(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| format!("« quality » : draft, normal ou fine attendu, reçu {v}"))?,
        };
        let moving = match args.get("moving") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| format!("« moving » : liste d'identifiants attendue, reçu {v}"))?,
        };
        let order = LightBakeOrder {
            file: file.clone(),
            quality,
            max_megabytes: number(args, "max_megabytes", f64::from(LIGHT_MEGABYTES), 256.0)?,
            seconds: number(args, "seconds", SECONDS, 120.0)?,
            restart: args.get("restart").and_then(Value::as_bool) == Some(true),
            moving,
        };
        self.engine.world.insert_resource(LightBake {
            order: Some(order),
            answer: None,
        });
        let captured = self.call_screenshot(&Map::new());
        let bake = self.engine.world.remove_resource::<LightBake>();
        captured?;
        let state = match bake {
            Some(LightBake {
                answer: Some(answer),
                ..
            }) => answer?,
            _ => {
                return Err(
                    "aucun calcul : la scène n'a pas d'objet 3D (Model3d) à éclairer".to_owned(),
                );
            }
        };
        let mut value = serde_json::to_value(&state).map_err(|e| e.to_string())?;
        if !state.finished {
            value["next"] = json!("rappeler light_bake avec les mêmes arguments pour continuer");
            return Ok((
                vec![json_text(&value)],
                format!("lumière calculée à {:.0} %", state.done * 100.0),
            ));
        }
        if let Some(command) = light_command(self.engine, &file) {
            self.execute(client, "light_bake", command)?;
        }
        let (mut content, _) = self.call_screenshot(&Map::new())?;
        content.retain(|c| matches!(c, ToolContent::Png(_)));
        value["entity"] = json!(current(self.engine).map(|(id, _)| id.0));
        value["baked_light"] = (self.engine.world.get_resource::<se_ecs::RenderInfo>())
            .map_or(Value::Null, |info| info.baked_light.clone());
        content.push(json_text(&value));
        Ok((
            content,
            format!(
                "lumière précalculée dans « {file} » : {} objets, {:.1} Mo",
                state.still, state.megabytes
            ),
        ))
    }
}
