//! Outils MCP du corps en mouvement (phase 202) : mener un personnage quelque part en nageant,
//! en grimpant et en sautant, lire ce qu'il fait, dire ce qui se grimpe.
//!
//! Le personnage passe par les mêmes lois qu'un joueur : rien n'est joué d'avance.

use glam::DVec3;
use se_command::{Command, EntityId, assign_ids};
use se_physics::{CharacterController, Climbable, body_report, plan_trek};
use serde_json::{Map, Value, json};

use crate::ToolHints;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::{ToolDef, object};

pub(crate) const TOOLS: &[&str] = &["gesture_travel", "gesture_state", "gesture_climbable"];

fn who() -> Value {
    json!({ "type": "integer", "minimum": 0, "description": "Personnage" })
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let point =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "gesture_travel",
            description: "Mène un personnage à un ou plusieurs points du monde en franchissant ce qu'il rencontre, comme un joueur : il marche, nage si l'eau le porte, saute, s'agrippe, grimpe et se hisse. `to` : points [x, y, z] à rejoindre dans l'ordre (y = hauteur des pieds) ; vide, il s'arrête. `speed` en m/s (1,4), `sprint` pour courir. Ce qu'il porte (hand_lift, composant Burden) le ralentit et peut le faire couler. Lui donne un CharacterController s'il n'en a pas. Il se joue quand la partie tourne ; suivre avec gesture_state. Pour un long chemin dans une ville ou des étages, préférer la navigation (crowd_goto). Annulable.",
            schema: object(
                json!({ "id": who(),
                        "to": { "type": "array", "items": point, "maxItems": 64 },
                        "speed": { "type": "number", "minimum": 0.1, "maximum": 12 },
                        "sprint": { "type": "boolean" } }),
                &["id", "to"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "gesture_state",
            description: "Ce que fait le corps d'un personnage : marche, saute, grimpe, nage, plonge ; vitesse, charge portée (kg), part de l'allure gardée, buste penché, fatigue de 0 à 1, et où en est son trajet (arrivé ou bloqué, distance, secondes de nage et d'escalade).",
            schema: object(json!({ "id": who() }), &["id"]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "gesture_climbable",
            description: "Dit si l'on grimpe à un objet. Une paroi à prises, une échelle, un tronc, une corde ou un rebord se reconnaissent à leur forme, sans réglage. `climb` true : on y grimpe partout, même lisse (grillage, lierre) ; false : nulle part (vitrine) ; absent : retour à la forme. Les PNJ de la navigation passent aussi par les objets à `climb` true. Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 0, "description": "Objet" },
                        "climb": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn id_of(args: &Map<String, Value>) -> Result<EntityId, String> {
    (args.get("id").and_then(Value::as_u64))
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant : numéro d'entité attendu".to_owned())
}

impl ToolContext<'_> {
    pub(crate) fn call_gestures(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !TOOLS.contains(&tool) {
            return None;
        }
        Some(self.gesture(client, tool, args))
    }

    fn gesture(&mut self, client: &str, tool: &str, args: &Map<String, Value>) -> Out {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        self.install_physics_components()?;
        let id = id_of(args)?;
        let entity =
            se_command::entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        match tool {
            "gesture_state" => {
                let state = body_report(&self.engine.world, entity)?;
                Ok((vec![json_text(&state)], format!("corps de l'entité {id}")))
            }
            "gesture_climbable" => {
                let climb = args.get("climb").and_then(Value::as_bool);
                let has = self.engine.world.get::<Climbable>(entity).is_some();
                let summary = match climb {
                    Some(true) => format!("on grimpe partout sur l'entité {id}"),
                    Some(false) => format!("on ne grimpe pas sur l'entité {id}"),
                    None => format!("l'entité {id} se grimpe selon sa forme"),
                };
                let command = match climb {
                    Some(everywhere) => Some(Command::SetComponent {
                        id,
                        name: "Climbable".into(),
                        value: json!(Climbable { everywhere }),
                    }),
                    None => has.then(|| Command::RemoveComponent {
                        id,
                        name: "Climbable".into(),
                    }),
                };
                if let Some(command) = command {
                    self.execute(client, tool, command)?;
                }
                Ok((
                    vec![json_text(&json!({ "id": id.0, "summary": summary }))],
                    summary,
                ))
            }
            _ => self.travel(client, id, entity, args),
        }
    }

    fn travel(
        &mut self,
        client: &str,
        id: EntityId,
        entity: se_ecs::entity::Entity,
        args: &Map<String, Value>,
    ) -> Out {
        let to: Vec<DVec3> = args
            .get("to")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| format!("argument « to » : liste de points [x, y, z] attendue : {e}"))?
            .ok_or("argument « to » manquant : liste de points [x, y, z]")?;
        #[allow(clippy::cast_possible_truncation)]
        let speed = args.get("speed").and_then(Value::as_f64).map(|v| v as f32);
        let sprint = args.get("sprint").and_then(Value::as_bool) == Some(true);
        let mut commands = Vec::new();
        let summary = if to.is_empty() {
            if self.engine.world.get::<se_physics::Trek>(entity).is_some() {
                commands.push(Command::RemoveComponent {
                    id,
                    name: "Trek".into(),
                });
            }
            if let Some(mut c) = self
                .engine
                .world
                .get::<CharacterController>(entity)
                .copied()
            {
                c.input = se_physics::CharacterInput::default();
                commands.push(Command::SetComponent {
                    id,
                    name: "CharacterController".into(),
                    value: json!(c),
                });
            }
            format!("l'entité {id} s'arrête")
        } else {
            let points = to.len();
            let (trek, new) = plan_trek(&self.engine.world, entity, to, speed, sprint)?;
            if let Some(new) = new {
                commands.push(Command::SetComponent {
                    id,
                    name: "CharacterController".into(),
                    value: json!(new),
                });
                if let Some(stride) = se_anim::stride_for(&self.engine.world, entity) {
                    commands.push(Command::SetComponent {
                        id,
                        name: "Stride".into(),
                        value: json!(stride),
                    });
                }
            }
            commands.push(Command::SetComponent {
                id,
                name: "Trek".into(),
                value: serde_json::to_value(trek).map_err(|e| e.to_string())?,
            });
            format!("l'entité {id} part vers {points} point(s)")
        };
        if !commands.is_empty() {
            self.execute(
                client,
                "gesture_travel",
                Command::Batch {
                    label: "Trajet".into(),
                    commands,
                },
            )?;
        }
        Ok((
            vec![json_text(&json!({
                "id": id.0,
                "summary": summary,
                "next": "le trajet se joue quand la partie tourne (play, ou pause puis step) ; suivre avec gesture_state",
            }))],
            summary,
        ))
    }
}
