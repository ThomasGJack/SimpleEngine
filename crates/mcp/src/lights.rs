//! Phase 42 : outils MCP des lumières et réglage fin des matériaux.
//!
//! - `light_list` : toutes les lumières de la scène (soleil, ponctuelles, 2D) ;
//! - `light_add` : ajoute une lumière (`point`, `sun` ou `2d`) à une position ;
//! - `light_set` : modifie seulement les champs donnés de la lumière d'une entité ;
//! - `material_set` : modifie seulement les champs donnés du `Material3d` d'une entité
//!   (complément de `material_from_text`).
//!
//! Toute modification passe par `Command` (annulable, notée au journal IA). Les champs
//! inconnus sont refusés par le registre de composants, avec la liste des champs valides.

use se_command::{Command, EntityId, entity_by_id, existing_ids};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_id, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef};

/// Noms des outils de ce module (groupe « lumières » du catalogue).
pub(crate) const TOOLS: &[&str] = &["light_list", "light_add", "light_set", "material_set"];

/// Composants de lumière, avec le nom court accepté par `light_add`.
const LIGHTS: &[(&str, &str)] = &[
    ("point", "PointLight"),
    ("sun", "DirectionalLight"),
    ("2d", "Light2d"),
];

/// Champs modifiables de chaque composant (pour les messages d'erreur).
fn fields_of(component: &str) -> &'static str {
    match component {
        "PointLight" => "color, intensity, range, shadows",
        "DirectionalLight" => "direction, color, intensity, ambient, shadows",
        "Light2d" => {
            "kind (point | spot), color, intensity, radius, height, direction, angle, shadows"
        }
        _ => "base_color, metallic, roughness, emissive, opacity, shader… (voir get_component)",
    }
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let kinds: Vec<&str> = LIGHTS.iter().map(|(k, _)| *k).collect();
    vec![
        ToolDef {
            name: "light_list",
            description: "Liste les lumières de la scène : soleil (DirectionalLight), lumières ponctuelles 3D (PointLight, 8 au plus par image dont 4 avec ombres) et lumières 2D (Light2d). Pour chacune : id, nom, type, position et réglages.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
        },
        ToolDef {
            name: "light_add",
            description: "Ajoute une lumière. `kind` : point (lampe, torche ; Transform3d à `position` [x, y, z]), sun (soleil ; pour modifier le soleil existant, utiliser plutôt light_set) ou 2d (Transform à `position` [x, y]). Réglages facultatifs : `color` [r, g, b] linéaire, `intensity`, `range` (point) ou `radius` (2d), `shadows`, `direction` ([x, y, z] pour sun, degrés pour 2d). Renvoie l'id. Annulable.",
            schema: object(
                json!({
                    "kind": { "type": "string", "enum": kinds },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 },
                    "name": { "type": "string" },
                    "color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "intensity": { "type": "number", "minimum": 0 },
                    "range": { "type": "number", "minimum": 0 },
                    "radius": { "type": "number", "minimum": 0 },
                    "shadows": { "type": "boolean" },
                    "direction": {}
                }),
                &["kind"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "light_set",
            description: "Modifie la lumière de l'entité `id` : seuls les champs de `values` changent, les autres sont gardés. PointLight : color, intensity, range, shadows ; DirectionalLight : direction, color, intensity, ambient, shadows ; Light2d : kind, color, intensity, radius, height, direction, angle, shadows. Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 }, "values": { "type": "object" } }),
                &["id", "values"],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "material_set",
            description: "Modifie le matériau (Material3d) de l'entité `id` : seuls les champs de `values` changent (ex. {\"roughness\": 0.2, \"metallic\": 1}). Sans matériau, part du matériau par défaut. Lire les champs avec get_component (name: Material3d). Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 }, "values": { "type": "object" } }),
                &["id", "values"],
            ),
            permission: Permission::Scenes,
        },
    ]
}

/// Copie les champs de `values` dans `base` (objet JSON).
fn merge(base: &mut Value, values: &Map<String, Value>) {
    if !base.is_object() {
        *base = Value::Object(Map::new());
    }
    if let Some(obj) = base.as_object_mut() {
        for (k, v) in values {
            obj.insert(k.clone(), v.clone());
        }
    }
}

fn arg_values(args: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    args.get("values")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            "argument « values » manquant (objet attendu, ex. {\"intensity\": 4})".to_owned()
        })
}

