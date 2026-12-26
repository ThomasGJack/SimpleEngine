//! Phase 116 : articulations et formes de collision par MCP.
//!
//! - `joint_create`, `joint_set`, `joint_list`, `joint_remove` : charnières, glissières,
//!   rotules, ressorts, cordes et soudures, en 3D comme en 2D.
//! - `mechanism_create` : porte, pont de corde, grue ou corde prêts à l'emploi
//!   (voir [`crate::mechanisms`]).
//! - `collider_fit` : forme de collision tirée du modèle 3D d'une entité.

use glam::Vec3;
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::Model3d;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, FitKind, JointEdit, Joints2d, Joints3d, RigidBody3d,
    fit_shape,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

const KINDS: [&str; 6] = ["hinge", "slider", "ball", "spring", "rope", "fixed"];

/// Points et morceaux d'une forme convexe, sans réglage.
const FIT_POINTS: u64 = 32;
const FIT_PARTS: u64 = 16;

fn joint_schema(required: &[&str]) -> Value {
    let point = |what: &str| {
        json!({
            "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3,
            "description": what
        })
    };
    object(
        json!({
            "id": { "type": "integer", "minimum": 1, "description": "Entité qui bouge et porte l'articulation" },
            "index": { "type": "integer", "minimum": 0, "description": "joint_set : rang de l'articulation (0 par défaut)" },
            "kind": { "type": "string", "enum": KINDS },
            "to": { "type": ["integer", "null"], "description": "Autre entité ; absent : le monde (un mur, le plafond)" },
            "at": point("Point d'attache dans le monde (m) ; le centre de l'entité par défaut"),
            "to_at": point("Point d'attache sur `to`, dans le monde ; le même point que `at` par défaut, ou le centre de `to` pour une corde et un ressort"),
            "axis": point("Axe dans le monde : [0, 1, 0] pour une porte, [1, 0, 0] pour un tiroir le long de X. Vertical par défaut en 3D, horizontal en 2D"),
            "limits": { "type": ["array", "null"], "items": { "type": "number" }, "minItems": 2, "maxItems": 2,
                "description": "Butées [min, max] : degrés (hinge), mètres (slider)" },
            "motor": { "type": ["object", "null"], "properties": {
                "speed": { "type": "number", "description": "°/s ou m/s ; sur une corde, treuil : négatif = enrouler" },
                "position": { "type": "number", "description": "Angle (°), déplacement ou longueur de câble (m) à rejoindre" },
                "max_force": { "type": "number", "exclusiveMinimum": 0, "description": "Couple (N·m) ou force (N) maximal ; sans lui, le moteur ne cale jamais" }
            }, "description": "`speed` seul : tourne sans fin. `position` seule : va s'y mettre et y reste. Remplace tout le moteur précédent" },
            "friction": { "type": "number", "minimum": 0, "description": "Frein d'une charnière (N·m) ou d'une glissière (N)" },
            "length": { "type": ["number", "null"], "exclusiveMinimum": 0, "description": "Longueur d'une corde ou d'un ressort au repos (m) ; la distance actuelle par défaut" },
            "stiffness": { "type": ["number", "null"], "exclusiveMinimum": 0, "description": "Raideur d'un ressort (N/m) ; 2 oscillations par seconde par défaut" },
            "damping": { "type": ["number", "null"], "minimum": 0, "description": "Amortissement d'un ressort (N·s/m)" },
            "break_force": { "type": ["number", "null"], "exclusiveMinimum": 0, "description": "Force (N) qui casse l'articulation ; envoie alors le message « joint_break » aux scripts" },
            "collide": { "type": "boolean", "description": "Les deux objets reliés se cognent (par défaut : oui pour une corde ou un ressort, non sinon)" }
        }),
        required,
    )
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1 });
    vec![
        ToolDef {
            name: "joint_create",
            description: "Relie une entité à une autre, ou au monde : `hinge` (charnière : porte, roue, levier), `slider` (glissière : tiroir, piston, ascenseur), `ball` (rotule), `spring` (ressort), `rope` (corde, câble, treuil), `fixed` (soudure, accrocher une charge). Tous les points et axes sont ceux du monde, là où les objets se trouvent maintenant. Exemple de porte : {\"id\": 12, \"kind\": \"hinge\", \"at\": [2, 1, 0], \"limits\": [0, 110]}. Un objet sans corps physique en reçoit un. Marche en 3D et en 2D (points [x, y]). Annulable.",
            schema: joint_schema(&["id", "kind"]),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "joint_set",
            description: "Règle une articulation existante, même en jeu : seuls les champs donnés changent, `null` en enlève un. Pour ouvrir une porte : {\"id\": 12, \"motor\": {\"position\": 90}} ; pour lever une charge : {\"id\": 7, \"motor\": {\"position\": 2, \"speed\": 1}} (câble de 2 m). Annulable.",
            schema: joint_schema(&["id"]),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "joint_list",
            description: "Articulations d'une entité, ou de toute la scène sans `id`, avec leurs réglages et leur état : angle (°), déplacement ou longueur (m), force transmise (N), écart (m, proche de zéro si l'articulation tient bien). L'état est `null` tant que le jeu n'a pas tourné (run ou step).",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "joint_remove",
            description: "Enlève une articulation (`index`), ou toutes celles que porte l'entité : décrocher une charge, casser un gond. Annulable.",
            schema: object(
                json!({ "id": id, "index": { "type": "integer", "minimum": 0 } }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "collider_fit",
            description: "Donne à une entité une forme de collision tirée de son modèle 3D (.glb). `auto` (défaut) : triangles exacts pour un décor, enveloppe convexe pour un objet plein, morceaux convexes pour un objet creux qui bouge (table, arche, anneau). Autres : box, sphere, capsule, cylinder, convex, compound, mesh. Les réglages du collider existant (densité, frottement, couche) sont gardés. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "shape": { "type": "string", "enum": FitKind::ALL.map(|(name, _)| name) },
                    "max_points": { "type": "integer", "minimum": 4, "maximum": 256,
                        "description": "Points d'un morceau convexe (32 par défaut)" },
                    "max_parts": { "type": "integer", "minimum": 1, "maximum": 64,
                        "description": "Morceaux d'un objet creux (16 par défaut)" }
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        crate::mechanisms::def(),
    ]
}

fn required_id(args: &Map<String, Value>) -> Result<EntityId, String> {
    args.get("id")
        .and_then(Value::as_u64)
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant (ID d'entité attendu)".to_owned())
}

fn index(args: &Map<String, Value>) -> Result<Option<usize>, String> {
    match args.get("index").filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .map(Some)
            .ok_or_else(|| format!("argument « index » : entier ≥ 0 attendu, reçu {v}")),
    }
}

/// Réglages d'articulation seuls, sans `id` ni `index`.
fn settings(args: &Map<String, Value>) -> Map<String, Value> {
    args.iter()
        .filter(|(k, _)| !["id", "index"].contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

impl ToolContext<'_> {
    /// Composants de physique, si le moteur a été ouvert sans.
    pub(crate) fn install_physics_components(&mut self) -> Result<(), String> {
        let registry = &mut self.engine.registry;
        if !registry.contains("Joints3d") {
            se_physics::register_physics3d_components(registry).map_err(|e| e.to_string())?;
        }
        if !registry.contains("Joints2d") {
            se_physics::register_physics_components(registry).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn apply_joint(
        &mut self,
        client: &str,
        tool: &str,
        id: EntityId,
        edit: JointEdit,
        label: String,
    ) -> Result<(), String> {
        let commands = edit
            .components
            .into_iter()
            .map(|(name, value)| Command::SetComponent {
                id,
                name: name.to_owned(),
                value,
            })
            .collect();
        self.execute(client, tool, Command::Batch { label, commands })?;
        Ok(())
    }

    fn joint_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_physics_components()?;
        let id = required_id(args)?;
        if args.get("kind").is_none_or(Value::is_null) {
            return Err(format!(
                "argument « kind » manquant ; possibles : {}",
                KINDS.join(", ")
            ));
        }
        let edit = se_physics::add_joint(&mut self.engine.world, id, &settings(args))?;
        let index = edit.index;
        let kind = args["kind"].as_str().unwrap_or_default();
        let added: Vec<&str> = edit.components.iter().skip(1).map(|(n, _)| *n).collect();
        let value = json!({ "id": id, "index": index, "added_components": added });
        let label = format!("articulation « {kind} » sur l'entité {id}");
        self.apply_joint(client, "joint_create", id, edit, label.clone())?;
        Ok((
            vec![json_text(&value)],
            format!("{label} (index {index}) ; run puis joint_list pour la voir travailler"),
        ))
    }

    fn joint_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_physics_components()?;
        let (id, index) = (required_id(args)?, index(args)?.unwrap_or(0));
        let settings = settings(args);
        if settings.is_empty() {
            return Err("rien à changer : donner motor, limits, friction, length…".to_owned());
        }
        let edit = se_physics::change_joint(&mut self.engine.world, id, index, &settings)?;
        let link = edit.components[0].1["links"][index].clone();
        let label = format!("articulation {index} de l'entité {id} réglée");
        self.apply_joint(client, "joint_set", id, edit, label.clone())?;
        let value = json!({ "id": id, "index": index, "joint": link });
        Ok((vec![json_text(&value)], label))
    }

    fn joint_remove(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_physics_components()?;
        let id = required_id(args)?;
        let edit = se_physics::remove_joint(&mut self.engine.world, id, index(args)?)?;
        let left = edit.count;
        let label = format!("articulation enlevée de l'entité {id}, il en reste {left}");
        self.apply_joint(client, "joint_remove", id, edit, label.clone())?;
        Ok((vec![json_text(&json!({ "id": id, "left": left }))], label))
    }

    fn joint_list(&mut self, args: &Map<String, Value>) -> Out {
        let world = &mut self.engine.world;
        let mut found: Vec<(EntityId, Value)> = Vec::new();
        for (id, joints) in world.query::<(&EntityId, &Joints3d)>().iter(world) {
            found.push((*id, json!(joints.links)));
        }
        for (id, joints) in world.query::<(&EntityId, &Joints2d)>().iter(world) {
            found.push((*id, json!(joints.links)));
        }
        found.sort_by_key(|(id, _)| *id);
        if args.get("id").is_some_and(|v| !v.is_null()) {
            let id = required_id(args)?;
            entity_by_id(world, id).map_err(|e| e.to_string())?;
            found.retain(|(i, _)| *i == id);
        }
        let mut joints = Vec::new();
        for (id, links) in found {
            let states = se_physics::joint_states(world, id)?;
            for (index, link) in links.as_array().into_iter().flatten().enumerate() {
                joints.push(json!({
                    "id": id, "index": index, "joint": link, "state": states.get(index),
                }));
            }
        }
        let summary = format!("{} articulation(s)", joints.len());
        Ok((vec![json_text(&json!({ "joints": joints }))], summary))
    }

    /// Forme de collision d'un modèle 3D (`.glb` des assets ou forme fournie) et son décalage.
    /// `limits` : points d'un morceau convexe, morceaux d'un objet creux.
    pub(crate) fn fitted(
        &self,
        model: &str,
        kind: FitKind,
        moves: bool,
        limits: (Option<u64>, Option<u64>),
    ) -> Result<(ColliderShape3d, Vec3), String> {
        let (vertices, triangles) = if model.starts_with('@') {
            builtin_triangles(model)?
        } else {
            let path = self.assets_root.join(model);
            let bytes =
                std::fs::read(&path).map_err(|e| format!("modèle « {model} » illisible : {e}"))?;
            model_triangles(&bytes).map_err(|e| format!("{model} : {e}"))?
        };
        fit_shape(
            kind,
            &vertices,
            &triangles,
            moves,
            usize::try_from(limits.0.unwrap_or(FIT_POINTS)).unwrap_or(usize::MAX),
            u32::try_from(limits.1.unwrap_or(FIT_PARTS).min(64)).unwrap_or(64),
        )
    }

    fn collider_fit(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_physics_components()?;
        let id = required_id(args)?;
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let name = args.get("shape").and_then(Value::as_str).unwrap_or("auto");
        let kind = FitKind::parse(name).ok_or_else(|| {
            let known = FitKind::ALL.map(|(n, _)| n).join(", ");
            format!("« shape » : « {name} » inconnu ; possibles : {known}")
        })?;
        let model = world
            .get::<Model3d>(entity)
            .map(|m| m.model.clone())
            .ok_or_else(|| {
                format!("l'entité {id} n'a pas de Model3d : décrire sa forme dans Collider3d")
            })?;
        let moves = world
            .get::<RigidBody3d>(entity)
            .is_some_and(|b| b.kind == BodyKind::Dynamic);
        let collider = world.get::<Collider3d>(entity).cloned();
        let number = |key: &str| args.get(key).and_then(Value::as_u64);
        let limits = (number("max_points"), number("max_parts"));
        let (shape, offset) = self.fitted(&model, kind, moves, limits)?;
        let (what, parts) = match &shape {
            ColliderShape3d::Box { .. } => ("box", 1),
            ColliderShape3d::Sphere { .. } => ("sphere", 1),
            ColliderShape3d::Capsule { .. } => ("capsule", 1),
            ColliderShape3d::Cylinder { .. } => ("cylinder", 1),
            ColliderShape3d::Convex { points } => ("convex", points.len()),
            ColliderShape3d::Mesh { triangles, .. } => ("mesh", triangles.len()),
            ColliderShape3d::Compound { parts } => ("compound", parts.len()),
        };
        let (low, high) = shape.bounds();
        let mut collider = collider.unwrap_or_else(|| Collider3d::new(shape.clone()));
        (collider.shape, collider.offset) = (shape, offset);
        self.execute(
            client,
            "collider_fit",
            Command::SetComponent {
                id,
                name: "Collider3d".into(),
                value: serde_json::to_value(&collider).map_err(|e| e.to_string())?,
            },
        )?;
        let unit = match what {
            "convex" => "points",
            "mesh" => "triangles",
            "compound" => "morceaux convexes",
            _ => "forme simple",
        };
        let value = json!({
            "id": id, "shape": what, "count": parts,
            "low": (low + offset).to_array(), "high": (high + offset).to_array(),
        });
        let summary = format!("« {model} » : forme « {what} », {parts} {unit}");
        Ok((vec![json_text(&value)], summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_joints(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "joint_create" => self.joint_create(client, args),
            "joint_set" => self.joint_set(client, args),
            "joint_list" => self.joint_list(args),
            "joint_remove" => self.joint_remove(client, args),
            "collider_fit" => self.collider_fit(client, args),
            "mechanism_create" => self.mechanism_create(client, args),
            _ => return None,
        })
    }
}

/// Sommets et triangles d'une forme fournie avec le moteur (« @cube »).
fn builtin_triangles(name: &str) -> Result<(Vec<Vec3>, Vec<[u32; 3]>), String> {
    let model = se_render::ModelData::builtin(name).ok_or_else(|| {
        let known = se_render::BUILTIN_MODELS.join(", ");
        format!("modèle « {name} » inconnu ; formes fournies : {known}")
    })?;
    let (mut vertices, mut triangles) = (Vec::new(), Vec::new());
    for mesh in &model.meshes {
        let base = u32::try_from(vertices.len()).map_err(|_| "modèle trop gros")?;
        vertices.extend(mesh.vertices.iter().map(|v| Vec3::from(v.position)));
        let faces = mesh.indices.as_chunks::<3>().0;
        triangles.extend(faces.iter().map(|t| t.map(|i| i + base)));
    }
    Ok((vertices, triangles))
}

/// Sommets et triangles d'un modèle, toutes parties réunies.
fn model_triangles(glb: &[u8]) -> Result<(Vec<Vec3>, Vec<[u32; 3]>), String> {
    let model = se_gen::read_glb(glb)?;
    let (mut vertices, mut triangles) = (Vec::new(), Vec::new());
    for part in &model.parts {
        let base = u32::try_from(vertices.len()).map_err(|_| "modèle trop gros")?;
        vertices.extend(part.mesh.positions.iter().copied().map(Vec3::from));
        triangles.extend(
            part.mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| [t[0] + base, t[1] + base, t[2] + base]),
        );
    }
    Ok((vertices, triangles))
}
