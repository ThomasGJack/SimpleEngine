//! Outils MCP des mains (phase 201) : prendre, donner, lancer, poser, pousser, tourner, et des
//! objets de tous les jours à saisir.
//!
//! Aucun point d'attache à placer : la prise est calculée pour n'importe quel objet. Les gestes
//! se jouent quand la partie tourne.

use glam::Vec3;
use se_command::{Command, EntityId, assign_ids};
use se_ecs::{Grip, RealMaterial, Transform3d};
use se_gen::{Material, Mesh, Model, Part, write_glb};
use se_hands::catalog::{Thing, things};
use se_hands::{Act, BuiltinShapes, HANDS, Hands, Order, Side, order};
use se_physics::{BodyKind, Collider3d, FitKind, RigidBody3d, fit_shape};
use serde_json::{Map, Value, json};

use crate::ToolHints;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, json_text, safe_path};
use crate::tools::{ToolDef, object};

pub(crate) const TOOLS: &[&str] = &[
    "hand_objects",
    "hand_take",
    "hand_lift",
    "hand_give",
    "hand_put",
    "hand_throw",
    "hand_push",
    "hand_turn",
    "hand_state",
];

fn who() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "Personnage à squelette humain" })
}

fn entity(what: &str) -> Value {
    json!({ "type": "integer", "minimum": 1, "description": what })
}

fn vec3(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": what })
}

fn hand() -> Value {
    json!({ "type": "string", "enum": ["droite", "gauche", "auto"], "description": "auto par défaut : la plus commode" })
}

fn grips() -> Vec<String> {
    Grip::ALL.into_iter().map(se_hands::act::label).collect()
}

pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let names: Vec<&str> = things().iter().map(|t| t.name).collect();
    vec![
        ToolDef {
            name: "hand_objects",
            description: "Crée des objets de tous les jours prêts à saisir (tasse, verre, marteau, clé, livre…), avec leur matière, leur poids et leur collision. `names` : lesquels ; sans lui, la liste est renvoyée et rien n'est créé. `position` : le premier, posé par son dessous ; les suivants s'alignent vers +X tous les `spacing` m (0,3). Tout autre modèle importé se saisit aussi, sans réglage. Annulable d'un seul undo.",
            schema: object(
                json!({ "names": { "type": "array", "items": { "type": "string", "enum": names }, "maxItems": 30 },
                        "position": vec3("Où poser le premier (m)"),
                        "yaw": { "type": "number", "description": "Lacet (degrés)" },
                        "spacing": { "type": "number", "minimum": 0.02, "maximum": 10 } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_take",
            description: "Un personnage prend un objet à portée de bras (jusqu'au sol : il se baisse). La prise est choisie toute seule d'après la forme, le poids et le nom de l'objet : la tasse par l'anse, le marteau par le manche. Les doigts se ferment sans traverser et serrent avec une vraie force : trop lourd ou mouillé, l'objet glisse. `grip` impose une prise. Les ordres s'enchaînent ; ils se jouent quand la partie tourne (play, ou pause puis step). Suivre avec hand_state. Annulable.",
            schema: object(
                json!({ "id": who(), "item": entity("Objet à prendre"), "hand": hand(),
                        "grip": { "type": "string", "enum": grips() } }),
                &["id", "item"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_lift",
            description: "Un personnage soulève un objet lourd ou encombrant à deux mains (caisse, planche, sac, meuble). `way` : « arms » (dans les bras), « shoulder » (sur l'épaule), « back » (dans le dos, mains libres), « drag » (au sol, tiré ou poussé en marchant). `with` : un autre personnage qui prend l'autre bout ; le premier conduit. Au-delà de 50 kg par personne, il refuse et le dit. Le poids le penche, le ralentit, le fatigue et peut le faire couler. Il pose avec hand_put, lâche avec hand_put sans `at`. Marche ensuite avec gesture_travel. Annulable.",
            schema: object(
                json!({ "id": who(), "item": entity("Objet à porter"),
                        "way": { "type": "string", "enum": ["arms", "shoulder", "back", "drag"] },
                        "with": entity("Second porteur") }),
                &["id", "item"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_give",
            description: "Donne l'objet tenu au personnage `to` (à moins de 1,35 m) : il le prend par un endroit libre, et l'objet change de main d'un coup chez tous les joueurs. Sans `to` : le passe dans l'autre main. Peut suivre hand_take sans attendre. Annulable.",
            schema: object(
                json!({ "id": who(), "to": entity("Personnage qui reçoit"), "hand": hand() }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_put",
            description: "Pose l'objet tenu : `at` est le point du monde où arrive son origine, `yaw` son lacet (degrés, le plus commode par défaut). Sans `at` : le lâche sur place. Annulable.",
            schema: object(
                json!({ "id": who(), "at": vec3("Point du monde"), "yaw": { "type": "number" }, "hand": hand() }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_throw",
            description: "Lance l'objet tenu vers le point `at`, ou à la vitesse `velocity` (m/s), ou droit devant. La vitesse est limitée par la force d'un bras : environ 23 m/s pour une balle, 4 m/s pour 20 kg. Annulable.",
            schema: object(
                json!({ "id": who(), "at": vec3("Point visé (monde)"), "velocity": vec3("Vitesse de départ (m/s)"), "hand": hand() }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_push",
            description: "Pousse des deux mains à plat l'objet dynamique placé devant le personnage : `force` en newtons (250), pendant `seconds` (1). Les mains lâchent quand l'objet s'éloigne. Annulable.",
            schema: object(
                json!({ "id": who(), "item": entity("Objet à pousser"),
                        "force": { "type": "number", "minimum": 1, "maximum": 2000 },
                        "seconds": { "type": "number", "minimum": 0.05, "maximum": 60 } }),
                &["id", "item"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_turn",
            description: "Tourne sur place un objet fixe sans l'emporter : clé dans une serrure, levier, vanne, volant. Il tourne autour de son origine de `degrees` autour de `axis` (repère de l'objet, [0, 0, 1] par défaut) en `seconds` ; au-delà de 80°, la main reprend sa prise. Annulable.",
            schema: object(
                json!({ "id": who(), "item": entity("Objet à tourner"),
                        "degrees": { "type": "number", "minimum": -3600, "maximum": 3600 },
                        "axis": vec3("Axe dans le repère de l'objet"),
                        "seconds": { "type": "number", "minimum": 0.05, "maximum": 60 }, "hand": hand() }),
                &["id", "item", "degrees"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "hand_state",
            description: "Ce que font les mains d'un personnage : objet tenu, prise, poids, serrage et force retenue (N), glissement, geste en cours, ordres qui attendent, derniers événements (pris, donné, glissé, impossible et pourquoi).",
            schema: object(json!({ "id": who() }), &["id"]),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn arg<T: serde::de::DeserializeOwned>(
    args: &Map<String, Value>,
    name: &str,
) -> Result<Option<T>, String> {
    match args.get(name).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|e| format!("argument « {name} » invalide ({v}) : {e}")),
    }
}

fn need<T: serde::de::DeserializeOwned>(
    args: &Map<String, Value>,
    name: &str,
) -> Result<T, String> {
    arg(args, name)?.ok_or_else(|| format!("argument « {name} » manquant"))
}

fn side(args: &Map<String, Value>) -> Result<Option<Side>, String> {
    match args.get("hand").and_then(Value::as_str) {
        None | Some("auto") => Ok(None),
        Some("droite") => Ok(Some(Side::Right)),
        Some("gauche") => Ok(Some(Side::Left)),
        Some(other) => Err(format!(
            "« hand » : « {other} » inconnu ; possibles : droite, gauche, auto"
        )),
    }
}

/// Modèle `.glb` d'un objet du catalogue, arêtes vives gardées.
fn model(thing: &Thing) -> Vec<u8> {
    let faces: Vec<Vec3> = thing
        .triangles
        .iter()
        .map(|[a, b, c]| (b - a).cross(c - a))
        .collect();
    let key = |p: Vec3| (p * 1e5).round().as_ivec3();
    let mut around: std::collections::HashMap<glam::IVec3, Vec<usize>> = Default::default();
    for (i, t) in thing.triangles.iter().enumerate() {
        for p in t {
            around.entry(key(*p)).or_default().push(i);
        }
    }
    let (mut positions, mut normals) = (Vec::new(), Vec::new());
    for (i, t) in thing.triangles.iter().enumerate() {
        let own = faces[i].normalize_or(Vec3::Y);
        for p in t {
            // Lissé entre faces proches, vif au-delà de 40°.
            let smooth: Vec3 = around[&key(*p)]
                .iter()
                .map(|f| faces[*f])
                .filter(|f| f.normalize_or(own).dot(own) > 0.766)
                .sum();
            positions.push(p.to_array());
            normals.push(smooth.normalize_or(own).to_array());
        }
    }
    let count = u32::try_from(positions.len()).unwrap_or(0);
    let metal = matches!(thing.material, "steel" | "aluminium_alloy");
    let glossy = metal || matches!(thing.material, "glass" | "hdpe");
    let [r, g, b] = thing.color;
    write_glb(&Model {
        name: thing.name.to_owned(),
        parts: vec![Part {
            name: "objet".to_owned(),
            mesh: Mesh {
                positions,
                normals,
                uvs: Vec::new(),
                indices: (0..count).collect(),
            },
            material: Material {
                name: thing.material.to_owned(),
                base_color: [r, g, b, 1.0],
                roughness: if glossy { 0.3 } else { 0.75 },
                metallic: f32::from(u8::from(metal)),
                emissive: [0.0; 3],
                texture: None,
            },
        }],
        skeleton: None,
    })
}

fn slug(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            'à' | 'â' => 'a',
            'é' | 'è' | 'ê' => 'e',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'û' | 'ù' => 'u',
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        })
        .collect()
}

impl ToolContext<'_> {
    pub(crate) fn call_hands(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !TOOLS.contains(&tool) {
            return None;
        }
        Some(self.hands_ready().and_then(|()| match tool {
            "hand_objects" => self.hand_objects(client, args),
            "hand_state" => {
                let id = EntityId(need(args, "id")?);
                let state = order::state(&mut self.engine.world, id)?;
                Ok((vec![json_text(&state)], format!("mains de l'entité {id}")))
            }
            _ => self.hand_order(client, tool, args),
        }))
    }

    /// Mains installées, même dans un moteur monté à la main (tests, outils).
    fn hands_ready(&mut self) -> Result<(), String> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        if self.engine.world.contains_resource::<BuiltinShapes>() {
            return Ok(());
        }
        self.install_physics_components()?;
        se_hands::install_hands(self.engine, BuiltinShapes(se_render::builtin_shape))
            .map_err(|e| e.to_string())
    }

    fn hand_order(&mut self, client: &str, tool: &str, args: &Map<String, Value>) -> Out {
        let id = EntityId(need(args, "id")?);
        let hand = side(args)?;
        let act = match tool {
            "hand_take" => Act::Take {
                item: need(args, "item")?,
                grip: arg(args, "grip")?,
            },
            "hand_lift" => Act::Lift {
                item: need(args, "item")?,
                way: arg(args, "way")?.unwrap_or_default(),
                with: arg(args, "with")?,
            },
            "hand_give" => match arg(args, "to")? {
                Some(to) if to == id.0 => {
                    return Err("« to » est le personnage lui-même : sans « to », l'objet passe dans l'autre main".into());
                }
                Some(to) => Act::Give { to },
                None => Act::Pass,
            },
            "hand_put" => match arg(args, "at")? {
                Some(at) => Act::Put {
                    at,
                    yaw: arg(args, "yaw")?,
                },
                None => Act::Drop,
            },
            "hand_throw" => Act::Throw {
                at: arg(args, "at")?,
                velocity: arg(args, "velocity")?,
            },
            "hand_push" => Act::Push {
                item: need(args, "item")?,
                force: arg(args, "force")?.unwrap_or(250.0),
                seconds: arg(args, "seconds")?.unwrap_or(1.0),
            },
            _ => Act::Turn {
                item: need(args, "item")?,
                degrees: need(args, "degrees")?,
                axis: arg(args, "axis")?.unwrap_or(Vec3::Z),
                seconds: arg(args, "seconds")?.unwrap_or(1.0),
            },
        };
        let value = order::request(&mut self.engine.world, id, Order { hand, act })?;
        self.execute(
            client,
            tool,
            Command::SetComponent {
                id,
                name: HANDS.to_owned(),
                value,
            },
        )?;
        let waiting = se_ecs::find_entity(&mut self.engine.world, id)
            .and_then(|e| self.engine.world.get::<Hands>(e))
            .map_or(0, |h| h.orders.len());
        let summary = format!("ordre donné aux mains de l'entité {id}");
        Ok((
            vec![json_text(&json!({
                "id": id.0,
                "waiting": waiting,
                "summary": summary,
                "next": "le geste se joue quand la partie tourne (play, ou pause puis step) ; suivre avec hand_state",
            }))],
            summary,
        ))
    }

    fn hand_objects(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let known = things();
        let names: Vec<String> = arg(args, "names")?.unwrap_or_default();
        if names.is_empty() {
            let list: Vec<Value> = known
                .iter()
                .map(|t| {
                    json!({ "name": t.name, "mass": t.mass, "material": t.material,
                            "grip": se_hands::act::label(t.expected) })
                })
                .collect();
            let summary = format!("{} objets à saisir", list.len());
            return Ok((vec![json_text(&json!({ "objects": list }))], summary));
        }
        let start: Vec3 = arg(args, "position")?.unwrap_or(Vec3::ZERO);
        let yaw: f32 = arg(args, "yaw")?.unwrap_or(0.0);
        let spacing: f32 = arg(args, "spacing")?.unwrap_or(0.3);
        if !start.is_finite() || !yaw.is_finite() || !(0.02..=10.0).contains(&spacing) {
            return Err("« position », « yaw » ou « spacing » hors limites".into());
        }
        let mut commands = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let thing = known.iter().find(|t| t.name == name).ok_or_else(|| {
                let all: Vec<&str> = known.iter().map(|t| t.name).collect();
                format!("objet « {name} » inconnu ; possibles : {}", all.join(", "))
            })?;
            let file = format!("models/objets/{}.glb", slug(thing.name));
            let path = safe_path(self.assets_root, &file, "glb")?;
            if !path.exists() {
                commands.push(Command::WriteFile {
                    path: path.display().to_string(),
                    contents: Some(model(thing)),
                });
            }
            let points: Vec<Vec3> = thing.triangles.iter().flatten().copied().collect();
            let count = u32::try_from(points.len()).map_err(|_| "modèle trop gros")? / 3;
            let faces: Vec<[u32; 3]> = (0..count).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect();
            let (shape, offset) = fit_shape(FitKind::Auto, &points, &faces, true, 32, 16)?;
            let mut collider = Collider3d::new(shape);
            collider.offset = offset;
            collider.weigh(thing.mass)?;
            let place = Transform3d {
                translation: start + Vec3::X * (i as f32 * spacing),
                rotation: Vec3::new(0.0, yaw, 0.0),
                ..Transform3d::IDENTITY
            };
            let json = |v: Result<Value, serde_json::Error>| v.map_err(|e| e.to_string());
            let mut components = se_ecs::SerializedComponents::new();
            for (name, value) in [
                ("Name", json!(thing.name)),
                ("Transform3d", json(serde_json::to_value(place))?),
                ("Model3d", json!({ "model": file })),
                (
                    "RealMaterial",
                    json(serde_json::to_value(RealMaterial {
                        material: thing.material.to_owned(),
                        finish: "raw".to_owned(),
                        wet: false,
                    }))?,
                ),
                ("Collider3d", json(serde_json::to_value(&collider))?),
                (
                    "RigidBody3d",
                    json(serde_json::to_value(RigidBody3d::new(BodyKind::Dynamic)))?,
                ),
            ] {
                components.insert(name.to_owned(), value);
            }
            commands.push(Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            });
        }
        let before: std::collections::BTreeSet<EntityId> =
            se_command::existing_ids(&mut self.engine.world)
                .into_iter()
                .collect();
        self.execute(
            client,
            "hand_objects",
            Command::Batch {
                label: format!("{} objets à saisir", names.len()),
                commands,
            },
        )?;
        let ids: Vec<u64> = se_command::existing_ids(&mut self.engine.world)
            .into_iter()
            .filter(|id| !before.contains(id))
            .map(|id| id.0)
            .collect();
        let made: Vec<Value> = names
            .iter()
            .zip(&ids)
            .map(|(name, id)| json!({ "id": id, "name": name }))
            .collect();
        let summary = format!("{} objets posés", made.len());
        Ok((
            vec![json_text(
                &json!({ "id": ids.first(), "objects": made, "next": "hand_take {id: personnage, item: objet}" }),
            )],
            summary,
        ))
    }
}
