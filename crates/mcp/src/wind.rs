//! Phase 158 : outils MCP du vent réel.
//!
//! Le vent se règle en mots (force de Beaufort, point cardinal, sorte de sol) ; abris, rafales
//! et poussées sont calculés, jamais réglés à la main.

use se_command::EntityId;
use se_wind::{Plan, cloth_command, describe_at, describe_state, source_command, wind_command};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::environment::describe;
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["set_wind", "wind_source", "wind_cloth", "wind_state"];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "set_wind",
            description: "Règle le vent de la scène, mesuré à 10 m du sol. Le plus simple : `beaufort` (0 calme, 3 petite brise, 7 grand frais, 10 tempête, 12 ouragan) et `from`, d'où il vient (nord, nord-est, est, sud-est, sud, sud-ouest, ouest, nord-ouest ; nord = −Z, est = +X). Ou `speed` en m/s, ou `x` et `z` en m/s (vers où il souffle). `gusts` : rafales (1 = naturelles, 0 = aucune). `ground` : mer, plaine, campagne, foret ou ville, qui freine le vent près du sol. Il pousse les objets selon leur forme et leur poids, contourne murs, immeubles et collines, et penche herbe, arbres, tissus, cheveux longs, jupes, capes, pluie et particules. Un personnage marche moins vite contre le vent, se penche, puis glisse et tombe au-delà de 34 m/s (réglages `mass`, `grip`, `wind_area` du personnage). Seuls les champs donnés changent. Annulable.",
            schema: object(
                json!({
                    "x": { "type": "number", "minimum": -150, "maximum": 150 },
                    "z": { "type": "number", "minimum": -150, "maximum": 150 },
                    "speed": { "type": "number", "minimum": 0, "maximum": 150 },
                    "beaufort": { "type": "number", "minimum": 0, "maximum": 12 },
                    "from": { "type": "string" },
                    "gusts": { "type": "number", "minimum": 0, "maximum": 3 },
                    "ground": { "type": "string", "enum": ["mer", "plaine", "campagne", "foret", "ville"] }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "wind_source",
            description: "Crée un vent local (sans `id`) ou modifie celui de l'entité `id` : seuls les champs donnés changent. `kind` : `fan` (ventilateur, souffle vers `direction`), `rotor` (hélicoptère : l'air descend puis s'étale au sol) ou `tornado` (tourne, aspire et soulève, `height` en mètres). `position`, `radius` en mètres, `speed` : vitesse de l'air en m/s, `on` : en marche. Une source posée sur une entité la suit : donnez l'`id` d'un hélicoptère. Les murs arrêtent ventilateurs et rotors. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "kind": { "type": "string", "enum": ["fan", "rotor", "tornado"] },
                    "position": vec3,
                    "direction": vec3,
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "speed": { "type": "number", "minimum": 0, "maximum": 200 },
                    "height": { "type": "number", "minimum": 1 },
                    "on": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "wind_cloth",
            description: "Crée un drapeau, un rideau ou une voile qui bouge dans le vent (sans `id`), ou modifie celui de l'entité `id`. `position` : coin haut attaché ; `yaw` : angle en degrés ; `size` : largeur et hauteur en mètres ; `pins` : `side` (drapeau, attaché au mât), `top` (rideau, linge) ou `corners` (voile) ; `fabric` : étoffe (polyester par défaut, jersey, toile, laine, cuir, soie), dont viennent la masse et les raideurs ; `density` : autre masse en kg/m² ; `stretch` et `bend` : part de la raideur de l'étoffe, 1 par défaut ; `colors` : couleurs RGB (0 à 1) en bandes verticales depuis le mât. Le mât n'est pas créé. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "yaw": { "type": "number", "minimum": -360, "maximum": 360 },
                    "size": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "pins": { "type": "string", "enum": ["side", "top", "corners"] },
                    "fabric": { "type": "string", "enum": se_ecs::FABRICS.map(|f| f.name) },
                    "density": { "type": "number", "minimum": 0.01, "maximum": 10 },
                    "stretch": { "type": "number", "minimum": 0.05, "maximum": 20 },
                    "bend": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "colors": { "type": "array", "items": vec3, "minItems": 1, "maxItems": 16 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "wind_state",
            description: "Mesure le vent au dernier tick. `at` : jusqu'à 64 points [x, y, z], avec pour chacun la vitesse instantanée et moyenne (m/s), la force de Beaufort et `exposure` (1 = à découvert, 0 = à l'abri), et `sound` : volumes de 0 à 1 du souffle, du sifflement et du feuillage entendus là. `id` : force en newtons reçue par un objet, comparée à son poids ; pour un personnage, `body` dit ce que ses semelles retiennent (`hold`), le vent qui l'emporte (`slip_speed`), son inclinaison et sa glissade (`blown`). Sans argument : vent général, sources, coût par tick. Avancez le jeu avec `step` avant de mesurer.",
            schema: object(
                json!({
                    "at": { "type": "array", "items": vec3, "minItems": 1, "maxItems": 64 },
                    "id": { "type": "integer", "minimum": 1 }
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
    fn run_wind(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let mut out = match (tool, self.environment()) {
            ("set_wind", Some((_, env))) => describe(&env),
            _ => json!({}),
        };
        out["id"] = json!(plan.id);
        out["summary"] = json!(plan.summary);
        Ok((vec![json_text(&out)], plan.summary))
    }

    fn wind_state(&mut self, args: &Map<String, Value>) -> Out {
        let id = args.get("id").and_then(Value::as_u64).map(EntityId);
        let world = &mut self.engine.world;
        let body = id
            .map(|id| se_command::entity_by_id(world, id).map_err(|e| e.to_string()))
            .transpose()?
            .and_then(|e| se_anim::gale::wind_report(world, e));
        let mut out = describe_state(world, id.filter(|_| body.is_none()))?;
        if let Some(body) = body {
            out["body"] = body;
        }
        if let Some(points) = args.get("at") {
            let points: Vec<[f32; 3]> = serde_json::from_value(points.clone())
                .map_err(|e| format!("« at » : liste de points [x, y, z] attendue ({e})"))?;
            let measured: Result<Vec<Value>, String> = points
                .into_iter()
                .take(64)
                .map(|p| describe_at(world, p.into()))
                .collect();
            out["at"] = Value::Array(measured?);
        }
        let summary = format!(
            "vent de {} m/s ({})",
            out["reference_speed"],
            out["beaufort_name"].as_str().unwrap_or_default()
        );
        Ok((vec![json_text(&out)], summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_wind(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let world = &mut self.engine.world;
        let plan = match tool {
            "set_wind" => request(args).and_then(|r| wind_command(world, &r)),
            "wind_source" => request(args).and_then(|r| source_command(world, r)),
            "wind_cloth" => request(args).and_then(|r| cloth_command(world, r)),
            "wind_state" => return Some(self.wind_state(args)),
            _ => return None,
        };
        Some(plan.and_then(|plan| self.run_wind(client, tool, plan)))
    }
}
