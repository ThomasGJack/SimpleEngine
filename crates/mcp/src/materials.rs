//! Phase 23 : outils MCP des matériaux, effets, shaders et styles de rendu.
//!
//! - `material_from_text` : « métal rouillé » → composant `Material3d` (posé sur une entité
//!   si `id` est donné) ;
//! - `effect_from_text` : « feu magique bleu » → nouvelle entité avec `ParticleEmitter` ;
//! - `check_shader` / `write_shader` : shader de surface WGSL vérifié sans GPU, puis écrit
//!   (`Command::WriteFile`, annulable) et relu à chaud par le rendu ;
//! - `set_render_style` : style global (réaliste, cartoon, PS1, peint) ;
//! - phase 74 (Alliage) : `layered_material_from_text` (« voiture rouge vernie, rouillée
//!   sur le bas ») et `set_material_layers` (pile de couches d'une entité).
//!
//! Toute modification passe par `Command` (annulable, notée au journal IA).

use se_command::entity_by_id;
use se_command::{Command, EntityId, assign_ids, id_of};
use se_ecs::{
    LayerKind, LayerMask, Material3d, MaterialLayer, RenderStyle, Style, effect_from_text,
    layered_material_from_text, material_from_text,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolDef};

/// Noms des outils de ce module (groupe « matériaux et effets » du catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "material_from_text",
    "effect_from_text",
    "check_shader",
    "write_shader",
    "set_render_style",
    "layered_material_from_text",
    "set_material_layers",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let styles: Vec<&str> = Style::ALL.iter().map(|s| s.name()).collect();
    let kinds: Vec<&str> = LayerKind::ALL.iter().map(|s| s.name()).collect();
    let masks: Vec<&str> = LayerMask::ALL.iter().map(|s| s.name()).collect();
    vec![
        ToolDef {
            name: "layered_material_from_text",
            description: "Crée un matériau EN COUCHES à partir d'une description libre (FR ou EN), une couche par segment séparé par une virgule : « voiture rouge vernie, rouillée sur le bas, couverte de poussière », « métal, peinture verte écaillée sur les bords », « pierre, neige sur le dessus ». Couches : vernis, rouille, poussière, neige, peinture écaillée, mouillé, boue ; masques : sur le bas, sur le dessus, sur le haut, sur les bords, par taches, couvert de ; quantités : un peu, très. Avec `id`, pose le Material3d sur l'entité (annulable). Vérifiez ensuite avec `screenshot`.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "id": { "type": "integer", "description": "entité qui reçoit le matériau" }
                }),
                &["text"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "set_material_layers",
            description: "Remplace la pile de couches (de bas en haut, 4 au plus) du Material3d de l'entité `id` (créé par défaut s'il manque), sans toucher au reste du matériau. Chaque couche : `kind`, `color` (RGB linéaire, optionnelle), `amount` 0-1, `mask`, `scale` (part 0-1 de la hauteur de l'objet pour bottom/above, taches par mètre sinon), `softness` 0-1. `layers: []` retire toutes les couches. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer" },
                    "layers": { "type": "array", "maxItems": se_ecs::MAX_MATERIAL_LAYERS, "items": {
                        "type": "object",
                        "properties": {
                            "kind": { "type": "string", "enum": kinds },
                            "color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                            "amount": { "type": "number", "minimum": 0, "maximum": 1 },
                            "mask": { "type": "string", "enum": masks },
                            "scale": { "type": "number", "exclusiveMinimum": 0 },
                            "softness": { "type": "number", "minimum": 0, "maximum": 1 }
                        },
                        "required": ["kind"]
                    } }
                }),
                &["id", "layers"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "material_from_text",
            description: "Crée un matériau à partir d'une description libre (FR ou EN) : « métal rouillé », « verre bleu », « bois foncé ciré », « lave lumineuse », « tissu rouge cartoon ». Avec `id`, le pose sur l'entité (composant Material3d, annulable) ; sans `id`, renvoie seulement le matériau. Indique les mots compris et ignorés.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "id": { "type": "integer", "description": "entité qui reçoit le matériau" }
                }),
                &["text"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "effect_from_text",
            description: "Crée un effet de particules GPU à partir d'une description libre : « feu magique bleu », « grosse fumée », « étincelles », « fontaine », « explosion », « neige ». Crée une entité (Transform3d + ParticleEmitter) à `position` ; renvoie son id et les réglages, modifiables ensuite avec set_component. Annulable.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "name": { "type": "string" }
                }),
                &["text"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "check_shader",
            description: "Vérifie un shader de surface WGSL sans GPU. Le code doit définir `fn surface(s: Surface) -> Surface` (champs de Surface : base_color, emissive, metallic, roughness, opacity, normal, world_pos, uv, time ; aides se_noise, se_fbm, se_hash). Renvoie ok ou l'erreur avec ligne et colonne, et un exemple.",
            schema: object(json!({ "source": { "type": "string" } }), &["source"]),
            permission: Permission::Read,
        },
        ToolDef {
            name: "write_shader",
            description: "Écrit un shader de surface WGSL (`path` relatif aux assets, extension .wgsl) après vérification. Un Material3d avec `\"shader\": path` l'utilise ; il est relu à chaud. Écraser un fichier existant demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "source": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "source"],
            ),
            permission: Permission::Scripts,
        },
        ToolDef {
            name: "set_render_style",
            description: "Change le style de rendu de toute l'image : realistic, toon (aplats + contours), ps1 (basse résolution, couleurs réduites, tramage), painted (effet peinture). Options : `outline` (px), `pixel_size`, `color_levels`, `brush`. Annulable.",
            schema: object(
                json!({
                    "style": { "type": "string", "enum": styles },
                    "outline": { "type": "number", "minimum": 0 },
                    "pixel_size": { "type": "integer", "minimum": 1 },
                    "color_levels": { "type": "integer", "minimum": 2 },
                    "brush": { "type": "integer", "minimum": 1 }
                }),
                &["style"],
            ),
            permission: Permission::Scenes,
        },
    ]
}

