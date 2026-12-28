//! Phase 77 : outils de Figure, le créateur de personnage réaliste.
//!
//! Une Figure vit dans l'ECS (composant « Figure ») à côté du « Character » de la phase 32
//! qui en est déduit pour le rendu. Toutes les modifications passent par `Command`
//! (annulables, journalisées) ; `figure_save` écrit le `.sefigure` par `Command::WriteFile`.

use std::sync::LazyLock;

use se_character::{
    BEARD_STYLES, BODY_SLIDERS, Catalog, FACE_PRESETS, FACE_SLIDERS, FIGURE_EXTENSION, Figure,
    HAIR_STYLES, OUTFIT_SLOTS,
};
use se_command::{Command, EntityId, entity_by_id};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Outils de ce module (pour le catalogue).
pub(crate) const TOOLS: &[&str] = &["figure_create", "figure_set", "figure_save", "figure_lods"];

fn help() -> String {
    let presets: Vec<&str> = FACE_PRESETS.iter().map(|(n, _)| *n).collect();
    format!(
        "Curseurs du corps (-1..1) : {}. Curseurs du visage (-1..1) : {}. Visages types (blend, 0..1) : {}. Peau (`skin`) : teinte #rrggbb, ou melanine (0..0.5) et sang (0..0.12) dont la couleur est calculée ; gras, sueur, pores, rides, rousseur, rougeurs (0..1), maquillage. Origines des traits (`face.origines`, parts 0..1) : {}. Coiffures : {}, avec longueur (m), boucles et densite (0..1). Barbes : {}. Yeux : iris #rrggbb, pupille (0..1 ; 0.5 suit seule la lumière), humidite. Tenue : {}.",
        BODY_SLIDERS.join(", "),
        FACE_SLIDERS.join(", "),
        presets.join(", "),
        se_character::ORIGINS.join(", "),
        HAIR_STYLES.join(", "),
        BEARD_STYLES.join(", "),
        OUTFIT_SLOTS.join(", ")
    )
}

static CREATE_HELP: LazyLock<String> = LazyLock::new(|| {
    format!(
        "Crée un personnage réaliste (entité Figure + Character + Transform3d). `description` : texte en français (« vieille femme rousse aux yeux verts, petite et mince, en pull ») ; ce qu'il précise est respecté, le reste est tiré depuis `seed`. Sinon `figure` (objet complet), `from` (.sefigure) ou tirage au hasard. `name`, `position` [x, y, z]. Renvoie l'ID, la Figure, les mots compris et ignorés. Annulable. {}",
        help()
    )
});

static SET_HELP: LazyLock<String> = LazyLock::new(|| {
    format!(
        "Modifie une Figure par un objet partiel `patch` fusionné (ex. {{\"body\": {{\"poids\": 0.4}}, \"face\": {{\"blend\": {{\"anguleux\": 1}}}}, \"skin\": {{\"rides\": 0.8}}, \"hair\": {{\"style\": \"boucle\"}}}} ; null retire une clé). Le Character de rendu est recalculé. Annulable. {}",
        help()
    )
});

fn id_schema() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "ID de l'entité Figure" })
}

