//! Phase 156 : outils MCP des gaz, de la pression et des vérins.
//!
//! Les pressions sont en bars au-dessus de l'air ambiant, comme sur un manomètre, et les
//! températures en °C. Les masses, les forces et les pressions viennent du calcul.

use se_command::EntityId;
use se_gas::{
    Plan, blast_command, describe_point, describe_state, ignite_command, link_command,
    piston_command, volume_command,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "gas_volume",
    "gas_link",
    "gas_piston",
    "gas_ignite",
    "gas_blast",
    "gas_state",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let id = json!({ "type": "integer", "minimum": 1 });
    let parts = json!({ "type": "array", "items": {
        "type": "object",
        "properties": {
            "gas": { "type": "string" },
            "share": { "type": "number", "minimum": 0, "description": "part du volume, à n'importe quelle échelle" },
            "mass": { "type": "number", "minimum": 0, "description": "kg" }
        },
        "required": ["gas"], "additionalProperties": false } });
    vec![
        ToolDef {
            name: "gas_volume",
            description: "Crée un volume de gaz (sans `id`) ou règle celui d'une entité (`id`) : seuls les champs donnés changent. `kind` donne un départ qui marche : `room` (air d'une pièce, invisible, à poser entre les murs), `tank` (réservoir d'air en acier à 8 bars), `balloon` (ballon d'hélium qui s'envole), `cabin` (avion, sous-marin). `gas` : « air », « hélium », « propane », « méthane », « oxygène »… ou `mix` pour un mélange. `pressure` : bars au-dessus de l'air ambiant, ou `mass` en kg (gaz qui se liquéfie, comme le propane). `temperature` en °C, `heating` en watts. La pression suit la loi des gaz réels. `shell` : matière et épaisseur de la paroi, qui décident quand elle éclate avec une onde de choc ; `breakable: false` : jamais. `movable` : tombe, roule ou s'envole. `position` : centre. Mesurer avec gas_state après `step`. Annulable en une fois.",
            schema: object(
                json!({
                    "id": id,
                    "name": { "type": "string" },
                    "kind": { "type": "string", "enum": ["room", "tank", "balloon", "cabin"], "description": "défaut : room" },
                    "position": vec3,
                    "size": vec3,
                    "shape": { "type": "string", "enum": ["box", "cylinder", "sphere"] },
                    "gas": { "type": "string" },
                    "mix": parts,
                    "add": parts,
                    "pressure": { "type": "number", "minimum": -1.1, "maximum": 2000 },
                    "mass": { "type": "number", "minimum": 0 },
                    "temperature": { "type": "number", "minimum": -270, "maximum": 5000 },
                    "heating": { "type": "number" },
                    "insulated": { "type": "boolean", "description": "aucune perte de chaleur par les parois" },
                    "shell": { "type": "object", "additionalProperties": false, "properties": {
                        "material": { "type": "string" },
                        "thickness_mm": { "type": "number", "exclusiveMinimum": 0 } } },
                    "breakable": { "type": "boolean" },
                    "movable": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "gas_link",
            description: "Relie deux volumes de gaz par un trou, une porte, un tuyau, une vanne ou une pompe (sans `id`), ou change une ouverture (`id`). `from` et `to` : volumes ; l'un des deux absent : l'air autour de l'ouverture, donc une fuite, qui remplit la pièce où elle se trouve. `diameter` et `length` en mètres (défaut : trou de 1 cm). `open` : vanne de 0 (fermée) à 1. `one_way` : clapet anti-retour. `pump` : compresseur de `from` vers `to`, `flow` en litres aspirés par minute, `max_pressure` en bars, `on`. Sans `position`, l'ouverture se place sur la paroi. Un jet fort souffle les objets et pousse le réservoir. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "name": { "type": "string" },
                    "from": id,
                    "to": id,
                    "position": vec3,
                    "diameter": { "type": "number", "exclusiveMinimum": 0 },
                    "length": { "type": "number", "minimum": 0 },
                    "open": { "type": "number", "minimum": 0, "maximum": 1 },
                    "one_way": { "type": "boolean" },
                    "pump": { "type": "object", "additionalProperties": false, "properties": {
                        "flow": { "type": "number", "minimum": 0 },
                        "max_pressure": { "type": "number", "minimum": 0 },
                        "on": { "type": "boolean" } } }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "gas_piston",
            description: "Crée un vérin (corps fixe et tige qui coulisse), ou commande celui dont la tige est `id`. Par défaut : 5 cm de diamètre, 30 cm de course, 6 bars, vers le haut ; il pousse ce qui est posé contre sa tige. Force = pression × surface. `chamber` : volume de gaz qui le pousse, à la place de `pressure`. `flow` en L/min : vérin hydraulique, qui avance à vitesse réglée et reste bloqué à l'arrêt. `drive` : 1 sort la tige, -1 la rentre, 0 l'arrête. `position` : bas du corps ; `direction` : sens de sortie ; dimensions en mètres. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "name": { "type": "string" },
                    "position": vec3,
                    "direction": vec3,
                    "diameter": { "type": "number", "exclusiveMinimum": 0 },
                    "rod": { "type": "number", "exclusiveMinimum": 0 },
                    "stroke": { "type": "number", "exclusiveMinimum": 0 },
                    "chamber": id,
                    "pressure": { "type": "number", "minimum": 0, "maximum": 2000 },
                    "flow": { "type": "number", "minimum": 0 },
                    "drive": { "type": "number", "minimum": -1, "maximum": 1 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "gas_ignite",
            description: "Allume une étincelle dans un volume de gaz (`id`). Le mélange ne brûle que s'il contient assez de combustible et d'air : sinon l'erreur dit ce qui manque. La flamme grandit, la pression monte, et une paroi trop faible éclate. Un feu (fire_create) posé dans le volume l'allume aussi. Annulable.",
            schema: object(json!({ "id": id }), &["id"]),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "gas_blast",
            description: "Pose une charge qui explose au premier tick de jeu : onde de choc réelle (surpression selon la distance, murs qui abritent), objets projetés, boule de feu et bruit entendu par les PNJ. `tnt` : kg de TNT de même énergie (grenade 0,1, bombe 100 ; défaut 1). Les objets atteints et leur surpression sont dans gas_state ; les scripts reçoivent on_burst. Annulable.",
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "position": vec3,
                    "tnt": { "type": "number", "exclusiveMinimum": 0, "maximum": 1000000 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "gas_state",
            description: "Mesure les gaz au dernier tick : pression (manomètre et absolue), température, masse et part de chaque gaz, liquide condensé, portance, pression où la paroi cède, risque d'explosion ; débit et vitesse de chaque ouverture ; force des vérins ; dernières explosions avec les objets atteints. `id` : une seule entité. `point` : pression, température et densité à cet endroit (altitude, profondeur sous l'eau, pièce). Repères de surpression : 2 kPa vitres brisées, 35 kPa tympans, 100 kPa et plus mortel.",
            schema: object(json!({ "id": id, "point": vec3 }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn request<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    fn run_gas(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let mut state = describe_state(&mut self.engine.world, Some(plan.id))?;
        let mut out = json!({ "id": plan.id, "summary": plan.summary });
        if let Some(volume) = state["volumes"].get_mut(0) {
            out["volume"] = volume.take();
        }
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_gas(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let world = &mut self.engine.world;
        let plan = match tool {
            "gas_volume" => request(args).and_then(|r| volume_command(world, r)),
            "gas_link" => request(args).and_then(|r| link_command(world, r)),
            "gas_piston" => request(args).and_then(|r| piston_command(world, r)),
            "gas_ignite" => request(args).and_then(|r| ignite_command(world, r)),
            "gas_blast" => request(args).and_then(|r| blast_command(world, r)),
            "gas_state" => return Some(self.gas_state(args)),
            _ => return None,
        };
        Some(plan.and_then(|plan| self.run_gas(client, tool, plan)))
    }

    fn gas_state(&mut self, args: &Map<String, Value>) -> Out {
        if let Some(point) = args.get("point").filter(|p| !p.is_null()) {
            let point = serde_json::from_value(point.clone())
                .map_err(|e| format!("« point » : [x, y, z] attendu ({e})"))?;
            let out = describe_point(&mut self.engine.world, point)?;
            let bars = out["absolute_bars"].as_f64().unwrap_or_default();
            return Ok((vec![json_text(&out)], format!("{bars} bars absolus")));
        }
        let id = args.get("id").and_then(Value::as_u64).map(EntityId);
        let state = describe_state(&mut self.engine.world, id)?;
        let count = |key: &str| state[key].as_array().map_or(0, Vec::len);
        let summary = format!(
            "{} volume(s), {} ouverture(s), {} vérin(s), {} explosion(s)",
            count("volumes"),
            count("openings"),
            count("pistons"),
            count("blasts")
        );
        Ok((vec![json_text(&state)], summary))
    }
}
