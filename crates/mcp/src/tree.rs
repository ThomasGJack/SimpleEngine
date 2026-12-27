//! Fichiers d'arbres (phase 178) : `tree_export` écrit une recette `.setree` ou un `.glb`. Poser,
//! couper et débiter passent par les services `trees_*` de `se_gameplay`.

use se_command::{Command, EntityId};
use se_ecs::Model3d;
use se_tree::{Detail, Recipe, Shape};
use serde_json::{Map, Value, json};

use crate::ToolContent;
use crate::ToolHints;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};

pub(crate) const TOOLS: &[&str] = &["tree_export"];

/// Définitions des outils.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "tree_export",
        description: "Écrit un arbre dans les assets, à partir d'une phrase ou d'un arbre de la scène (`entity`) : `.setree` (recette lisible de quelques lignes, à donner à Model3d ou ScatterField ; bouge au vent et se simplifie au loin) ou `.glb` (triangles et images, pour Blender ou un autre logiciel). Annulable ; `confirm: true` pour écraser.",
        schema: object(
            json!({
                "out": { "type": "string", "description": "fichier à écrire, ex. arbres/vieux_chene.setree ou models/sapin.glb" },
                "phrase": { "type": "string", "description": "arbre voulu, en mots" },
                "recipe": { "type": "object", "description": "recette complète, comme dans un .setree ; à la place de `phrase`" },
                "seed": { "type": "integer", "minimum": 0, "description": "graine, avec `phrase`" },
                "entity": { "type": "integer", "minimum": 1, "description": "ID d'un arbre de la scène" },
                "detail": { "type": "string", "enum": ["full", "medium", "light"], "description": "finesse du .glb (défaut medium)" },
                "confirm": { "type": "boolean" }
            }),
            &["out"],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::OVERWRITE,
    }]
}

impl ToolContext<'_> {
    fn tree_export(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "out")?;
        let shape = self.tree_asked(args)?;
        let recipe = &shape.recipe;
        let (ext, bytes) = if rel.to_ascii_lowercase().ends_with(".glb") {
            let detail = match args.get("detail").and_then(Value::as_str) {
                Some("full") => Detail::Near,
                None | Some("medium") => Detail::Step(1),
                Some("light") => Detail::Step(2),
                Some(other) => {
                    return Err(format!(
                        "detail « {other} » inconnu : full, medium ou light"
                    ));
                }
            };
            (
                "glb",
                se_look::tree_glb(&shape, detail).map_err(|e| e.to_string())?,
            )
        } else {
            ("setree", recipe.to_json().into_bytes())
        };
        let path = safe_path(self.assets_root, rel, ext)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "« {rel} » existe déjà : ajoutez \"confirm\": true pour l'écraser"
            ));
        }
        let size = bytes.len();
        self.execute(
            client,
            "tree_export",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(bytes),
            },
        )?;
        let summary = format!("arbre écrit dans « {rel} » ({size} octets)");
        let value = json!({ "path": rel, "bytes": size, "recipe": recipe });
        Ok((
            vec![ToolContent::Text(summary.clone()), json_text(&value)],
            summary,
        ))
    }

    fn tree_asked(&mut self, args: &Map<String, Value>) -> Result<Shape, String> {
        if let Some(phrase) = args.get("phrase").and_then(Value::as_str) {
            let seed = args.get("seed").and_then(Value::as_u64);
            let recipe = Recipe::from_phrase(phrase, seed).map_err(|e| e.to_string())?;
            return Ok(recipe.into());
        }
        if let Some(recipe) = args.get("recipe") {
            let recipe = Recipe::from_json(&recipe.to_string()).map_err(|e| e.to_string())?;
            return Ok(recipe.into());
        }
        let Some(id) = args.get("entity").and_then(Value::as_u64) else {
            return Err("donner `phrase` (« un vieux chêne »), `recipe` ou `entity`".to_owned());
        };
        let world = &mut self.engine.world;
        let entity = se_ecs::find_entity(world, EntityId(id))
            .ok_or_else(|| format!("entité {id} introuvable"))?;
        let model = (world.get::<Model3d>(entity))
            .map(|m| m.model.clone())
            .unwrap_or_default();
        let root = self.assets_root;
        se_look::tree_shape(&model, || {
            std::fs::read_to_string(se_core::asset_path(root, &model))
        })
        .ok_or_else(|| format!("l'entité {id} n'est pas un arbre (modèle « {model} »)"))?
        .map_err(|e| e.to_string())
    }
}

/// Modèles différents d'un même arbre dans un semis.
const FAMILY: usize = 8;

/// Modèle de la `n`-ième plante d'un semis : un arbre de la même famille, ou `model` tel quel si ce
/// n'est pas un arbre d'une phrase.
pub(crate) fn in_family(model: &str, n: usize) -> String {
    match Shape::from_model(model) {
        Some(Ok(shape)) => {
            let rank = se_tree::pick(n as u64, FAMILY) as u32;
            Shape::from(shape.recipe.variant(rank)).model()
        }
        _ => model.to_owned(),
    }
}

/// Outils d'arbres ; `None` si `tool` n'en fait pas partie.
pub(crate) fn call(
    ctx: &mut ToolContext<'_>,
    client: &str,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    (tool == "tree_export").then(|| ctx.tree_export(client, args))
}
