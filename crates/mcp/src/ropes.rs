//! Phase 205 : outils MCP des cordes, câbles, chaînes et ponts suspendus.
//!
//! Tension, usure et rupture viennent du calcul de `se_rope` ; un pont annonce le nombre de voitures
//! qui le casse, et casse à ce nombre dans le jeu.

use glam::{Quat, Vec3};
use se_command::{Command, EntityId, IdAllocator, assign_ids};
use se_ecs::entity::Entity;
use se_ecs::{Pulley, Rope, RopeKind, RopeState, SuspensionBridge, Transform3d, find_entity};
use se_physics::{BodyKind, Collider3d, RigidBody3d};
use se_rope::bridge::{Plan, capacity, plan};
use se_rope::{Bridges, Ropes};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::nav_levels::{box_entity, create, cube_if_missing, position_schema};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Cordes et ponts décrits au plus par `rope_state` sans `id`.
const MOST: usize = 100;
/// Mesures de tension rendues au plus le long d'une corde.
const ALONG: usize = 24;
/// Points au plus d'une corde posée sur un trajet, et leur écart (m).
const PATH: (usize, f32) = (600, 0.1);
/// Masse d'une voiture ordinaire (kg).
const CAR: f64 = 1500.0;

const ASPHALT: [f32; 4] = [0.13, 0.13, 0.14, 1.0];
const WOOD: [f32; 4] = [0.36, 0.21, 0.1, 1.0];
const PYLON: [f32; 4] = [0.42, 0.13, 0.09, 1.0];
const CONCRETE: [f32; 4] = [0.5, 0.49, 0.46, 1.0];

