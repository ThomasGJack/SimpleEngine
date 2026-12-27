//! Outils MCP du corps crédible (phase 127) : objet tenu en main (`anim_hold_item`), mains
//! posées (`anim_reach`), regard (`anim_look_at`) et contrôle de la pose (`body_state`).
//!
//! Tout passe par `Command` : un undo rend l'objet, la main ou le regard.

use glam::Vec3;
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{BoneSocket, HandTarget, LookAt, Model3d, Parent, Reach, Transform3d};
use se_nav::NavDoor;
use serde_json::{Map, Value, json};

use crate::ToolHints;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, json_text, safe_path};
use crate::tools::{ToolDef, object};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["anim_hold_item", "anim_reach", "anim_look_at", "body_state"];

/// Épée du moteur, copiée dans le projet la première fois qu'un personnage en demande une.
const SWORD: &str = "models/epee.glb";
/// Tenue de l'épée du moteur : lame basse, dans le prolongement du bras relâché (degrés).
const SWORD_GRIP: Vec3 = Vec3::new(-60.0, 0.0, 0.0);
const SWORD_GLB: &[u8] = include_bytes!("../../../assets/models/epee.glb");

fn entity_prop(what: &str) -> Value {
    json!({ "type": "integer", "minimum": 1, "description": what })
}

fn vec3_prop(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": what })
}

