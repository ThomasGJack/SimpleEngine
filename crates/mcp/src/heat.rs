//! Phase 154 : outils MCP de la chaleur et du feu.
//!
//! On chauffe, on allume, on arrose ; allumage, propagation, fusion et extinction suivent les
//! valeurs mesurées de la matière, jamais un réglage.

use glam::Vec3;
use se_command::EntityId;
use se_heat::{
    Plan, blackbody_report, describe_heat, describe_point, heat_command, room_command,
    spray_command,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "heat_object",
    "heat_room",
    "heat_spray",
    "heat_state",
    "heat_at",
    "heat_glow",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1 });
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let positive = json!({ "type": "number", "exclusiveMinimum": 0 });
    vec![
        ToolDef {
            name: "heat_object",
            description: "Chauffe, allume ou refroidit un objet en vraie matière (`matter_apply` d'abord) ou une cuve. `ignite: true` : petite flamme tenue contre lui jusqu'à ce qu'il prenne ; ensuite le feu se propage tout seul à ce qui peut brûler. `watts` : puissance donnée (négative : refroidit) ; `celsius` : température imposée ; `face` : côté chauffé (`-x`, `+y`…, tout l'objet sinon) ; `insulated` : aucune perte ailleurs ; `seconds` : durée. `start_celsius` : température de départ de tout l'objet, dégâts effacés. `stop` : retire la source (un feu déjà pris continue : éteignez-le avec `heat_spray`). Annulable : annuler efface aussi le feu et ses dégâts. Lancez le jeu (`run`, `step`) puis mesurez avec `heat_state`.",
            schema: object(
                json!({
                    "id": id,
                    "ignite": { "type": "boolean" },
                    "watts": { "type": "number" },
                    "celsius": { "type": "number", "minimum": -273, "maximum": 3700 },
                    "face": { "type": "string", "enum": ["+x", "-x", "+y", "-y", "+z", "-z"] },
                    "insulated": { "type": "boolean" },
                    "seconds": positive,
                    "start_celsius": { "type": "number", "minimum": -273, "maximum": 3700 },
                    "stop": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "heat_room",
            description: "Crée l'air d'une pièce fermée (sans `id`) ou la modifie (`id`) : un feu y consomme l'oxygène, chauffe l'air et l'enfume ; il s'étouffe porte fermée. `position` : centre du sol ; `size` : X, hauteur, Z (défaut 4 × 2,5 × 4 m) ; `opening` : largeur et hauteur de la porte ou de la fenêtre (défaut 0,8 × 2 m) ; `open: false` ferme. Les murs ne sont pas créés. Sans pièce, un feu brûle à l'air libre. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec3,
                    "opening": { "type": "array", "items": { "type": "number", "minimum": 0 }, "minItems": 2, "maxItems": 2 },
                    "open": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "heat_spray",
            description: "Verse de l'eau ou de la mousse (sans `id`), ou règle un jet (`id`) : lance de pompier, extincteur, tête d'arrosage. `target` : objet à arroser, ou `position` et `radius` (m) ; `agent` : `water` (défaut, refroidit) ou `foam` (coupe aussi l'air, seule à éteindre un liquide en feu) ; `liters_per_minute` (défaut 60) ; `liters` : réserve, le jet disparaît une fois vide ; `on: false` ferme. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "name": { "type": "string" },
                    "target": id,
                    "position": vec3,
                    "agent": { "type": "string", "enum": ["water", "foam"] },
                    "liters_per_minute": positive,
                    "radius": positive,
                    "liters": positive,
                    "on": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "heat_state",
            description: "Thermomètre : pour chaque objet chaud, brûlé ou en flammes (ou le seul `id`), température moyenne et de surface en °C, températures le long de son plus grand axe (`along`), puissance des flammes (kW), combustible restant, résistance restante (`strength`, 0 à 1), part fondue ; pour chaque pièce, température, oxygène et fumée. Un objet absent de la liste est à la température de l'air.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "heat_at",
            description: "Ce que subit quelqu'un en `position` : température de l'air, oxygène, fumée, rayonnement des feux (kW/m²) et danger (`aucun`, `douloureux`, `mortel`).",
            schema: object(json!({ "position": vec3 }), &["position"]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "heat_glow",
            description: "Couleur (RGB linéaire) et luminance (cd/m²) d'un objet porté à `celsius`, d'après la loi de Planck : rouge sombre vers 600 °C, orange vers 1000 °C, blanc au-delà de 1300 °C. Un métal chauffé prend cette couleur tout seul.",
            schema: object(
                json!({ "celsius": { "type": "number", "minimum": -273, "maximum": 3700 } }),
                &["celsius"],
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
    fn run_heat(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let out = json!({ "id": plan.id, "done": plan.summary });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_heat(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let world = &mut self.engine.world;
        Some(match tool {
            "heat_object" => request(args)
                .and_then(|r| heat_command(world, &r))
                .and_then(|plan| self.run_heat(client, tool, plan)),
            "heat_room" => request(args)
                .and_then(|r| room_command(world, &r))
                .and_then(|plan| self.run_heat(client, tool, plan)),
            "heat_spray" => request(args)
                .and_then(|r| spray_command(world, &r))
                .and_then(|plan| self.run_heat(client, tool, plan)),
            "heat_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let state = describe_heat(world, id);
                let objects = state["objects"].as_array().map_or(&[][..], Vec::as_slice);
                let burning = objects.iter().filter(|o| o["burning"] == true).count();
                let summary = format!("{} objet(s) suivi(s), {burning} en flammes", objects.len());
                Ok((vec![json_text(&state)], summary))
            }
            "heat_at" => args
                .get("position")
                .cloned()
                .ok_or_else(|| "argument « position » requis : [x, y, z]".to_owned())
                .and_then(|p| serde_json::from_value::<[f32; 3]>(p).map_err(|e| e.to_string()))
                .map(|p| {
                    let out = describe_point(world, Vec3::from_array(p));
                    let summary = format!("danger : {}", out["danger"].as_str().unwrap_or("?"));
                    (vec![json_text(&out)], summary)
                }),
            "heat_glow" => args
                .get("celsius")
                .and_then(Value::as_f64)
                .ok_or_else(|| "argument « celsius » requis (nombre)".to_owned())
                .and_then(|c| blackbody_report(c as f32))
                .map(|out| (vec![json_text(&out)], "couleur d'incandescence".to_owned())),
            _ => return None,
        })
    }
}
