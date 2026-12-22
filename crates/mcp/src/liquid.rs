//! Phase 153 : outils MCP des liquides réels.
//!
//! Une cuve ou une étendue se crée en une phrase ; densité, viscosité, reflet et couleur
//! viennent de la bibliothèque de matériaux, jamais d'un réglage.

use se_command::EntityId;
use se_liquid::{Plan, describe_optics, describe_state, surface_command, tank_command};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "liquid_tank",
    "liquid_surface",
    "liquid_state",
    "liquid_optics",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let vec2 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
    let pours = json!({ "type": "array", "items": {
        "type": "object",
        "properties": { "liquid": { "type": "string" }, "liters": { "type": "number", "minimum": 0 } },
        "required": ["liquid", "liters"], "additionalProperties": false } });
    vec![
        ToolDef {
            name: "liquid_tank",
            description: "Crée une cuve, un verre ou un aquarium rempli de vrais liquides (sans `id`), ou modifie une cuve (`id`) : seuls les champs donnés changent. `position` : centre du fond ; `size` : largeur, hauteur, profondeur intérieures en mètres (défaut 1 × 1 × 1) ; `contents` remplace le contenu, `add` en ajoute, en litres (« eau », « huile de tournesol », « miel », « mercure »…). Les liquides se rangent par densité, les objets flottent ou coulent selon la leur (`matter_apply`), et le trop-plein déborde. `outlet` : tube de sortie (mètres), dont le débit suit la viscosité ; `into` : cuve où il se verse ; `open: false` ferme. Les parois sont solides ; `glass: false` les cache. Annulable en une fois.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec3,
                    "contents": pours,
                    "add": pours,
                    "outlet": { "type": "object", "additionalProperties": false, "properties": {
                        "diameter": { "type": "number", "exclusiveMinimum": 0 },
                        "length": { "type": "number", "exclusiveMinimum": 0 },
                        "height": { "type": "number", "minimum": 0 },
                        "open": { "type": "boolean" },
                        "into": { "type": "integer", "minimum": 1 } } },
                    "glass": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "liquid_surface",
            description: "Crée un lac, une mer, une rivière ou une nappe de n'importe quel liquide (sans `id`), ou modifie une étendue (`id`) : seuls les champs donnés changent. `position` : centre, la hauteur est le niveau ; `size` : X et Z en mètres ; `depth` : profondeur (défaut 50 m) ; `liquid` : « eau de mer », « pétrole »… (défaut eau douce) ; `wave_height` : vagues en mètres (défaut 0) ; `flow` : courant X, Z en m/s, qui entraîne les objets. Le fond n'est pas créé : mettez un sol dessous. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec2,
                    "depth": { "type": "number", "exclusiveMinimum": 0 },
                    "liquid": { "type": "string" },
                    "wave_height": { "type": "number", "minimum": 0 },
                    "flow": vec2
                }),
                &[],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "liquid_state",
            description: "Mesure les liquides au dernier tick : litres et hauteur de chaque couche d'une cuve, débit du tube (L/min, vitesse, nombre de Reynolds, régime), et pour chaque objet plongé la part immergée, la poussée d'Archimède et la vitesse. `id` : une seule cuve, étendue ou objet. Avancez le jeu avec `step` avant de mesurer.",
            schema: object(json!({ "id": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Read,
        },
        ToolDef {
            name: "liquid_optics",
            description: "Aspect calculé d'un liquide : part de lumière reflétée selon l'angle (équations de Fresnel ; 0° = regard à la verticale) et couleur selon l'épaisseur traversée (`transmission` : ce qui passe, `glow` : ce qui est renvoyé, RGB linéaire). `angles` en degrés, `meters` : épaisseurs.",
            schema: object(
                json!({
                    "liquid": { "type": "string" },
                    "angles": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 90 }, "maxItems": 91 },
                    "meters": { "type": "array", "items": { "type": "number", "minimum": 0 }, "maxItems": 64 }
                }),
                &["liquid"],
            ),
            permission: Permission::Read,
        },
    ]
}

fn request<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

fn numbers(args: &Map<String, Value>, key: &str, default: &[f64]) -> Vec<f64> {
    args.get(key).and_then(Value::as_array).map_or_else(
        || default.to_vec(),
        |v| v.iter().filter_map(Value::as_f64).collect(),
    )
}

impl ToolContext<'_> {
    fn run_liquid(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let state = describe_state(&mut self.engine.world, Some(plan.id));
        let out = json!({ "id": plan.id, "tanks": state["tanks"] });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_liquid(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "liquid_tank" => request(args)
                .and_then(|r| tank_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_surface" => request(args)
                .and_then(|r| surface_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let state = describe_state(&mut self.engine.world, id);
                let count = |key: &str| state[key].as_array().map_or(0, Vec::len);
                let summary = format!(
                    "{} cuve(s), {} objet(s) plongé(s)",
                    count("tanks"),
                    count("bodies")
                );
                Ok((vec![json_text(&state)], summary))
            }
            "liquid_optics" => arg_str(args, "liquid").and_then(|liquid| {
                let angles = numbers(args, "angles", &[0.0, 30.0, 45.0, 60.0, 75.0, 85.0]);
                let meters = numbers(args, "meters", &[0.001, 0.01, 0.1, 1.0, 10.0, 100.0]);
                let out = describe_optics(&self.engine.world, liquid, &angles, &meters)?;
                Ok((
                    vec![json_text(&out)],
                    format!("aspect de « {} »", out["name"].as_str().unwrap_or(liquid)),
                ))
            }),
            _ => return None,
        })
    }
}
