//! Phase 160 : outils MCP des structures porteuses, de leur effondrement et des débris.
//!
//! Un immeuble se crée en une phrase ; ce qu'il porte, ce qui cède et ce qui tombe se calculent.

use se_command::EntityId;
use se_destruction::structure::build::{
    StructurePlan, blast, clear_command, describe_structures, push, structure_command,
};
use serde_json::{Map, Value, json};

use crate::destruction::request;
use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "structure_object",
    "structure_state",
    "structure_push",
    "structure_blast",
    "debris_clear",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let id = json!({ "type": "integer", "minimum": 1 });
    vec![
        ToolDef {
            name: "structure_object",
            description: "Crée un élément qui porte vraiment une charge (sans `id`), ou rend porteur, règle ou répare un objet existant (`id`, une boîte avec Collider3d). `kind` : post (poteau), beam (poutre), slab (dalle), wall (mur porteur), building (immeuble entier : 5 étages par défaut, `floors` étages, `bays` travées [largeur, profondeur], `bay` mètres entre poteaux, `storey` hauteur d'étage, `cast: true` coulé d'un seul tenant et bien plus solidaire), pieces (toutes les constructions déjà posées avec build_place deviennent porteuses, chacune dans sa matière : fondations en béton, murs en brique, sols et toits en bois ; une porte ne porte rien, et ce qu'on bâtit ensuite contre elles porte aussi). Deux éléments qui se touchent sont liés. Chaque élément porte son poids, ce qui est posé dessus et `load` (kg répartis) ; quand un joint dépasse la résistance réelle de sa `material` (« béton », « chêne », « acier », « brique »…), l'effort passe à ses voisins, jusqu'à l'effondrement s'ils ne suffisent pas. Le bois casse en échardes, le béton en blocs, le métal plie avant de rompre. `position` : milieu du dessous ; `size` : largeur, hauteur, épaisseur en mètres ; `rebar` : armatures en part de la section (béton : 0.005 à 0.03) ; `tie` : armatures qui passent dans les liaisons ; `resting: true` : posé sans scellement ; `shell` : épaisseur d'un profilé creux ; `joint` : résistance du mortier en MPa ; `strength` : part de la résistance réelle. `repair: true` remet en place l'élément `id`, ou tous. Annulable en une fois.",
            schema: object(
                json!({
                    "id": id,
                    "kind": { "type": "string", "enum": ["post", "beam", "slab", "wall", "building", "pieces"] },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec3,
                    "yaw": { "type": "number" },
                    "material": { "type": "string" },
                    "finish": { "type": "string" },
                    "rebar": { "type": "number", "minimum": 0, "maximum": 0.08 },
                    "tie": { "type": "number", "minimum": 0, "maximum": 0.08 },
                    "resting": { "type": "boolean" },
                    "load": { "type": "number", "minimum": 0 },
                    "strength": { "type": "number", "minimum": 0, "maximum": 100 },
                    "joint": { "type": "number", "minimum": 0 },
                    "shell": { "type": "number", "minimum": 0 },
                    "floors": { "type": "integer", "minimum": 1 },
                    "bays": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 2, "maxItems": 2 },
                    "bay": { "type": "number", "exclusiveMinimum": 0 },
                    "storey": { "type": "number", "exclusiveMinimum": 0 },
                    "cast": { "type": "boolean" },
                    "repair": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
        },
        ToolDef {
            name: "structure_state",
            description: "Mesure les structures au dernier tick : pour les éléments les plus chargés (40 au plus), `used` : part de la résistance employée (1 = rupture), `weakest` : ce qui céderait en premier, effort normal, moment, charge portée, flèche ; éléments tombés, brisés, dernières ruptures avec leur cause, problèmes avec leur remède. `totals.busy` à 0 : le calcul est fini. `id` : un seul élément.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
        },
        ToolDef {
            name: "structure_push",
            description: "Pousse un élément porteur en place avec une `force` en newtons [x, y, z], au `point` donné (défaut : son milieu), pendant `seconds` (défaut : un tick). Avancez ensuite avec `step`, puis lisez `structure_state`.",
            schema: object(
                json!({
                    "id": id,
                    "point": vec3,
                    "force": vec3,
                    "seconds": { "type": "number", "minimum": 0, "maximum": 60 }
                }),
                &["id", "force"],
            ),
            permission: Permission::Run,
        },
        ToolDef {
            name: "structure_blast",
            description: "Fait exploser `tnt` kg de TNT (défaut 10) à `position` : l'onde de choc pousse chaque élément porteur selon sa distance, sa surface et sa masse, et ce qui cède entraîne ce qu'il portait. Avancez ensuite avec `step`, puis lisez `structure_state`.",
            schema: object(
                json!({
                    "position": vec3,
                    "tnt": { "type": "number", "minimum": 0.001, "maximum": 100000 }
                }),
                &["position"],
            ),
            permission: Permission::Run,
        },
        ToolDef {
            name: "debris_clear",
            description: "Déblaie : retire les morceaux détachés et les éléments tombés, sans toucher à ce qui tient encore. `position` et `radius` (défaut 5 m) limitent la zone, `id` un seul objet ; sans rien, toute la scène. Annulable en une fois.",
            schema: object(
                json!({
                    "id": id,
                    "position": vec3,
                    "radius": { "type": "number", "exclusiveMinimum": 0 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
        },
    ]
}

impl ToolContext<'_> {
    fn run_structure(&mut self, client: &str, tool: &str, made: StructurePlan) -> Out {
        let StructurePlan { plan, parts } = made;
        self.execute(client, tool, plan.command)?;
        let parts: Vec<Value> = parts
            .iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect();
        let out = json!({
            "id": plan.id,
            "summary": plan.summary,
            "parts": parts,
            "next": "avancer d'un tick (step), puis structure_state",
        });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_structure(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let registry = &self.engine.registry.clone();
        Some(match tool {
            "structure_object" => request(args)
                .and_then(|r| structure_command(&mut self.engine.world, registry, &r))
                .and_then(|made| self.run_structure(client, tool, made)),
            "structure_push" => request(args)
                .and_then(|r| push(&mut self.engine.world, &r))
                .map(|out| {
                    let summary = format!("poussée sur {}", out["id"]);
                    (vec![json_text(&out)], summary)
                }),
            "structure_blast" => request(args)
                .and_then(|r| blast(&mut self.engine.world, &r))
                .map(|out| {
                    let summary = format!("explosion de {} kg de TNT", out["tnt_kg"]);
                    (vec![json_text(&out)], summary)
                }),
            "debris_clear" => request(args)
                .and_then(|r| clear_command(&mut self.engine.world, &r))
                .and_then(|(plan, count)| {
                    if count > 0 {
                        self.execute(client, tool, plan.command)?;
                    }
                    let out = json!({ "removed": count, "summary": plan.summary });
                    Ok((vec![json_text(&out)], plan.summary))
                }),
            "structure_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let state = describe_structures(&mut self.engine.world, id);
                let count = |key: &str| state[key].as_array().map_or(0, Vec::len);
                let summary = format!(
                    "{} élément(s) porteur(s), {} tombé(s), {} brisé(s)",
                    state["totals"]["parts"],
                    count("fallen"),
                    count("broken")
                );
                Ok((vec![json_text(&state)], summary))
            }
            _ => return None,
        })
    }
}