/// Définitions des outils de la phase 77.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "figure_create",
            description: CREATE_HELP.as_str(),
            schema: object(
                json!({
                    "description": { "type": "string" },
                    "seed": { "type": "integer", "minimum": 0 },
                    "figure": { "type": "object" },
                    "from": { "type": "string" },
                    "name": { "type": "string" },
                    "position": { "type": "array", "items": { "type": "number" } }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "figure_set",
            description: SET_HELP.as_str(),
            schema: object(
                json!({ "id": id_schema(), "patch": { "type": "object" } }),
                &["id", "patch"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "figure_save",
            description: "Sauvegarde la Figure d'une entité dans un fichier .sefigure (JSON lisible) relatif aux assets. `confirm: true` pour écraser.",
            schema: object(
                json!({
                    "id": id_schema(),
                    "path": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["id", "path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "figure_lods",
            description: "Niveaux de détail automatiques d'une Figure (`id` ou `path` .sefigure) : distance, triangles, mèches de cheveux, cartes, carte de peau, yeux, dents ; avec `skin_map: true`, renvoie aussi la carte de détail de la peau en PNG (R pores, G rides, B taches, A maquillage), côté `size` (défaut 256).",
            schema: object(
                json!({
                    "id": id_schema(),
                    "path": { "type": "string" },
                    "skin_map": { "type": "boolean" },
                    "size": { "type": "integer", "minimum": 16, "maximum": 2048 }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn invalid(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn entity_id(args: &Map<String, Value>) -> Result<EntityId, String> {
    args.get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant (entier ≥ 1 attendu)".to_owned())
}

fn encode_png(rgba: Vec<u8>, size: u32) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(size, size, rgba).ok_or("carte de taille incohérente")?;
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("encodage PNG impossible : {e}"))?;
    Ok(out)
}

impl ToolContext<'_> {
    pub(crate) fn call_figure(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !TOOLS.contains(&tool) {
            return None;
        }
        if !self.engine.registry.contains("Character") {
            let _ = se_character::register_character_components(&mut self.engine.registry);
        } else if !self.engine.registry.contains("Figure") {
            let _ = self.engine.registry.register::<Figure>("Figure");
        }
        Some(match tool {
            "figure_create" => self.figure_create(client, args),
            "figure_set" => self.figure_set(client, args),
            "figure_save" => self.figure_save(client, args),
            _ => self.figure_lods(args),
        })
    }

    fn figure_catalog(&self) -> Result<Catalog, String> {
        crate::dispatch::bring(self.assets_root, "characters")?;
        Catalog::load(self.assets_root).map_err(invalid)
    }

    fn figure_of(&mut self, id: EntityId) -> Result<Figure, String> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(invalid)?;
        world.get::<Figure>(entity).cloned().ok_or_else(|| {
            format!(
                "l'entité {} n'a pas de composant « Figure » (créer avec figure_create)",
                id.0
            )
        })
    }

    fn figure_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let catalog = self.figure_catalog()?;
        let seed = args.get("seed").and_then(Value::as_u64).unwrap_or_else(|| {
            self.engine.tick_count().wrapping_mul(7919)
                + se_command::existing_ids(&mut self.engine.world).len() as u64
        });
        let mut report = None;
        let mut figure = if let Some(text) = args.get("description").and_then(Value::as_str) {
            let (f, r) = Figure::from_description(text, seed, &catalog);
            report = Some(r);
            f
        } else if let Some(value) = args.get("figure") {
            serde_json::from_value::<Figure>(value.clone())
                .map_err(|e| format!("« figure » invalide : {e}"))?
        } else if let Some(rel) = args.get("from").and_then(Value::as_str) {
            let path = safe_path(self.assets_root, rel, FIGURE_EXTENSION)?;
            Figure::from_file(&path).map_err(invalid)?
        } else {
            Figure::random(&catalog, seed)
        };
        if let Some(name) = args.get("name").and_then(Value::as_str) {
            name.clone_into(&mut figure.name);
        }
        figure.validate(&catalog).map_err(invalid)?;
        let position = args
            .get("position")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>())
            .unwrap_or_default();
        let translation = [0, 1, 2].map(|i| position.get(i).copied().unwrap_or(0.0));
        let value = serde_json::to_value(&figure).map_err(invalid)?;
        let character = serde_json::to_value(figure.to_character(&catalog)).map_err(invalid)?;
        let mut components = se_ecs::SerializedComponents::new();
        components.insert("Name".into(), json!(figure.name));
        components.insert("Transform3d".into(), json!({ "translation": translation }));
        components.insert("Figure".into(), value.clone());
        components.insert("Character".into(), character);
        let out = self.execute(
            client,
            "figure_create",
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )?;
        let summary = format!("Figure « {} » créée (entité {})", figure.name, out["id"]);
        let mut result = json!({ "id": out["id"], "figure": value });
        if let Some(r) = report {
            result["understood"] = json!(r.understood);
            result["ignored"] = json!(r.ignored);
        }
        Ok((vec![json_text(&result)], summary))
    }

    fn figure_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = entity_id(args)?;
        let patch = args
            .get("patch")
            .filter(|p| p.is_object())
            .ok_or("argument « patch » manquant (objet JSON partiel de la Figure)")?;
        let catalog = self.figure_catalog()?;
        let next = self
            .figure_of(id)?
            .patched(patch, &catalog)
            .map_err(invalid)?;
        let value = serde_json::to_value(&next).map_err(invalid)?;
        let character = serde_json::to_value(next.to_character(&catalog)).map_err(invalid)?;
        let set = |name: &str, value: Value| Command::SetComponent {
            id,
            name: name.to_owned(),
            value,
        };
        self.execute(
            client,
            "figure_set",
            Command::Batch {
                label: format!("Figure de l'entité {} modifiée", id.0),
                commands: vec![set("Figure", value.clone()), set("Character", character)],
            },
        )?;
        let summary = format!("Figure de l'entité {} modifiée", id.0);
        Ok((
            vec![json_text(&json!({ "id": id.0, "figure": value }))],
            summary,
        ))
    }

    fn figure_save(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = entity_id(args)?;
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, FIGURE_EXTENSION)?;
        let figure = self.figure_of(id)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez figure_save avec \"confirm\": true pour l'écraser"
            ));
        }
        self.execute(
            client,
            "figure_save",
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some((figure.to_pretty_json() + "\n").into_bytes()),
            },
        )?;
        let summary = format!("Figure {} sauvegardée dans « {rel} »", id.0);
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn figure_lods(&mut self, args: &Map<String, Value>) -> Out {
        let figure = match (args.get("path").and_then(Value::as_str), args.get("id")) {
            (Some(rel), _) => {
                let path = safe_path(self.assets_root, rel, FIGURE_EXTENSION)?;
                Figure::from_file(&path).map_err(invalid)?
            }
            (None, Some(_)) => self.figure_of(entity_id(args)?)?,
            (None, None) => return Err("donner « id » (entité) ou « path » (.sefigure)".into()),
        };
        let lods = figure.lods();
        let mut out = vec![json_text(&json!({
            "name": figure.name,
            "base_strands": figure.base_strands(),
            "lods": lods,
        }))];
        if args.get("skin_map").and_then(Value::as_bool) == Some(true) {
            let size = args
                .get("size")
                .and_then(Value::as_u64)
                .map_or(256, |s| s.clamp(16, 2048) as u32);
            out.push(ToolContent::Png(encode_png(figure.skin_map(size), size)?));
        }
        let summary = format!("{} niveaux de détail pour « {} »", lods.len(), figure.name);
        Ok((out, summary))
    }
}