fn words_report(recognized: &[String], ignored: &[String]) -> String {
    let mut s = format!("compris : {}", recognized.join(", "));
    if !ignored.is_empty() {
        s.push_str(&format!(" ; ignorés : {}", ignored.join(", ")));
    }
    s
}

fn shader_error_value(e: &se_shader::ShaderError) -> Value {
    json!({ "ok": false, "line": e.line, "column": e.column, "message": e.message,
            "error": e.to_string(), "example": se_shader::EXAMPLE })
}

impl ToolContext<'_> {
    fn material_from_text(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = arg_str(args, "text")?;
        let parsed = material_from_text(text);
        if parsed.recognized.is_empty() {
            return Err(format!(
                "aucun mot reconnu dans « {text} ». Exemples : métal, rouillé, or, bois, marbre, pierre, lave, verre, peau, tissu, cheveux, plastique, brillant, mat, lumineux, cartoon, contour, et des couleurs (rouge, bleu…)"
            ));
        }
        let value = serde_json::to_value(&parsed.value).map_err(|e| e.to_string())?;
        let report = words_report(&parsed.recognized, &parsed.ignored);
        let mut out = json!({ "material": value, "recognized": parsed.recognized,
                              "ignored": parsed.ignored });
        let summary = match args.get("id").and_then(Value::as_u64) {
            Some(id) => {
                self.execute(
                    client,
                    "material_from_text",
                    Command::SetComponent {
                        id: EntityId(id),
                        name: "Material3d".into(),
                        value,
                    },
                )?;
                out["id"] = json!(id);
                format!("matériau « {text} » posé sur l'entité {id} ({report})")
            }
            None => format!("matériau « {text} » ({report})"),
        };
        Ok((vec![json_text(&out)], summary))
    }

    fn layered_material_from_text(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = arg_str(args, "text")?;
        let parsed = layered_material_from_text(text);
        if parsed.recognized.is_empty() {
            return Err(format!(
                "aucun mot reconnu dans « {text} ». Exemple : « voiture rouge vernie, rouillée sur le bas, couverte de poussière » (couches : vernis, rouille, poussière, neige, écaillé, mouillé, boue)"
            ));
        }
        let layers: Vec<&str> = parsed.value.layers.iter().map(|l| l.kind.name()).collect();
        let layers = layers.join(", ");
        let value = serde_json::to_value(&parsed.value).map_err(|e| e.to_string())?;
        let report = words_report(&parsed.recognized, &parsed.ignored);
        let mut out = json!({ "material": value, "recognized": parsed.recognized,
                              "ignored": parsed.ignored });
        let summary = match args.get("id").and_then(Value::as_u64) {
            Some(id) => {
                self.execute(
                    client,
                    "layered_material_from_text",
                    Command::SetComponent {
                        id: EntityId(id),
                        name: "Material3d".into(),
                        value,
                    },
                )?;
                out["id"] = json!(id);
                format!(
                    "matériau en couches posé sur l'entité {id} (couches : {layers} ; {report})"
                )
            }
            None => format!("matériau en couches (couches : {layers} ; {report})"),
        };
        Ok((vec![json_text(&out)], summary))
    }

    fn set_material_layers(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("paramètre « id » (entier) manquant")?;
        let layers: Vec<MaterialLayer> = serde_json::from_value(
            args.get("layers").cloned().unwrap_or(Value::Null),
        )
        .map_err(|e| {
            format!(
                "« layers » invalide : {e}. Natures : {} ; masques : {}",
                LayerKind::ALL
                    .iter()
                    .map(|k| k.name())
                    .collect::<Vec<_>>()
                    .join(", "),
                LayerMask::ALL
                    .iter()
                    .map(|k| k.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, EntityId(id)).map_err(|e| e.to_string())?;
        let mut material = world.get::<Material3d>(entity).cloned().unwrap_or_default();
        material.layers = layers;
        material.validate()?;
        let count = material.layers.len();
        let value = serde_json::to_value(&material).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "set_material_layers",
            Command::SetComponent {
                id: EntityId(id),
                name: "Material3d".into(),
                value: value.clone(),
            },
        )?;
        Ok((
            vec![json_text(&json!({ "id": id, "material": value }))],
            format!("{count} couche(s) posée(s) sur l'entité {id}"),
        ))
    }

    fn effect_from_text(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = arg_str(args, "text")?;
        let parsed = effect_from_text(text);
        if parsed.recognized.is_empty() {
            return Err(format!(
                "aucun mot reconnu dans « {text} ». Exemples : feu, fumée, étincelles, explosion, fontaine, poussière, neige, magique, grand, petit, et des couleurs (bleu, vert…)"
            ));
        }
        let position = match args.get("position") {
            None | Some(Value::Null) => [0.0; 3],
            Some(v) => serde_json::from_value::<[f32; 3]>(v.clone())
                .map_err(|_| format!("« position » : 3 nombres attendus [x, y, z], reçu {v}"))?,
        };
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(text)
            .to_owned();
        let emitter = serde_json::to_value(&parsed.value).map_err(|e| e.to_string())?;
        let components = [
            ("Name".to_owned(), json!(name)),
            ("Transform3d".to_owned(), json!({ "translation": position })),
            ("ParticleEmitter".to_owned(), emitter.clone()),
        ]
        .into_iter()
        .collect();
        let res = self.execute(
            client,
            "effect_from_text",
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )?;
        let report = words_report(&parsed.recognized, &parsed.ignored);
        let out = json!({ "id": res["id"], "emitter": emitter,
                          "recognized": parsed.recognized, "ignored": parsed.ignored });
        let summary = format!("effet « {text} » créé (entité {}, {report})", res["id"]);
        Ok((vec![json_text(&out)], summary))
    }

    fn check_shader(&mut self, args: &Map<String, Value>) -> Out {
        let source = arg_str(args, "source")?;
        match se_shader::check(source) {
            Ok(()) => {
                let s = "shader valide".to_owned();
                Ok((vec![json_text(&json!({ "ok": true }))], s))
            }
            Err(e) => Ok((
                vec![json_text(&shader_error_value(&e))],
                format!("shader invalide : {e}"),
            )),
        }
    }

    fn write_shader(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let source = arg_str(args, "source")?;
        let path = safe_path(self.assets_root, &rel, "wgsl")?;
        se_shader::check(source).map_err(|e| format!("shader non écrit : {e}"))?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez write_shader avec \"confirm\": true pour l'écraser"
            ));
        }
        self.execute(
            client,
            "write_shader",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(source.as_bytes().to_vec()),
            },
        )?;
        let summary = format!(
            "shader « {rel} » écrit ; utilisez-le avec Material3d {{\"shader\": \"{rel}\"}}"
        );
        Ok((
            vec![json_text(&json!({ "ok": true, "path": rel }))],
            summary,
        ))
    }

    /// Entité qui porte le style de rendu, s'il y en a une.
    fn render_style(&mut self) -> Option<(EntityId, RenderStyle)> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        let mut query = world.query::<(bevy_ecs::entity::Entity, &RenderStyle)>();
        let (entity, style) = query.iter(world).next().map(|(e, s)| (e, *s))?;
        id_of(world, entity).map(|id| (id, style))
    }

    fn set_render_style(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let style = Style::parse(arg_str(args, "style")?)?;
        let existing = self.render_style();
        let mut value = existing.map(|(_, s)| s).unwrap_or_default();
        value.style = style;
        let num = |key: &str| args.get(key).and_then(Value::as_f64);
        if let Some(v) = num("outline") {
            value.outline = v as f32;
        }
        if let Some(v) = num("pixel_size") {
            value.pixel_size = v as u32;
        }
        if let Some(v) = num("color_levels") {
            value.color_levels = v as u32;
        }
        if let Some(v) = num("brush") {
            value.brush = v as u32;
        }
        value.validate()?;
        let json_value = serde_json::to_value(value).map_err(|e| e.to_string())?;
        let command = match existing {
            Some((id, _)) => Command::SetComponent {
                id,
                name: "RenderStyle".into(),
                value: json_value.clone(),
            },
            None => Command::CreateEntity {
                id: None,
                components: [
                    ("Name".to_owned(), json!("style de rendu")),
                    ("RenderStyle".to_owned(), json_value.clone()),
                ]
                .into_iter()
                .collect(),
                scene_order: None,
            },
        };
        let res = self.execute(client, "set_render_style", command)?;
        let id = existing.map_or(res["id"].clone(), |(id, _)| json!(id.0));
        let summary = format!("style de rendu : {} (entité {id})", style.name());
        Ok((
            vec![json_text(&json!({ "id": id, "render_style": json_value }))],
            summary,
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_materials(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "material_from_text" => self.material_from_text(client, args),
            "effect_from_text" => self.effect_from_text(client, args),
            "check_shader" => self.check_shader(args),
            "write_shader" => self.write_shader(client, args),
            "set_render_style" => self.set_render_style(client, args),
            "layered_material_from_text" => self.layered_material_from_text(client, args),
            "set_material_layers" => self.set_material_layers(client, args),
            _ => return None,
        })
    }
}
