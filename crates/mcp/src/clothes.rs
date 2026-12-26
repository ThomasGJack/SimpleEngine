//! Phase 189 : outils MCP des vêtements vivants.
//!
//! Un nom suffit pour habiller un personnage ; la coupe, le tombé et le mouvement sont calculés
//! sur son corps.

use se_command::EntityId;
use se_ecs::{FABRICS, GARMENTS};
use se_wind::{Plan, describe_catalogue, describe_clothes, dress_command, undress_command};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "clothes_dress",
    "clothes_remove",
    "clothes_state",
    "clothes_catalog",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let garments = GARMENTS.map(|g| g.name);
    let tuned = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["garment"],
        "properties": {
            "garment": { "type": "string", "enum": garments },
            "fabric": { "type": "string", "enum": FABRICS.map(|f| f.name) },
            "color": {
                "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3
            },
            "ease": { "type": "number", "minimum": 0, "maximum": 2 },
            "length": { "type": "number", "minimum": 0.3, "maximum": 1.5 },
            "density": { "type": "number", "minimum": 0.02, "maximum": 3 },
            "stretch": { "type": "number", "minimum": 0.1, "maximum": 10 },
            "bend": { "type": "number", "minimum": 0, "maximum": 100 }
        }
    });
    let id = json!({ "type": "integer", "minimum": 1 });
    vec![
        ToolDef {
            name: "clothes_dress",
            description: "Habille un personnage (`id` d'un `Character` ou d'un `Model3d` humain avec squelette) de vêtements simulés, taillés sur son corps : ils tombent, flottent au vent et à la course, et suivent la peau sans la traverser. `pieces` : noms (`short`, `pantalon`, `jupe`, `tshirt`, `chemise`, `robe`, `pull`, `veste`, `blouson`, `cape`) ou objets réglés : `ease` (ampleur : 0 près du corps, 1 normale, 1,6 ample, 2 très ample), `fabric` (jersey, toile, polyester, laine, cuir, soie), `color` RGB de 0 à 1, `length` (part de la longueur habituelle), `density` en kg/m², `stretch` et `bend` (part de la raideur de l'étoffe). Les couches se rangent seules : une veste passe par-dessus le t-shirt. Une pièce déjà portée garde ce qui n'est pas donné ; une pièce qui prend la même place qu'une autre la remplace. `replace` : retire d'abord tout. Les habits du modèle de catalogue couverts sont cachés. Exemple : {\"id\": 3, \"pieces\": [{\"garment\": \"tshirt\", \"ease\": 1.6}, \"veste\", \"pantalon\"]}. Pour le voir courir : `set_component` `Animator` {\"clip\": \"course\"}, puis `step` et `screenshot`. Vent : `set_wind`. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "pieces": {
                        "type": "array",
                        "items": { "anyOf": [{ "type": "string", "enum": garments }, tuned] },
                        "minItems": 1,
                        "maxItems": 6
                    },
                    "replace": { "type": "boolean" }
                }),
                &["id", "pieces"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "clothes_remove",
            description: "Ôte des vêtements simulés d'un personnage : ceux de `garments`, ou tous sans ce champ. Les habits du modèle de catalogue reviennent. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "garments": {
                        "type": "array", "items": { "type": "string", "enum": garments }, "minItems": 1
                    }
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "clothes_state",
            description: "Tenue simulée d'un personnage (`id`), ou de tous sans `id` : pièces de la peau vers l'extérieur, étoffes et grandeurs réelles, et `screen`, ce que la dernière image en calcule : `state` (`taille`, `habille`, `simule`, `dort` au repos, `colle` au loin, `refuse` avec la raison), `cell_cm` (finesse), `speeds` (point le plus rapide de chaque pièce, m/s), `air` (vent senti, vitesse du corps comprise). `screen` est nul tant qu'aucune image n'a été dessinée.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "clothes_catalog",
            description: "Vêtements que le moteur sait tailler (place, couche, étoffe habituelle) et étoffes avec leurs grandeurs réelles : masse, raideurs, épaisseur, frottement.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

impl ToolContext<'_> {
    fn put_on(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let summary = format!("entité {} : {}", plan.id.0, plan.summary);
        let out = json!({ "id": plan.id, "summary": plan.summary });
        Ok((vec![json_text(&out)], summary))
    }

    /// Refuse d'habiller ce qui n'a pas de corps.
    fn has_body(&mut self, id: Option<u64>) -> Result<(), String> {
        let Some(id) = id else { return Ok(()) };
        let world = &mut self.engine.world;
        let entity = se_command::entity_by_id(world, EntityId(id)).map_err(|e| e.to_string())?;
        if world.get::<se_character::Character>(entity).is_some()
            || world.get::<se_ecs::Model3d>(entity).is_some()
        {
            return Ok(());
        }
        Err(format!(
            "l'entité {id} n'a pas de corps à habiller : il faut un « Character » (character_create) ou un « Model3d » humain avec squelette, par exemple models/corps_reference.glb"
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_clothes(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let request = Value::Object(args.clone());
        let id = args.get("id").and_then(Value::as_u64);
        let plan = match tool {
            "clothes_dress" => self.has_body(id).and_then(|()| {
                let request = serde_json::from_value(request).map_err(|e| {
                    format!(
                        "{e} ; « pieces » : noms ou objets {{\"garment\", \"ease\", …}}, vêtements : {}",
                        GARMENTS.map(|g| g.name).join(", ")
                    )
                })?;
                dress_command(&mut self.engine.world, request)
            }),
            "clothes_remove" => serde_json::from_value(request)
                .map_err(|e| e.to_string())
                .and_then(|r| undress_command(&mut self.engine.world, r)),
            "clothes_state" => {
                let found = describe_clothes(&mut self.engine.world, id.map(EntityId));
                return Some(found.map(|v| (vec![json_text(&v)], "tenue lue".to_owned())));
            }
            "clothes_catalog" => {
                let out = vec![json_text(&describe_catalogue())];
                return Some(Ok((out, "vêtements et étoffes".to_owned())));
            }
            _ => return None,
        };
        Some(plan.and_then(|plan| self.put_on(client, tool, plan)))
    }
}