/// Réglages communs à `rope_create` et `rope_set`.
fn settings() -> Map<String, Value> {
    let positive =
        |what: &str| json!({ "type": "number", "exclusiveMinimum": 0, "description": what });
    let mut p = Map::new();
    p.insert(
        "kind".into(),
        json!({ "type": "string", "enum": RopeKind::ALL.map(RopeKind::name) }),
    );
    p.insert(
        "diameter".into(),
        positive("Diamètre (m) ; pour une chaîne, celui du fil des maillons"),
    );
    p.insert("length".into(), positive("Longueur sans effort (m)"));
    p.insert(
        "friction".into(),
        json!({ "type": "number", "minimum": 0, "maximum": 2 }),
    );
    p.insert(
        "winch".into(),
        json!({ "type": "number", "minimum": -50, "maximum": 50,
                "description": "Treuil (m/s) : négatif enroule, positif déroule, 0 arrête" }),
    );
    let least = |what: &str| json!({ "type": "number", "minimum": 0, "description": what });
    p.insert(
        "winch_min".into(),
        least("Longueur (m) où le treuil s'arrête en enroulant"),
    );
    p.insert(
        "winch_max".into(),
        least("Longueur (m) où il s'arrête en déroulant ; 0 : sans limite"),
    );
    p.insert("unbreakable".into(), json!({ "type": "boolean" }));
    p
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1 });
    let anchor =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let positive =
        |what: &str| json!({ "type": "number", "exclusiveMinimum": 0, "description": what });
    let mut create_args = settings();
    for (name, schema) in [
        ("name", json!({ "type": "string" })),
        ("from", position_schema()),
        ("from_id", id.clone()),
        ("from_anchor", anchor.clone()),
        ("to", position_schema()),
        ("to_id", id.clone()),
        ("to_anchor", anchor),
        (
            "via",
            json!({ "type": "array", "items": id, "maxItems": 32 }),
        ),
        (
            "path",
            json!({ "type": "array", "items": position_schema(), "maxItems": 200 }),
        ),
    ] {
        create_args.insert(name.into(), schema);
    }
    let mut set_args = settings();
    set_args.insert("id".into(), id.clone());
    set_args.insert("repair".into(), json!({ "type": "boolean" }));
    vec![
        ToolDef {
            name: "rope_create",
            description: "Attache deux choses avec une vraie corde : `kind` = twine (ficelle), rope (chanvre), polyester, steel_cable, chain, bungee (élastique) ou hose (tuyau). Chaque bout va à un objet (`from_id`, `to_id`) ou à un point fixe (`from`, `to` : [x, y, z]). Sans `to` ni `to_id`, l'autre bout pend librement. L'attache se place seule sur l'objet ; `from_anchor` et `to_anchor` la choisissent (repère de l'objet : 0,5 = le bord d'un cube @cube). Sans `length`, la corde est juste tendue. `via` : objets par où elle passe comme sur des poulies, dans l'ordre (axe Z de l'objet) ; plusieurs passages démultiplient l'effort. `path` : points de passage du premier bout au second, pour l'enrouler autour d'un poteau ou faire un nœud. `winch` : treuil. Masse, raideur et résistance viennent de fiches réelles ; la corde s'use sur les arêtes et casse à sa vraie charge. Lire la tension : rope_state. Annulable.",
            schema: object(Value::Object(create_args), &[]),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "rope_set",
            description: "Règle la corde `id` : genre, diamètre, longueur, frottement, treuil (`winch` en m/s : négatif lève la charge, 0 arrête ; `winch_min`, `winch_max`), `unbreakable`. `repair` : remet à neuf une corde usée ou cassée. Annulable.",
            schema: object(Value::Object(set_args), &["id"]),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "rope_state",
            description: "Mesure une corde ou un pont suspendu (`id`), ou les liste tous : tension aux deux bouts et le long (N), charge en kg, part de la rupture, usure, contacts, immobile ou non, et ce qui empêche de marcher. La physique doit tourner (run ou step). Lecture seule.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "bridge_create",
            description: "Crée un vrai pont suspendu entre `from` et `to` (dessus du tablier au pied des deux pylônes, de part et d'autre du vide) : câbles porteurs, suspentes, tablier et pylônes calculés pour la charge. `kind` : road (tablier pour voitures, `width` 7) ou footbridge (passerelle de planches, `width` 2). Il se creuse et se balance sous les pas, les voitures et le vent, et casse s'il est trop chargé. `load` : charge prévue (kg par mètre ; 400 kg/m² sur la route, 300 sur la passerelle) ; `sag` : flèche des câbles (un dixième de la portée) ; `cable` : diamètre imposé des câbles porteurs (m) ; `foot` : profondeur des pylônes sous le tablier (2 m). Renvoie les dimensions et le nombre de voitures qui le casse. Un seul undo enlève tout.",
            schema: object(
                json!({
                    "from": position_schema(),
                    "to": position_schema(),
                    "kind": { "type": "string", "enum": ["road", "footbridge"] },
                    "name": { "type": "string" },
                    "width": positive("Largeur du tablier (m)"),
                    "sag": positive("Flèche des câbles porteurs (m)"),
                    "cable": positive("Diamètre des câbles porteurs (m)"),
                    "load": positive("Charge prévue (kg par mètre de pont)"),
                    "foot": positive("Profondeur des pylônes sous le tablier (m)"),
                    "unbreakable": { "type": "boolean" }
                }),
                &["from", "to"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "bridge_load",
            description: "Répond à « combien de voitures avant qu'il casse ? » : calcule le pont suspendu `id` (le seul de la scène sans `id`) chargé de voitures de `mass` kg (1500), serrées à partir du milieu. Renvoie le nombre qui tient, celui qui le casse, la descente du tablier et la masse par voiture qui le casserait, plein. Ne change rien dans la scène.",
            schema: object(
                json!({ "id": id, "mass": positive("Masse d'une voiture (kg)") }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Argument lisible, ou l'explication.
fn arg<T: DeserializeOwned>(args: &Map<String, Value>, key: &str) -> Result<Option<T>, String> {
    args.get(key)
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("argument « {key} » : {e}")))
        .transpose()
}

/// Newtons en kilogrammes portés.
fn kilos(newtons: f32) -> f32 {
    (newtons / 9.81 * 10.0).round() / 10.0
}

/// Écrit les réglages communs dans une corde.
fn adjust(rope: &mut Rope, args: &Map<String, Value>) -> Result<(), String> {
    if let Some(kind) = arg::<RopeKind>(args, "kind")? {
        if kind != rope.kind && !args.contains_key("diameter") {
            rope.diameter = None;
        }
        rope.kind = kind;
    }
    rope.diameter = arg(args, "diameter")?.or(rope.diameter);
    rope.length = arg(args, "length")?.or(rope.length);
    rope.friction = arg(args, "friction")?.or(rope.friction);
    rope.winch = arg(args, "winch")?.unwrap_or(rope.winch);
    rope.winch_min = arg(args, "winch_min")?.unwrap_or(rope.winch_min);
    rope.winch_max = arg(args, "winch_max")?.unwrap_or(rope.winch_max);
    rope.unbreakable = arg(args, "unbreakable")?.unwrap_or(rope.unbreakable);
    if rope.winch_max > 0.0 && rope.winch_max < rope.winch_min {
        return Err(format!(
            "winch_max ({} m) est plus court que winch_min ({} m)",
            rope.winch_max, rope.winch_min
        ));
    }
    Ok(())
}

/// Bout d'une corde donné par l'IA.
struct End {
    id: Option<EntityId>,
    anchor: Vec3,
    place: Vec3,
}

/// Points d'un trajet, resserrés pour suivre ses angles.
fn follow(points: &[Vec3]) -> Vec<Vec3> {
    let total: f32 = points.windows(2).map(|w| w[0].distance(w[1])).sum();
    let step = PATH.1.max(total / PATH.0 as f32);
    let mut out = vec![points[0]];
    for w in points.windows(2) {
        let far = w[0].distance(w[1]);
        if far < 1e-4 {
            continue;
        }
        let pieces = (far / step).ceil().max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        out.extend((1..=pieces as usize).map(|i| w[0].lerp(w[1], i as f32 / pieces)));
    }
    out
}

impl ToolContext<'_> {
    pub(crate) fn call_ropes(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "rope_create" => self.rope_create(client, args),
            "rope_set" => self.rope_set(client, args),
            "rope_state" => self.rope_state(args),
            "bridge_create" => self.bridge_create(client, args),
            "bridge_load" => self.bridge_load(args),
            _ => return None,
        })
    }

    /// Entité `id`, qui doit porter `T`. L'erreur liste celles qui le portent.
    fn holder<T: se_ecs::component::Component>(
        &mut self,
        id: EntityId,
        what: &str,
    ) -> Result<Entity, String> {
        let world = &mut self.engine.world;
        if let Some(e) = find_entity(world, id).filter(|e| world.get::<T>(*e).is_some()) {
            return Ok(e);
        }
        let ids = self.holders::<T>();
        Err(if ids.is_empty() {
            format!("{} n'est pas {what}, et la scène n'en a pas", id.0)
        } else {
            let list: Vec<String> = ids.iter().take(30).map(|(i, _)| i.0.to_string()).collect();
            format!(
                "{} n'est pas {what} ; existants : {}",
                id.0,
                list.join(", ")
            )
        })
    }

    fn holders<T: se_ecs::component::Component>(&mut self) -> Vec<(EntityId, Entity)> {
        let world = &mut self.engine.world;
        let mut query = world.query_filtered::<(&EntityId, Entity), se_ecs::query::With<T>>();
        let mut list: Vec<_> = query.iter(world).map(|(i, e)| (*i, e)).collect();
        list.sort_unstable_by_key(|(i, _)| *i);
        list
    }

    fn end(
        &mut self,
        args: &Map<String, Value>,
        [point, object, anchor]: [&str; 3],
    ) -> Result<Option<End>, String> {
        let Some(id) = arg::<u64>(args, object)?.map(EntityId) else {
            return Ok(match args.get(point).filter(|v| !v.is_null()) {
                Some(_) => Some(End {
                    id: None,
                    anchor: Vec3::ZERO,
                    place: self.required_position(args, point)?,
                }),
                None => None,
            });
        };
        let entity = self.holder::<Transform3d>(id, "un objet 3D")?;
        let world = &self.engine.world;
        let t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        let anchor = arg::<Vec3>(args, anchor)?;
        Ok(Some(End {
            id: Some(id),
            anchor: anchor.unwrap_or(Vec3::NAN),
            place: t.position().as_vec3() + t.quat() * (anchor.unwrap_or_default() * t.scale),
        }))
    }

    /// Attache par défaut : le dessus d'une charge qu'on lève, sinon la face tournée vers l'autre
    /// bout.
    fn settle(&mut self, end: &mut End, toward: Vec3) {
        if !end.anchor.is_nan() {
            return;
        }
        end.anchor = Vec3::ZERO;
        let world = &mut self.engine.world;
        let Some(entity) = end.id.and_then(|id| find_entity(world, id)) else {
            return;
        };
        let (Some(t), Some(shape)) = (
            world.get::<Transform3d>(entity).copied(),
            world.get::<Collider3d>(entity),
        ) else {
            return;
        };
        let (low, high) = shape.shape.bounds();
        let (middle, half) = ((low + high) * 0.5, (high - low) * 0.5);
        let away = toward - end.place;
        let loose = world
            .get::<RigidBody3d>(entity)
            .is_some_and(|b| b.kind == BodyKind::Dynamic);
        let world_way = if loose && away.y > 0.5 * away.length() {
            Vec3::Y
        } else {
            away
        };
        let way = t.quat().inverse() * world_way / t.scale;
        let out = (half / way.abs().max(Vec3::splat(1e-9))).min_element();
        end.anchor = middle + way * out;
        end.place = t.position().as_vec3() + t.quat() * (end.anchor * t.scale);
    }

    fn rope_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_physics_components()?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let from = self.end(args, ["from", "from_id", "from_anchor"])?;
        let to = self.end(args, ["to", "to_id", "to_anchor"])?;
        let Some(mut from) = from else {
            return Err(
                "premier bout manquant : `from_id` (un objet) ou `from` ([x, y, z])".into(),
            );
        };
        if from.id.is_some() && to.as_ref().is_some_and(|t| t.id == from.id) {
            return Err("les deux bouts sont sur le même objet".into());
        }
        let mut rope = Rope {
            from: from.id,
            ..Rope::default()
        };
        adjust(&mut rope, args)?;
        let path: Vec<Vec3> = arg(args, "path")?.unwrap_or_default();
        let via: Vec<EntityId> = arg::<Vec<u64>>(args, "via")?
            .unwrap_or_default()
            .into_iter()
            .map(EntityId)
            .collect();
        if !via.is_empty() && !path.is_empty() {
            return Err("`via` (poulies) ou `path` (points de passage), pas les deux".into());
        }
        let mut commands = Vec::new();
        let mut wheels = Vec::new();
        for id in &via {
            let entity = self.holder::<Transform3d>(*id, "un objet 3D")?;
            let world = &self.engine.world;
            let t = world
                .get::<Transform3d>(entity)
                .copied()
                .unwrap_or_default();
            wheels.push(t.position().as_vec3());
            if world.get::<Pulley>(entity).is_some() {
                continue;
            }
            // Un objet quelconque devient une poulie de sa taille.
            let radius = world.get::<Collider3d>(entity).map_or(0.15, |c| {
                let half = c.shape.half_size() * t.scale;
                half.x.min(half.y).clamp(0.02, 5.0)
            });
            commands.push(Command::SetComponent {
                id: *id,
                name: "Pulley".into(),
                value: json!({ "radius": radius }),
            });
        }
        rope.via = via;
        let first = |other: Vec3| path.first().or(wheels.first()).copied().unwrap_or(other);
        let last = |other: Vec3| path.last().or(wheels.last()).copied().unwrap_or(other);
        let far = to.as_ref().map_or(from.place - Vec3::Y, |t| t.place);
        self.settle(&mut from, first(far));
        rope.from_anchor = from.anchor;
        let end = match to {
            Some(mut to) => {
                self.settle(&mut to, last(from.place));
                rope.to = to.id;
                rope.to_anchor = match to.id {
                    Some(_) => to.anchor,
                    None => to.place - from.place,
                };
                to.place
            }
            None => {
                let length = *rope.length.get_or_insert(3.0);
                let start = last(from.place);
                let used: f32 = std::iter::once(from.place)
                    .chain(path.iter().copied())
                    .collect::<Vec<_>>()
                    .windows(2)
                    .map(|w| w[0].distance(w[1]))
                    .sum();
                let hang = if path.is_empty() {
                    length
                } else {
                    (length - used).max(0.2)
                };
                rope.to_free = true;
                let end = start - Vec3::Y * hang;
                rope.to_anchor = end - from.place;
                end
            }
        };
        let base = from.place;
        let mut components = se_ecs::SerializedComponents::new();
        if !path.is_empty() {
            let mut all = vec![from.place];
            all.extend(&path);
            all.push(end);
            let points = follow(&all);
            let mut rests: Vec<f32> = points.windows(2).map(|w| w[0].distance(w[1])).collect();
            let total: f32 = rests.iter().sum();
            let length = *rope.length.get_or_insert(total);
            if !(0.98..1.5).contains(&(length / total)) {
                return Err(format!(
                    "`length` = {length} m, mais le trajet demandé mesure {total:.2} m"
                ));
            }
            rests.iter_mut().for_each(|r| *r *= length / total);
            let state = RopeState {
                wholes: vec![1.0; rests.len()],
                points: points.iter().map(|p| *p - base).collect(),
                rests,
                ..RopeState::default()
            };
            components.insert(
                "RopeState".into(),
                serde_json::to_value(state).map_err(|e| e.to_string())?,
            );
        }
        let name: Option<String> = arg(args, "name")?;
        let label = rope.kind.label();
        components.insert("Name".into(), json!(name.as_deref().unwrap_or(label)));
        components.insert("Transform3d".into(), json!({ "translation": base }));
        components.insert(
            "Rope".into(),
            serde_json::to_value(&rope).map_err(|e| e.to_string())?,
        );
        let library =
            se_command::MatterLibrary::of(&self.engine.world).map_err(|e| e.to_string())?;
        let law = se_rope::law_of(&rope, &library)?;
        let id = self.next_id();
        commands.push(Command::CreateEntity {
            id: Some(id),
            components,
            scene_order: None,
        });
        self.execute(
            client,
            "rope_create",
            Command::Batch {
                label: label.to_owned(),
                commands,
            },
        )?;
        let straight = base.distance(end);
        let value = json!({
            "id": id,
            "kind": rope.kind,
            "diameter_m": rope.diameter.unwrap_or(rope.kind.usual()),
            "length_m": rope.length.unwrap_or(straight),
            "holds_kg": kilos(law.strength as f32),
            "from": base,
            "to": end,
            "how": {
                "lever": "rope_set {id, winch: -0.5} puis winch: 0",
                "mesurer": "rope_state {id} une fois la physique lancée (run ou step)",
            },
        });
        Ok((
            vec![json_text(&value)],
            format!("{label} : tient {} kg", kilos(law.strength as f32)),
        ))
    }

    /// Identifiant de la prochaine entité, réservé.
    fn next_id(&mut self) -> EntityId {
        let world = &mut self.engine.world;
        let mut alloc = world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        let id = alloc.allocate();
        world.insert_resource(alloc);
        id
    }

    fn rope_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id =
            EntityId(arg(args, "id")?.ok_or("argument « id » manquant (rope_state les liste)")?);
        let entity = self.holder::<Rope>(id, "une corde")?;
        let world = &self.engine.world;
        let mut rope = world.get::<Rope>(entity).cloned().unwrap_or_default();
        adjust(&mut rope, args)?;
        let mut commands = Vec::new();
        if arg::<bool>(args, "repair")?.unwrap_or(false) && world.get::<RopeState>(entity).is_some()
        {
            commands.push(Command::RemoveComponent {
                id,
                name: "RopeState".into(),
            });
        }
        let value = serde_json::to_value(&rope).map_err(|e| e.to_string())?;
        commands.push(Command::SetComponent {
            id,
            name: "Rope".into(),
            value: value.clone(),
        });
        self.execute(
            client,
            "rope_set",
            Command::Batch {
                label: "régler une corde".into(),
                commands,
            },
        )?;
        Ok((
            vec![json_text(&json!({ "id": id, "rope": value }))],
            format!("{} {} réglé", rope.kind.label(), id.0),
        ))
    }

    /// Mesures d'une corde ou d'un pont ; `full` : avec la tension point par point.
    fn measured(&self, id: EntityId, entity: Entity, full: bool) -> Value {
        let world = &self.engine.world;
        let name = world.get::<se_ecs::Name>(entity).map(|n| n.0.clone());
        let mut value = json!({ "id": id, "name": name });
        if world.get::<SuspensionBridge>(entity).is_some() {
            value["kind"] = json!("suspension_bridge");
            let Some(bridges) = world.get_resource::<Bridges>() else {
                return value;
            };
            if let Some((_, text)) = bridges.problems().find(|(e, _)| *e == entity) {
                value["problem"] = json!(text);
            }
            if let Some(r) = bridges.report(entity) {
                value["carried_kg"] = json!(r.carried_kg.round());
                value["strain_percent"] = json!((r.strain * 100.0).round());
                value["dip_m"] = json!((r.dip * 1000.0).round() / 1000.0);
                value["broken_cables"] = json!(r.broken);
                value["fallen"] = json!(r.fallen);
                value["asleep"] = json!(r.asleep);
                if full {
                    value["plan"] = plan_value(&r.plan);
                }
            }
            return value;
        }
        if let Some(rope) = world.get::<Rope>(entity) {
            value["kind"] = json!(rope.kind);
            value["winch"] = json!(rope.winch);
        }
        let Some(ropes) = world.get_resource::<Ropes>() else {
            return value;
        };
        if let Some((_, text)) = ropes.problems().find(|(e, _)| *e == entity) {
            value["problem"] = json!(text);
        }
        if let Some(r) = ropes.report(entity) {
            value["length_m"] = json!(r.length);
            value["ends_newtons"] = json!(r.ends_newtons.map(f32::round));
            value["pulls_kg"] = json!(kilos(r.most_newtons));
            value["strain_percent"] =
                json!((100.0 * r.most_newtons / r.breaks_at_newtons.max(1.0)).round());
            value["whole_percent"] = json!((100.0 * r.whole).round());
            value["broken"] = json!(r.whole <= 0.0);
            value["asleep"] = json!(r.asleep);
            if full {
                value["holds_kg"] = json!(kilos(r.breaks_at_newtons));
                value["touching"] = json!(r.touching);
                value["crossing"] = json!(r.crossing);
                let every = r.along.len().div_ceil(ALONG).max(1);
                let along: Vec<Value> = r
                    .along
                    .iter()
                    .step_by(every)
                    .map(|(at, n)| json!({ "at": at, "newtons": n.round() }))
                    .collect();
                value["along"] = json!(along);
            }
        } else if value.get("problem").is_none() {
            value["problem"] = json!("pas encore calculée : lancer la physique (run ou step)");
        }
        value
    }

    fn rope_state(&mut self, args: &Map<String, Value>) -> Out {
        if let Some(id) = arg::<u64>(args, "id")?.map(EntityId) {
            let world = &mut self.engine.world;
            let bridge =
                find_entity(world, id).filter(|e| world.get::<SuspensionBridge>(*e).is_some());
            let entity = match bridge {
                Some(e) => e,
                None => self.holder::<Rope>(id, "une corde ni un pont suspendu")?,
            };
            let value = self.measured(id, entity, true);
            return Ok((vec![json_text(&value)], format!("corde {}", id.0)));
        }
        let (ropes, bridges) = (self.holders::<Rope>(), self.holders::<SuspensionBridge>());
        let list: Vec<Value> = bridges
            .iter()
            .chain(&ropes)
            .take(MOST)
            .map(|(id, e)| self.measured(*id, *e, false))
            .collect();
        let value = json!({
            "ropes": ropes.len(), "bridges": bridges.len(), "listed": list.len(), "list": list,
        });
        let text = format!("{} corde(s), {} pont(s)", ropes.len(), bridges.len());
        Ok((vec![json_text(&value)], text))
    }

    fn bridge_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_physics_components()?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let (from, to) = (
            self.required_position(args, "from")?,
            self.required_position(args, "to")?,
        );
        let way = (to - from).with_y(0.0);
        let span = way.length();
        if span < 4.0 {
            return Err(format!(
                "portée de {span:.1} m : il faut au moins 4 m entre les pylônes"
            ));
        }
        if (to.y - from.y).abs() > 0.1 * span {
            return Err(format!(
                "les deux rives sont à {:.1} m et {:.1} m de haut : un pont suspendu est de niveau ; \
                 choisir deux points à la même hauteur",
                from.y, to.y
            ));
        }
        let planks = arg::<String>(args, "kind")?.is_some_and(|k| k == "footbridge");
        let mut bridge = SuspensionBridge {
            span,
            width: arg(args, "width")?.unwrap_or(if planks { 2.0 } else { 7.0 }),
            sag: arg(args, "sag")?,
            cable: arg(args, "cable")?,
            load: arg(args, "load")?,
            planks,
            unbreakable: arg(args, "unbreakable")?.unwrap_or(false),
            ..SuspensionBridge::default()
        };
        let p = plan(&bridge)?;
        let load = capacity_value(&bridge, CAR)?;
        if !bridge.unbreakable && load["strain_empty_percent"].as_f64() >= Some(95.0) {
            let auto = plan(&SuspensionBridge {
                cable: None,
                ..bridge.clone()
            })?;
            return Err(format!(
                "des câbles de {:.0} mm casseraient sous le seul poids du pont ; {:.0} mm suffisent \
                 pour la charge prévue : ne pas donner `cable`, ou en choisir un plus gros",
                p.cable * 1000.0,
                auto.cable * 1000.0
            ));
        }
        let foot = arg::<f32>(args, "foot")?.unwrap_or(2.0).clamp(0.0, 300.0);
        let yaw = (-way.z).atan2(way.x);
        let turn = Quat::from_rotation_y(yaw);
        // De niveau avec la rive la plus haute ; le tablier est centré sur sa place.
        let thick = p.thickness as f32;
        let middle = ((from + to) * 0.5).with_y(from.y.max(to.y) - 0.5 * thick);
        let at = |x: f32, y: f32, z: f32| middle + turn * Vec3::new(x, y, z);
        let solid = |name: &str, center: Vec3, size: Vec3, tint: [f32; 4]| {
            let mut c = box_entity(name, center, yaw.to_degrees(), size, tint);
            c.insert(
                "Collider3d".into(),
                json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }),
            );
            c
        };
        let mut commands: Vec<Command> = cube_if_missing(self.assets_root).into_iter().collect();
        let width = p.width as f32;
        let size = Vec3::new(p.bay as f32 - 0.01, thick, width);
        let density = p.deck_mass as f32 * p.bay as f32 / (size.x * size.y * size.z);
        for i in 0..p.bays {
            let x = (i as f32 + 0.5) * p.bay as f32 - 0.5 * span;
            let tint = if planks { WOOD } else { ASPHALT };
            let mut c = solid(&format!("tablier {}", i + 1), at(x, 0.0, 0.0), size, tint);
            c.insert("RigidBody3d".into(), json!({ "kind": "kinematic" }));
            if let Some(Value::Object(collider)) = c.get_mut("Collider3d") {
                collider.insert("density".into(), json!(density));
            }
            let id = self.next_id();
            bridge.panels.push(id);
            commands.push(Command::CreateEntity {
                id: Some(id),
                components: c,
                scene_order: None,
            });
        }
        let tower = p.tower as f32;
        let leg = (span / 60.0).clamp(if planks { 0.2 } else { 0.5 }, 5.0);
        let aside = 0.5 * (width + leg) + 0.05;
        let steel = if planks { WOOD } else { PYLON };
        for x in [-0.5 * span, 0.5 * span] {
            let out = x + x.signum() * 0.5 * leg;
            for z in [-aside, aside] {
                let tall = tower + foot;
                let center = at(out, 0.5 * (tower - foot), z);
                commands.push(create(solid(
                    "pylône",
                    center,
                    Vec3::new(leg, tall, leg),
                    steel,
                )));
            }
            let beam = Vec3::new(leg, 0.6 * leg, 2.0 * aside - leg);
            let center = at(out, tower - 0.3 * leg - 0.02, 0.0);
            commands.push(create(solid("traverse", center, beam, steel)));
            // Retenue : le câble redescend derrière le pylône jusqu'à son ancrage.
            let back = 2.5 * tower;
            for z in [-0.5 * width, 0.5 * width] {
                let end = at(x + x.signum() * back, 0.0, z);
                let block = Vec3::new(3.0 * leg, 2.0 * leg, 2.0 * leg);
                let sunk = end - Vec3::Y * 0.6 * leg;
                commands.push(create(solid("ancrage", sunk, block, CONCRETE)));
                let top = at(x, tower, z);
                let mut c = se_ecs::SerializedComponents::new();
                c.insert("Name".into(), json!("câble de retenue"));
                c.insert("Transform3d".into(), json!({ "translation": top }));
                c.insert(
                    "Rope".into(),
                    json!({
                        "kind": "steel_cable", "diameter": p.cable as f32,
                        "to_anchor": end - top, "unbreakable": true,
                    }),
                );
                commands.push(create(c));
            }
        }
        let name: Option<String> = arg(args, "name")?;
        let mut c = se_ecs::SerializedComponents::new();
        c.insert(
            "Name".into(),
            json!(name.as_deref().unwrap_or("pont suspendu")),
        );
        c.insert(
            "Transform3d".into(),
            json!({ "translation": middle, "rotation": [0.0, yaw.to_degrees(), 0.0] }),
        );
        c.insert(
            "SuspensionBridge".into(),
            serde_json::to_value(&bridge).map_err(|e| e.to_string())?,
        );
        let id = self.next_id();
        commands.push(Command::CreateEntity {
            id: Some(id),
            components: c,
            scene_order: None,
        });
        self.execute(
            client,
            "bridge_create",
            Command::Batch {
                label: "pont suspendu".into(),
                commands,
            },
        )?;
        let value = json!({
            "id": id,
            "panels": bridge.panels,
            "plan": plan_value(&p),
            "cars_of_1500_kg": load,
            "how": {
                "marcher ou rouler dessus": "tout de suite, dès que la physique tourne (run)",
                "combien de voitures ?": "bridge_load {id, mass}",
                "mesurer": "rope_state {id}",
            },
        });
        let text = format!("pont suspendu de {span:.0} m : {}", verdict(&load));
        Ok((vec![json_text(&value)], text))
    }

    fn bridge_load(&mut self, args: &Map<String, Value>) -> Out {
        let mass = arg::<f64>(args, "mass")?.unwrap_or(CAR);
        let id = match arg::<u64>(args, "id")? {
            Some(id) => EntityId(id),
            None => match self.holders::<SuspensionBridge>().as_slice() {
                [(id, _)] => *id,
                [] => {
                    return Err(
                        "aucun pont suspendu dans la scène : bridge_create en crée un".into(),
                    );
                }
                many => {
                    let ids: Vec<String> = many.iter().map(|(i, _)| i.0.to_string()).collect();
                    return Err(format!("préciser `id` ; ponts : {}", ids.join(", ")));
                }
            },
        };
        let entity = self.holder::<SuspensionBridge>(id, "un pont suspendu")?;
        let bridge =
            (self.engine.world.get::<SuspensionBridge>(entity).cloned()).unwrap_or_default();
        let mut value = capacity_value(&bridge, mass)?;
        value["id"] = json!(id);
        value["mass_kg"] = json!(mass);
        value["answer"] = json!(verdict(&value));
        let text = verdict(&value);
        Ok((vec![json_text(&value)], text))
    }
}

