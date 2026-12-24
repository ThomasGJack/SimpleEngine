//! Phase 170 : outils MCP des vaisseaux spatiaux.
//!
//! Un appel suffit pour une fusée posée au sol ou une station en orbite ; l'ordinateur de bord
//! sait se mettre en orbite, s'amarrer et revenir.

use se_command::EntityId;
use se_space::authoring::{
    Plan, board_command, describe, fly_command, ship_command, system_command,
};
use se_space::helm::KEYS;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "space_system",
    "space_ship",
    "space_fly",
    "space_board",
    "space_state",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let unit3 = json!({ "type": "array", "items": { "type": "number", "minimum": -1, "maximum": 1 }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "space_system",
            description: "Crée ou règle le ciel : planètes, lunes et lieu où se trouve le centre du monde. Facultatif : un premier vaisseau crée la Terre. `preset` : terre (par défaut), terre_lune ou petite (planète de jeu de 60 km de rayon, orbite en quelques minutes). `bodies` : vos astres, chacun avec name, radius (m), gravity (m/s² au sol), day (s par tour), air {density, scale, top}, et pour une lune around et orbit {semi_major_axis, eccentricity, inclination…}. `latitude`, `longitude` en degrés : 0 pour rejoindre une station qui tourne au-dessus de l'équateur. `warp` : temps accéléré, en solo seulement (1 = normal, 0 = pause, jusqu'à 100 000 en orbite). Annulable.",
            schema: object(
                json!({
                    "preset": { "type": "string", "enum": ["terre", "terre_lune", "petite"] },
                    "bodies": { "type": "array", "items": { "type": "object" }, "minItems": 1, "maxItems": 64 },
                    "home": { "type": "string" },
                    "latitude": { "type": "number", "minimum": -90, "maximum": 90 },
                    "longitude": { "type": "number" },
                    "warp": { "type": "number", "minimum": 0, "maximum": 100_000 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "space_ship",
            description: "Crée un vaisseau complet (sans `id`), avec ses pièces, son moteur et un intérieur où l'on marche, ou modifie celui de l'entité `id`. `kind` : rocket (fusée à deux étages et capsule, va en orbite et en revient), shuttle (navette de science-fiction, pilotage facile, sans consommation), lander (module d'atterrissage) ou station (sans moteur). `position` : endroit du sol où il est posé, ou `orbit` {altitude en m, inclination et ahead en degrés} pour partir en orbite ronde. `plan` change des réglages : stages [{mass, fuel, thrust, exhaust, length}], width, thrusters, turning, shield, landing_speed, piloting (real ou arcade), cruise. `cabin` : gravity (m/s² à bord, 9,81), felt (true = la pesanteur vraiment ressentie), door, open (true = en ligne, F fait monter, piloter et descendre ; false = seuls vos scripts et outils le font). L'origine de l'entité est le nez du vaisseau, qui est aussi son amarre. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "kind": { "type": "string", "enum": ["rocket", "shuttle", "lander", "station"] },
                    "name": { "type": "string" },
                    "position": vec3,
                    "orbit": {
                        "type": "object",
                        "properties": {
                            "altitude": { "type": "number", "exclusiveMinimum": 0 },
                            "inclination": { "type": "number", "minimum": 0, "maximum": 180 },
                            "ahead": { "type": "number", "minimum": -360, "maximum": 360 }
                        },
                        "required": ["altitude"]
                    },
                    "plan": { "type": "object" },
                    "cabin": { "type": "object" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "space_fly",
            description: "Pilote le vaisseau `id`. Le plus simple : `goal`, que l'ordinateur de bord exécute seul : orbit (à `altitude` m, 400 000 par défaut), dock (rejoint et accroche le vaisseau `target`), land (choisit le bon moment, freine, rentre dans l'air et se pose à l'endroit du décollage, ou à `at` [x, y, z] du monde), stop. Un goal undock détache. À la main : `throttle` 0 à 1, `turn` et `slide` de −1 à 1 selon les axes du vaisseau (Y vers le nez), `hold` (free, steady, prograde, retrograde, up), `heading` : direction visée dans le monde, `separate` : largue l'étage du bas. `keys`, seul : tient les touches du pilote installé avec space_board, comme un joueur en ligne, jusqu'au prochain appel ([] relâche tout). Suivez avec space_state après des `step`. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "goal": { "type": "string", "enum": ["orbit", "dock", "land", "undock", "stop"] },
                    "altitude": { "type": "number", "exclusiveMinimum": 1000 },
                    "target": { "type": "integer", "minimum": 1 },
                    "at": vec3.clone(),
                    "throttle": { "type": "number", "minimum": 0, "maximum": 1 },
                    "slide": unit3.clone(),
                    "turn": unit3,
                    "hold": { "type": "string", "enum": ["free", "steady", "prograde", "retrograde", "up"] },
                    "heading": vec3,
                    "separate": { "type": "boolean" },
                    "keys": { "type": "array", "items": { "type": "string", "enum": KEYS }, "maxItems": 11 }
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "space_board",
            description: "Fait monter l'entité `id` (joueur, PNJ, caisse) à bord du vaisseau `ship`, à la porte ou à l'endroit `at` (m, dans les axes du vaisseau). On y marche normalement, en vol aussi. Sans `ship`, elle descend au pied de son vaisseau posé. `pilot` : true la met aux commandes (un seul pilote par vaisseau), false les lui fait quitter ; sans `ship`, elle reste où elle est à bord. Un joueur connecté fait tout cela avec F. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "ship": { "type": "integer", "minimum": 1 },
                    "at": vec3,
                    "pilot": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "space_state",
            description: "Mesure le ciel et les vaisseaux (un seul avec `id`) : altitude, vitesse, orbite (point bas, point haut, durée d'un tour en minutes, inclinaison), carburant, réserve de vitesse delta_v, étages, température de la coque, g ressentis, étape de l'ordinateur de bord et sa difficulté éventuelle, amarrage, pilote et touches qu'il tient (helm), passagers avec leur place à bord. Pour une capture de l'intérieur, `eye` et `look_at` = cabin.center + un point dans les axes du vaisseau.",
            schema: object(json!({ "id": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn request<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    fn run_space(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let out = json!({ "id": plan.id, "summary": plan.summary });
        Ok((vec![json_text(&out)], plan.summary))
    }

    fn space_state(&mut self, args: &Map<String, Value>) -> Out {
        let id = args.get("id").and_then(Value::as_u64).map(EntityId);
        let out = describe(&mut self.engine.world, id)?;
        let count = out["ships"].as_array().map_or(0, Vec::len);
        let summary = format!("{count} vaisseau(x), {} s écoulées", out["time"]);
        Ok((vec![json_text(&out)], summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_space(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let world = &mut self.engine.world;
        let plan = match tool {
            "space_system" => request(args).and_then(|r| system_command(world, r)),
            "space_ship" => request(args).and_then(|r| ship_command(world, r)),
            "space_fly" => request(args).and_then(|r| fly_command(world, &r)),
            "space_board" => request(args).and_then(|r| board_command(world, &r)),
            "space_state" => return Some(self.space_state(args)),
            _ => return None,
        };
        Some(plan.and_then(|plan| self.run_space(client, tool, plan)))
    }
}
