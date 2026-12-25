//! Phase 119 : outils MCP de la casse et des corps mous.
//!
//! Un objet cassable ou mou se crée en une phrase ; sa résistance et sa rigidité viennent de
//! sa matière réelle.

use se_command::EntityId;
use se_destruction::{Plan, describe_state, hit, object_command, settings_command, soft_command};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "destruction_object",
    "destruction_hit",
    "soft_body",
    "destruction_state",
    "destruction_settings",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let id = json!({ "type": "integer", "minimum": 1 });
    vec![
        ToolDef {
            name: "destruction_object",
            description: "Crée un objet cassable (sans `id`), ou rend cassable, règle ou répare un objet existant (`id`, qui doit avoir un Collider3d) : seuls les champs donnés changent. `kind` : wall (mur de briques), pane (vitre), floor (plancher), crate (caisse creuse), vase, block (pierre). `position` : milieu du dessous ; `size` : largeur, hauteur, épaisseur en mètres. Il casse quand un choc ou une charge dépasse la résistance réelle de sa `material` (« brique », « verre », « béton », « chêne »…) et à la façon de cette matière : longs éclats pour le verre, petits dés pour `glass_tempered` (verre trempé), étoile qui tient en place pour `glass_laminated` (verre feuilleté), échardes pour le bois ; les métaux et les caoutchoucs plient et sont refusés. `pieces` : nombre de morceaux (0 = selon le choc) ; `shell` : épaisseur des parois d'un objet creux ; `anchors` : bottom (posé), edges (tenu par ses bords), none ; `joint` : résistance du mortier en MPa ; `grain` : sens des fibres du bois, x, y ou z (défaut : le plus grand côté) ; `strength` : part de la résistance réelle (0.2 = très fragile) ; `repair: true` remet entier un objet brisé. Annulable en une fois.",
            schema: object(
                json!({
                    "id": id,
                    "kind": { "type": "string", "enum": ["wall", "pane", "floor", "crate", "vase", "block"] },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec3,
                    "yaw": { "type": "number" },
                    "material": { "type": "string" },
                    "finish": { "type": "string" },
                    "pieces": { "type": "integer", "minimum": 0, "maximum": 1000 },
                    "shell": { "type": "number", "minimum": 0 },
                    "anchors": { "type": "string", "enum": ["bottom", "edges", "none"] },
                    "strength": { "type": "number", "minimum": 0, "maximum": 100 },
                    "joint": { "type": "number", "minimum": 0 },
                    "grain": { "type": "string", "enum": ["x", "y", "z"] },
                    "seed": { "type": "integer", "minimum": 0 },
                    "movable": { "type": "boolean" },
                    "repair": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "destruction_hit",
            description: "Frappe un objet cassable et dit tout de suite s'il cède : force du choc, force et vitesse qu'il faut pour le casser. `mass` en kg (défaut 5), `speed` en m/s (défaut 15), `point` d'impact (défaut : son milieu), `direction` (défaut : à travers son côté le plus mince), `radius` et `material` de ce qui frappe (défaut : boule d'acier), `by` : entité responsable, reçue par on_break. Avancez ensuite d'un tick avec `step` ; `destruction_object` avec `repair: true` remet l'objet entier.",
            schema: object(
                json!({
                    "id": id,
                    "point": vec3,
                    "direction": vec3,
                    "speed": { "type": "number", "minimum": 0, "maximum": 5000 },
                    "mass": { "type": "number", "exclusiveMinimum": 0 },
                    "radius": { "type": "number", "exclusiveMinimum": 0 },
                    "material": { "type": "string" },
                    "by": id
                }),
                &["id"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "soft_body",
            description: "Crée un objet mou (sans `id`), ou rend mou ou règle un objet existant (`id`). Il s'écrase, rebondit, reprend sa forme et flotte selon la rigidité et la densité réelles de sa `material` (« mousse », « caoutchouc », « flexible_foam_very_light », « silicone_rubber »… ; les matières trop rigides sont refusées). `shape` : box, ball, capsule ou cylinder ; `size` en mètres ; `position` : son centre. Pour un effet précis : `young` en MPa (gelée 0.01, ballon mou 0.05, mousse 0.5, caoutchouc 5 ; 0 = celle de la matière), `density` en kg/m³, `damping` (part d'énergie perdue à chaque oscillation, 0 à 0.99), `cells` : finesse de 2 à 10 (défaut 4, plus fin = plus lent), `pinned: true` fixe le dessous. Annulable en une fois.",
            schema: object(
                json!({
                    "id": id,
                    "name": { "type": "string" },
                    "shape": { "type": "string", "enum": ["box", "ball", "capsule", "cylinder"] },
                    "size": vec3,
                    "position": vec3,
                    "material": { "type": "string" },
                    "young": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "poisson": { "type": "number", "minimum": 0, "maximum": 0.49 },
                    "density": { "type": "number", "minimum": 0 },
                    "friction": { "type": "number", "minimum": 0 },
                    "damping": { "type": "number", "minimum": 0, "maximum": 0.99 },
                    "strength": { "type": "number", "minimum": 0.01, "maximum": 1 },
                    "cells": { "type": "integer", "minimum": 2, "maximum": 10 },
                    "pinned": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "destruction_state",
            description: "Mesure la destruction au dernier tick : pour chaque objet cassable, la charge qu'il porte, la vitesse qui le casse, son usure et ses fissures ; pour chaque objet brisé, ses morceaux en place, détachés, en mouvement et retirés ; pour chaque corps mou, sa taille, son volume et son repos ; pour chaque machine d'essai, son avancement, sa force et son résultat ; les dernières cassures (cause, force, énergie) et les problèmes avec leur remède. `id` : un seul objet.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "destruction_settings",
            description: "Limites de la destruction dans la scène : `max_debris` morceaux détachés gardés en même temps (défaut 800, les plus anciens au repos partent d'abord), `max_pieces` par objet (défaut 200), `network_kb` : débit par joueur en Ko/s pour les morceaux et les corps mous (défaut 8). Annulable.",
            schema: object(
                json!({
                    "max_debris": { "type": "integer", "minimum": 0, "maximum": 20000 },
                    "max_pieces": { "type": "integer", "minimum": 2, "maximum": 1000 },
                    "network_kb": { "type": "number", "minimum": 0.5, "maximum": 1000 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
    ]
}

pub(crate) fn request<T: serde::de::DeserializeOwned>(
    args: &Map<String, Value>,
) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    fn run_destruction(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let state = describe_state(&mut self.engine.world, Some(plan.id));
        let line = ["breakable", "broken", "soft"]
            .iter()
            .find_map(|key| state[*key].get(0).cloned());
        let out = json!({ "id": plan.id, "summary": plan.summary, "state": line });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_destruction(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let registry = &self.engine.registry.clone();
        Some(match tool {
            "destruction_object" => request(args)
                .and_then(|r| object_command(&mut self.engine.world, registry, r))
                .and_then(|plan| self.run_destruction(client, tool, plan)),
            "soft_body" => request(args)
                .and_then(|r| soft_command(&mut self.engine.world, registry, r))
                .and_then(|plan| self.run_destruction(client, tool, plan)),
            "destruction_settings" => request(args)
                .and_then(|r| settings_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_destruction(client, tool, plan)),
            "destruction_hit" => request(args)
                .and_then(|r| hit(&mut self.engine.world, &r))
                .map(|out| {
                    let verb = if out["breaks"] == json!(true) {
                        "cède"
                    } else {
                        "tient"
                    };
                    let summary = format!("coup sur {} : il {verb}", out["id"]);
                    (vec![json_text(&out)], summary)
                }),
            "destruction_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let state = describe_state(&mut self.engine.world, id);
                let count = |key: &str| state[key].as_array().map_or(0, Vec::len);
                let summary = format!(
                    "{} objet(s) cassable(s), {} brisé(s), {} mou(s)",
                    count("breakable"),
                    count("broken"),
                    count("soft")
                );
                Ok((vec![json_text(&state)], summary))
            }
            _ => return None,
        })
    }
}