fn plan_value(p: &Plan) -> Value {
    let round = |x: f64, by: f64| (x * by).round() / by;
    json!({
        "span_m": round(p.span, 100.0),
        "width_m": round(p.width, 100.0),
        "sag_m": round(p.sag, 100.0),
        "tower_m": round(p.tower, 100.0),
        "bays": p.bays,
        "cable_mm": round(p.cable * 1000.0, 1.0),
        "hanger_mm": round(p.hanger * 1000.0, 1.0),
        "deck_kg_per_m": round(p.deck_mass, 1.0),
        "load_kg_per_m": round(p.load, 1.0),
        "cable_pull_t": round(p.tension / 9810.0, 10.0),
        "cable_breaks_at_t": round(p.strength / 9810.0, 10.0),
    })
}

fn capacity_value(bridge: &SuspensionBridge, mass: f64) -> Result<Value, String> {
    let c = capacity(bridge, mass)?;
    let percent = |x: f64| (x * 100.0).round();
    Ok(json!({
        "room_for": c.room,
        "breaks_at": c.breaks_at,
        "holds": c.breaks_at.map_or(c.room, |n| n.saturating_sub(1)),
        "strain_empty_percent": percent(c.strain[0]),
        "strain_loaded_percent": percent(c.strain[1]),
        "dip_m": (c.dip * 100.0).round() / 100.0,
        "heaviest_car_kg_when_full": c.heaviest.round(),
    }))
}

/// Réponse en clair à « combien de voitures avant qu'il casse ? ».
fn verdict(load: &Value) -> String {
    match load["breaks_at"].as_u64() {
        Some(n) => format!("tient {} voiture(s), casse à {n}", n.saturating_sub(1)),
        None => format!(
            "tient plein de voitures ({} serrées, {} % de la rupture)",
            load["room_for"], load["strain_loaded_percent"]
        ),
    }
}