impl ToolContext<'_> {
    /// Composants de l'entité `id` (sérialisés).
    fn components_of(&mut self, id: EntityId) -> Result<Map<String, Value>, String> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let all = self
            .engine
            .registry
            .serialize_entity(world, entity)
            .map_err(|e| e.to_string())?;
        Ok(all.into_iter().collect())
    }

    fn light_list(&mut self) -> Out {
        let mut rows = Vec::new();
        for id in existing_ids(&mut self.engine.world) {
            let Ok(components) = self.components_of(id) else {
                continue;
            };
            for (kind, component) in LIGHTS {
                if let Some(value) = components.get(*component) {
                    let position = components
                        .get("Transform3d")
                        .or_else(|| components.get("Transform"))
                        .and_then(|t| t.get("translation"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    rows.push(json!({
                        "id": id.0,
                        "name": components.get("Name").cloned().unwrap_or(Value::Null),
                        "kind": kind,
                        "component": component,
                        "position": position,
                        "values": value,
                    }));
                }
            }
        }
        let summary = format!("{} lumière(s)", rows.len());
        Ok((vec![json_text(&json!({ "lights": rows }))], summary))
    }

    fn light_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let kind = arg_str(args, "kind")?;
        let Some((kind, component)) = LIGHTS.iter().find(|(k, _)| *k == kind) else {
            let known: Vec<&str> = LIGHTS.iter().map(|(k, _)| *k).collect();
            return Err(format!(
                "type de lumière « {kind} » inconnu ; types existants : {}",
                known.join(", ")
            ));
        };
        let is_2d = *kind == "2d";
        let dims = if is_2d { 2 } else { 3 };
        let position: Vec<f64> = match args.get("position") {
            None | Some(Value::Null) => vec![0.0; dims],
            Some(v) => serde_json::from_value::<Vec<f64>>(v.clone())
                .ok()
                .filter(|p| p.len() == dims)
                .ok_or_else(|| format!("« position » : {dims} nombres attendus, reçu {v}"))?,
        };
        let mut value = Value::Object(Map::new());
        let mut settings = Map::new();
        for key in [
            "color",
            "intensity",
            "range",
            "radius",
            "shadows",
            "direction",
        ] {
            if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                settings.insert(key.to_owned(), v.clone());
            }
        }
        merge(&mut value, &settings);
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| format!("lumière {kind}"), str::to_owned);
        let transform = if is_2d {
            ("Transform".to_owned(), json!({ "translation": position }))
        } else {
            ("Transform3d".to_owned(), json!({ "translation": position }))
        };
        let mut components: Vec<(String, Value)> = vec![
            ("Name".to_owned(), json!(name)),
            ((*component).to_owned(), value.clone()),
        ];
        if *kind != "sun" {
            components.push(transform);
        }
        let res = self
            .execute(
                client,
                "light_add",
                Command::CreateEntity {
                    id: None,
                    components: components.into_iter().collect(),
                    scene_order: None,
                },
            )
            .map_err(|e| {
                format!(
                    "{e} ; champs valides de {component} : {}",
                    fields_of(component)
                )
            })?;
        let summary = format!("lumière {kind} ajoutée (entité {})", res["id"]);
        Ok((
            vec![json_text(
                &json!({ "id": res["id"], "component": component, "values": value }),
            )],
            summary,
        ))
    }

    /// Fusionne `values` dans le composant `component` de `id` et l'applique.
    fn merge_component(
        &mut self,
        client: &str,
        tool: &str,
        id: EntityId,
        component: &str,
        current: Value,
        values: &Map<String, Value>,
    ) -> Out {
        let mut value = current;
        merge(&mut value, values);
        self.execute(
            client,
            tool,
            Command::SetComponent {
                id,
                name: component.to_owned(),
                value: value.clone(),
            },
        )
        .map_err(|e| {
            format!(
                "{e} ; champs valides de {component} : {}",
                fields_of(component)
            )
        })?;
        // Relit la valeur complète, valeurs par défaut comprises.
        let stored = self
            .components_of(id)?
            .get(component)
            .cloned()
            .unwrap_or(value);
        let keys: Vec<&str> = values.keys().map(String::as_str).collect();
        let summary = format!(
            "{component} de l'entité {} : {} modifié(s)",
            id.0,
            keys.join(", ")
        );
        Ok((
            vec![json_text(
                &json!({ "id": id.0, "component": component, "values": stored }),
            )],
            summary,
        ))
    }

    fn light_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let values = arg_values(args)?;
        let components = self.components_of(id)?;
        let Some((component, current)) = LIGHTS
            .iter()
            .find_map(|(_, c)| components.get(*c).map(|v| (*c, v.clone())))
        else {
            let present: Vec<&str> = components.keys().map(String::as_str).collect();
            return Err(format!(
                "l'entité {} n'a pas de lumière (PointLight, DirectionalLight ou Light2d) ; composants présents : {}. Ajouter une lumière : light_add",
                id.0,
                present.join(", ")
            ));
        };
        self.merge_component(client, "light_set", id, component, current, values)
    }

    fn material_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let values = arg_values(args)?;
        let components = self.components_of(id)?;
        let current = components
            .get("Material3d")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        self.merge_component(client, "material_set", id, "Material3d", current, values)
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_lights(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "light_list" => self.light_list(),
            "light_add" => self.light_add(client, args),
            "light_set" => self.light_set(client, args),
            "material_set" => self.material_set(client, args),
            _ => return None,
        })
    }
}