/// Définitions des outils.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "anim_hold_item",
            description: "Met un objet dans la main d'un personnage : il suit la main dans toutes les animations, chez tous les joueurs. Sans `item` ni `model` : une épée. `item` = entité existante, `model` = .glb à créer. `bone` : main_droite (défaut), main_gauche, tete (chapeau), torse (sac à dos), bassin, ou un os du modèle. Dans une main, +Y va du côté du pouce (la lame) et −Z vers le bout des doigts ; `offset` (m) et `rotation` (degrés) corrigent la prise. `release: true` : lâche ce que tient cet os. Annulable.",
            schema: object(
                json!({ "id": entity_prop("Personnage"),
                        "item": entity_prop("Objet déjà dans la scène"),
                        "model": { "type": "string", "description": "Modèle .glb de l'objet à créer" },
                        "name": { "type": "string" },
                        "bone": { "type": "string" },
                        "offset": vec3_prop("Décalage dans la main (m)"),
                        "rotation": vec3_prop("Rotation dans la main (degrés)"),
                        "release": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "anim_reach",
            description: "Pose la main d'un personnage sur un objet ou un point : `target` (entité ; le point le plus proche de sa surface, ou la poignée d'une porte, est choisi tout seul) ou `point` [x, y, z] du monde. `hand` : droite, gauche ou auto (la plus proche). La main suit l'objet, la paume à plat, et lâche s'il s'éloigne à plus d'un bras. `release: true` : retire la main. Annulable.",
            schema: object(
                json!({ "id": entity_prop("Personnage"),
                        "target": entity_prop("Objet à toucher"),
                        "point": vec3_prop("Point du monde, ou de `target` dans son repère"),
                        "normal": vec3_prop("Direction sortante de la surface (facultatif)"),
                        "hand": { "type": "string", "enum": ["droite", "gauche", "auto"] },
                        "release": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "anim_look_at",
            description: "Fait regarder une entité (`target`, suivie quand elle bouge ; les yeux d'un personnage) ou un point du monde (`point`). La tête tourne, le buste accompagne ; au-delà de ce qu'un cou permet, le personnage renonce. `weight` 0 à 1. `stop: true` : regarde de nouveau devant lui. Annulable.",
            schema: object(
                json!({ "id": entity_prop("Personnage"),
                        "target": entity_prop("Entité regardée"),
                        "point": vec3_prop("Point du monde, ou décalage dans le repère de `target`"),
                        "weight": { "type": "number", "minimum": 0, "maximum": 1 },
                        "stop": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "body_state",
            description: "Mesure la pose d'un personnage : chaque main (poids, distance entre la paume et son but, contact), regard (angles, hors de portée), objets tenus, et anatomie : centre de masse, articulations au-delà de la limite humaine, membres dans le décor.",
            schema: object(json!({ "id": entity_prop("Personnage") }), &["id"]),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn arg_id(args: &Map<String, Value>, key: &str) -> Result<Option<EntityId>, String> {
    match args.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|id| *id >= 1)
            .map(|id| Some(EntityId(id)))
            .ok_or_else(|| {
                format!("argument « {key} » invalide : identifiant d'entité (entier ≥ 1) attendu")
            }),
    }
}

fn arg_vec3(args: &Map<String, Value>, key: &str) -> Result<Option<Vec3>, String> {
    match args.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => serde_json::from_value::<Vec3>(v.clone())
            .ok()
            .filter(|v| v.is_finite())
            .map(Some)
            .ok_or_else(|| format!("argument « {key} » invalide : [x, y, z] attendu, reçu {v}")),
    }
}

fn arg_flag(args: &Map<String, Value>, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn required_id(args: &Map<String, Value>) -> Result<EntityId, String> {
    arg_id(args, "id")?
        .ok_or_else(|| "argument « id » manquant (personnage, entier ≥ 1)".to_owned())
}

fn component(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    /// Outils du corps ; `None` si `tool` n'en est pas un.
    pub(crate) fn call_body(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "anim_hold_item" => self.hold_item(client, args),
            "anim_reach" => self.reach(client, args),
            "anim_look_at" => self.look_at(client, args),
            "body_state" => self.body_state(args),
            _ => return None,
        })
    }

    fn check_target(
        &mut self,
        id: EntityId,
        me: EntityId,
    ) -> Result<se_ecs::entity::Entity, String> {
        if id == me {
            return Err(format!("l'entité {id} ne peut pas se viser elle-même"));
        }
        entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())
    }

    fn held_by(&mut self, id: EntityId) -> Vec<(EntityId, String)> {
        let mut query = self
            .engine
            .world
            .query::<(&EntityId, &Parent, &BoneSocket)>();
        let mut held: Vec<_> = query
            .iter(&self.engine.world)
            .filter(|(_, p, _)| p.id == id)
            .map(|(item, _, s)| (*item, s.bone.clone()))
            .collect();
        held.sort();
        held
    }

    fn hold_item(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let (entity, model) = self.anim_entity(id)?;
        let bone = args
            .get("bone")
            .and_then(Value::as_str)
            .unwrap_or("main_droite")
            .to_owned();
        let skeleton = self
            .anim_assets()
            .skeleton(&model)
            .map_err(|e| e.to_string())?;
        se_anim::check_bone(&skeleton, &bone)?;
        let mut commands = Vec::new();
        // Un seul objet par os : le précédent est posé là où il est.
        let item = arg_id(args, "item")?;
        for (held, on) in self.held_by(id) {
            if on == bone && Some(held) != item {
                for name in ["BoneSocket", "Parent"] {
                    commands.push(Command::RemoveComponent {
                        id: held,
                        name: name.to_owned(),
                    });
                }
            }
        }
        if arg_flag(args, "release") {
            if commands.is_empty() {
                return Err(format!("l'entité {id} ne tient rien avec « {bone} »"));
            }
            self.execute(
                client,
                "anim_hold_item",
                Command::Batch {
                    label: format!("lâcher l'objet de l'entité {id}"),
                    commands,
                },
            )?;
            let summary = format!("l'entité {id} lâche ce que tenait « {bone} »");
            return Ok((vec![json_text(&json!({ "summary": summary }))], summary));
        }
        let default_sword = item.is_none() && args.get("model").and_then(Value::as_str).is_none();
        let grip = if default_sword {
            SWORD_GRIP
        } else {
            Vec3::ZERO
        };
        let local = Transform3d {
            translation: arg_vec3(args, "offset")?.unwrap_or(Vec3::ZERO),
            rotation: arg_vec3(args, "rotation")?.unwrap_or(grip),
            scale: item
                .and_then(|i| entity_by_id(&mut self.engine.world, i).ok())
                .and_then(|e| self.engine.world.get::<Transform3d>(e))
                .map_or(Vec3::ONE, |t| t.scale),
            ..Transform3d::IDENTITY
        };
        let parent = json!({ "id": id.0, "local": component(&local)? });
        let socket = component(&BoneSocket::new(bone.clone()))?;
        let model = match (args.get("model").and_then(Value::as_str), item) {
            (Some(_), Some(_)) => {
                return Err(
                    "donnez « item » (objet existant) ou « model » (objet à créer), pas les deux"
                        .into(),
                );
            }
            (Some(m), None) => {
                let path = safe_path(self.assets_root, m, "glb")?;
                if !path.exists() {
                    return Err(format!(
                        "modèle « {m} » introuvable dans les assets. Sans « model » ni « item », le personnage reçoit l'épée du moteur"
                    ));
                }
                Some(m.to_owned())
            }
            (None, None) => {
                let path = safe_path(self.assets_root, SWORD, "glb")?;
                if !path.exists() {
                    commands.push(Command::WriteFile {
                        path: path.display().to_string(),
                        contents: Some(SWORD_GLB.to_vec()),
                    });
                }
                Some(SWORD.to_owned())
            }
            (None, Some(item)) => {
                self.check_target(item, id)?;
                None
            }
        };
        match (item, &model) {
            (Some(item), _) => {
                for (name, value) in [("BoneSocket", socket), ("Parent", parent)] {
                    commands.push(Command::SetComponent {
                        id: item,
                        name: name.to_owned(),
                        value,
                    });
                }
            }
            (None, model) => {
                let model = model.clone().unwrap_or_default();
                let name = args.get("name").and_then(Value::as_str).map_or_else(
                    || {
                        std::path::Path::new(&model).file_stem().map_or_else(
                            || "objet".to_owned(),
                            |s| s.to_string_lossy().into_owned(),
                        )
                    },
                    str::to_owned,
                );
                let at = self
                    .engine
                    .world
                    .get::<Transform3d>(entity)
                    .copied()
                    .unwrap_or_default();
                let mut components = se_ecs::SerializedComponents::new();
                components.insert("Name".into(), json!(name));
                components.insert("Transform3d".into(), component(&at)?);
                components.insert("Model3d".into(), component(&Model3d::new(model))?);
                components.insert("BoneSocket".into(), socket);
                components.insert("Parent".into(), parent);
                commands.push(Command::CreateEntity {
                    id: None,
                    components,
                    scene_order: None,
                });
            }
        }
        self.execute(
            client,
            "anim_hold_item",
            Command::Batch {
                label: format!("objet tenu par l'entité {id}"),
                commands,
            },
        )?;
        se_anim::step_sockets(&mut self.engine.world);
        let held = self.held_by(id);
        let item = held.iter().rev().find(|(_, on)| *on == bone).map(|h| h.0.0);
        let summary = format!(
            "l'entité {id} tient l'objet {} avec « {bone} »",
            item.map_or_else(|| "?".to_owned(), |i| i.to_string())
        );
        Ok((
            vec![json_text(
                &json!({ "summary": summary, "item": item, "bone": bone, "model": model }),
            )],
            summary,
        ))
    }

    fn reach(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let (entity, _) = self.anim_entity(id)?;
        if arg_flag(args, "release") {
            if self.engine.world.get::<Reach>(entity).is_none() {
                return Err(format!("l'entité {id} n'a la main posée sur rien"));
            }
            self.execute(
                client,
                "anim_reach",
                Command::RemoveComponent {
                    id,
                    name: se_ecs::REACH.into(),
                },
            )?;
            let summary = format!("l'entité {id} retire ses mains");
            return Ok((vec![json_text(&json!({ "summary": summary }))], summary));
        }
        let (target, point) = (arg_id(args, "target")?, arg_vec3(args, "point")?);
        let me = self
            .engine
            .world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        let mut normal = arg_vec3(args, "normal")?;
        let (point, world_point) = match (target, point) {
            (None, None) => {
                return Err("donnez « target » (entité à toucher) ou « point » [x, y, z]".into());
            }
            (None, Some(p)) => (p, p),
            (Some(t), given) => {
                let e = self.check_target(t, id)?;
                let world = &self.engine.world;
                let at = world.get::<Transform3d>(e).copied().ok_or_else(|| {
                    format!("l'entité {t} n'a pas de Transform3d : rien à toucher")
                })?;
                let found = match (given, world.get::<NavDoor>(e)) {
                    (Some(p), _) => (p, normal),
                    (None, Some(door)) => {
                        let from = at.matrix().inverse().transform_point3(me.translation);
                        let (p, n) = door.handle(from.z);
                        (p / at.scale, Some(n))
                    }
                    _ => se_script::hand_point(world, entity, e),
                };
                normal = normal.or(found.1);
                (found.0, at.matrix().transform_point3(found.0))
            }
        };
        let right = match args.get("hand").and_then(Value::as_str) {
            Some("droite") => true,
            Some("gauche") => false,
            None | Some("auto") => se_script::nearest_hand(&self.engine.world, entity, world_point),
            Some(other) => {
                return Err(format!(
                    "main « {other} » inconnue : droite, gauche ou auto"
                ));
            }
        };
        let hand = HandTarget {
            target: target.map(|t| t.0),
            point,
            normal,
            turn: None,
        };
        let mut reach = self
            .engine
            .world
            .get::<Reach>(entity)
            .copied()
            .filter(|r| !r.auto)
            .unwrap_or_default();
        if right {
            reach.right = Some(hand);
        } else {
            reach.left = Some(hand);
        }
        self.set_component_cmd(client, "anim_reach", id, se_ecs::REACH, component(&reach)?)?;
        let side = if right { "droite" } else { "gauche" };
        let distance = world_point.distance(me.matrix().transform_point3(Vec3::Y * 1.4));
        let summary = format!(
            "l'entité {id} pose la main {side}{}",
            if distance > 0.9 {
                format!(" dès qu'il sera à portée (à {distance:.1} m de l'épaule, 0,75 m au plus)")
            } else {
                String::new()
            }
        );
        Ok((
            vec![json_text(&json!({
                "summary": summary, "hand": side, "point": world_point.to_array(),
            }))],
            summary,
        ))
    }

    fn look_at(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let (entity, _) = self.anim_entity(id)?;
        if arg_flag(args, "stop") {
            if self.engine.world.get::<LookAt>(entity).is_none() {
                return Err(format!("l'entité {id} ne regarde rien de précis"));
            }
            self.execute(
                client,
                "anim_look_at",
                Command::RemoveComponent {
                    id,
                    name: se_ecs::LOOK_AT.into(),
                },
            )?;
            let summary = format!("l'entité {id} regarde de nouveau devant elle");
            return Ok((vec![json_text(&json!({ "summary": summary }))], summary));
        }
        let (target, point) = (arg_id(args, "target")?, arg_vec3(args, "point")?);
        if let Some(t) = target {
            self.check_target(t, id)?;
        } else if point.is_none() {
            return Err("donnez « target » (entité regardée) ou « point » [x, y, z]".into());
        }
        let look = LookAt {
            target: target.map(|t| t.0),
            point,
            weight: args
                .get("weight")
                .and_then(Value::as_f64)
                .map_or(1.0, |w| w.clamp(0.0, 1.0) as f32),
            auto: false,
        };
        self.set_component_cmd(
            client,
            "anim_look_at",
            id,
            se_ecs::LOOK_AT,
            component(&look)?,
        )?;
        let summary = match (target, point) {
            (Some(t), _) => format!("l'entité {id} regarde l'entité {t}"),
            (_, p) => format!("l'entité {id} regarde le point {}", p.unwrap_or_default()),
        };
        Ok((vec![json_text(&json!({ "summary": summary }))], summary))
    }

    fn body_state(&mut self, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let (entity, _) = self.anim_entity(id)?;
        let held: Vec<Value> = self
            .held_by(id)
            .into_iter()
            .map(|(item, bone)| json!({ "item": item.0, "bone": bone }))
            .collect();
        let world = &self.engine.world;
        let body = se_anim::body_report(world, entity);
        let out = json!({
            "reach": world.get::<Reach>(entity),
            "look_at": world.get::<LookAt>(entity),
            "held": held,
            "pose": body,
            "anatomy": se_anim::anatomy_report(world, entity),
        });
        Ok((vec![json_text(&out)], format!("gestes de l'entité {id}")))
    }
}
