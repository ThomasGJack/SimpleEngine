//! Phase 176 : outils MCP du sable, de la neige et de la boue.

use se_command::EntityId;
use se_grains::authoring::{Plan, describe, ground_command, shape_command};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["loose_ground", "loose_shape", "loose_state"];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let vec2 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
    let soil = json!({ "type": "string", "enum": ["sand", "snow", "mud"] });
    vec![
        ToolDef {
            name: "loose_ground",
            description: "Pose une étendue de sable, de neige ou de boue où l'on s'enfonce vraiment (sans `id`), ou la modifie (`id`) : roues, pieds et objets y laissent leur trace, les talus s'éboulent, une voiture s'enlise dans la neige profonde. `position` : centre ; la matière se pose sur le terrain ou la dalle dessous. `size` : X et Z en mètres (défaut 20 × 20) ; `soil` : sand (défaut), snow, mud ; `depth` : épaisseur en mètres (défaut 0,4 sable, 0,3 neige, 0,15 boue) ; `cell` : finesse du relief (défaut 0,05 à 1,6 m selon la taille ; 0,1 montre une roue et un pied). `mounds` : dunes et creux du départ (`at` : X, Z depuis le centre ; `radius` : demi-longueurs ; `height`, négative pour un creux ; `yaw` en degrés). `reset` efface traces et trous. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec2,
                    "soil": soil,
                    "depth": { "type": "number", "minimum": 0, "maximum": 20 },
                    "cell": { "type": "number", "minimum": 0.02, "maximum": 2 },
                    "mounds": { "type": "array", "items": {
                        "type": "object",
                        "properties": { "at": vec2, "radius": vec2,
                            "height": { "type": "number" }, "yaw": { "type": "number" } },
                        "required": ["at", "radius", "height"], "additionalProperties": false } },
                    "reset": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "loose_shape",
            description: "Façonne un sol meuble à cet endroit. `shape` : `dune` (« mets une dune » : `position` suffit), `hole` (une pelle creuse un trou et jette la matière à côté ; `leave: false` l'emporte), `heap` (verse `liters` litres en tas). `radius` : demi-largeurs X, Z en mètres (défaut 5 × 3,5 pour une dune, 0,4 pour un trou, 0,3 pour un tas) ; `height` : hauteur d'une dune ou profondeur d'un trou ; `yaw` : rotation d'une dune en degrés. Sans sol meuble à cet endroit, dune et tas créent le leur (`soil`, sable par défaut) ; un trou demande un `loose_ground`. Les bords trop raides s'éboulent ensuite tout seuls (sable : 34°), sans rien perdre. Annulable.",
            schema: object(
                json!({
                    "shape": { "type": "string", "enum": ["dune", "hole", "heap"] },
                    "position": vec3,
                    "soil": soil,
                    "radius": vec2,
                    "height": { "type": "number", "exclusiveMinimum": 0, "maximum": 50 },
                    "liters": { "type": "number", "minimum": 0 },
                    "yaw": { "type": "number" },
                    "leave": { "type": "boolean" }
                }),
                &["shape", "position"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "loose_state",
            description: "Mesure les sables, neiges et boues : masse (kg, elle ne change que si on en verse ou en retire), surface couverte, point le plus haut et le plus bas, empreinte la plus profonde (`deepest_print`, m), `moving` tant que la matière glisse. `points` : à chaque endroit, hauteur de la surface, épaisseur (`deep`), enfoncement subi (`pressed`) et pente en degrés. `id` : un seul sol. Avancez le jeu avec `step` avant de mesurer.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "points": { "type": "array", "items": vec3, "maxItems": 1024 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn request<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    fn run_loose(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let out = json!({ "id": plan.id, "done": plan.summary });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_loose(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "loose_ground" => request(args)
                .and_then(|r| ground_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_loose(client, tool, plan)),
            "loose_shape" => request(args)
                .and_then(|r| shape_command(&mut self.engine.world, &r))
                .and_then(|plan| self.run_loose(client, tool, plan)),
            "loose_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let points = args.get("points").cloned().unwrap_or(json!([]));
                let points: Vec<[f64; 3]> = match serde_json::from_value(points) {
                    Ok(points) => points,
                    Err(e) => return Some(Err(format!("« points » : {e}"))),
                };
                let state = describe(&mut self.engine.world, id, &points);
                let count = state["grounds"].as_array().map_or(0, Vec::len);
                Ok((vec![json_text(&state)], format!("{count} sol(s) meuble(s)")))
            }
            _ => return None,
        })
    }
}
