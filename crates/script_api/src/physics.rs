//! `physics.*` : rayons, recherche autour d'un point, vitesses, poussées, articulations,
//! gravité. Deux
//! nombres = physique 2D, trois nombres = physique 3D.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Vec2, Vec3};
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_physics::{
    Collider, Collider3d, JointEdit, Physics, Physics3d, Physics3dConfig, PhysicsConfig, RigidBody,
    RigidBody3d,
};
use se_script::api;
use serde_json::{Value, json};

use crate::{Args, Functions, Point, find, set_component};

const POINT: &str = "Vec2 | Vec3";
/// Portée d'un rayon sans distance donnée, en mètres.
const DEFAULT_REACH: f32 = 1000.0;

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "physics",
            "raycast",
            &[
                ("origin", POINT),
                ("direction", POINT),
                ("distance", "number?"),
                ("ignore", "EntityId?"),
            ],
            "RayHit?",
            "Premier objet touché en partant d'un point dans une direction, ou nil. Deux nombres : monde 2D, trois : monde 3D. ignore = entité à ne pas voir (souvent self).",
            "local depart = entity.get(self, \"Transform3d\").translation\nlocal touche = physics.raycast(depart, { 0, 0, -1 }, 20, self)\nif touche then\n    log.info(\"obstacle à\", touche.distance, \"m\")\nend",
        ),
        raycast,
    ),
    (
        api(
            "physics",
            "overlap",
            &[
                ("center", POINT),
                ("radius", "number"),
                ("ignore", "EntityId?"),
            ],
            "{EntityId}",
            "Entités (avec collider) qui touchent un cercle ou une sphère, triées.",
            "for _, cible in physics.overlap({ 0, 1, 0 }, 5, self) do\n    log.info(\"dans l'explosion :\", cible)\nend",
        ),
        overlap,
    ),
    (
        api(
            "physics",
            "velocity",
            &[("id", "EntityId")],
            "Vec2 | Vec3",
            "Vitesse d'un corps, en mètres par seconde.",
            "local v = physics.velocity(self)\nlog.info(\"chute\", v[2])",
        ),
        velocity,
    ),
    (
        api(
            "physics",
            "set_velocity",
            &[("id", "EntityId"), ("velocity", POINT)],
            "",
            "Change la vitesse d'un corps (m/s).",
            "physics.set_velocity(self, { 3, 0, 0 })",
        ),
        set_velocity,
    ),
    (
        api(
            "physics",
            "push",
            &[("id", "EntityId"), ("velocity", POINT)],
            "",
            "Ajoute une vitesse à un corps (m/s), quelle que soit sa masse : saut, recul. Pour pousser sans arrêt depuis on_tick, multiplier par dt.",
            "physics.push(self, { 0, 5, 0 })",
        ),
        push,
    ),
    (
        api(
            "physics",
            "impulse",
            &[("id", "EntityId"), ("impulse", POINT)],
            "",
            "Donne un choc à un corps (en N·s) : plus il est lourd, moins il bouge.",
            "function on_start(self: EntityId)\n    timer.after(0.1, \"frapper\")\nend\nfunction frapper(self: EntityId)\n    physics.impulse(self, { 0, 0, -20 })\nend",
        ),
        impulse,
    ),
    (
        api(
            "physics",
            "mass",
            &[("id", "EntityId")],
            "number?",
            "Masse d'un corps en kg ; nil s'il est immobile ou pas encore simulé (il l'est dès le tick suivant).",
            "log.info(\"masse\", physics.mass(self), \"kg\")",
        ),
        mass,
    ),
    (
        api(
            "physics",
            "join",
            &[("id", "EntityId"), ("joint", "Joint")],
            "number",
            "Relie un objet à un autre, ou au monde, et rend le rang de l'articulation (1 pour la première).",
            "local place = entity.get(self, \"Transform3d\").translation\nphysics.join(self, {\n    kind = \"hinge\",\n    at = { place[1] - 0.5, place[2], place[3] },\n    axis = { 0, 1, 0 },\n    limits = { 0, 110 },\n})",
        ),
        join,
    ),
    (
        api(
            "physics",
            "motor",
            &[
                ("id", "EntityId"),
                ("motor", "JointMotor?"),
                ("index", "number?"),
            ],
            "",
            "Commande une articulation : ouvrir une porte, lever une charge ; nil coupe le moteur.",
            "physics.join(self, { kind = \"hinge\", axis = { 0, 1, 0 } })\nphysics.motor(self, { position = 90, speed = 45 }) -- s'ouvre à 90° en deux secondes",
        ),
        motor,
    ),
    (
        api(
            "physics",
            "joints",
            &[("id", "EntityId")],
            "{JointState}",
            "Angle, longueur et force de chaque articulation de l'objet ; vide avant le premier tick.",
            "for _, lien in physics.joints(self) do\n    log.info(lien.kind, lien.position, lien.force, \"N\")\nend",
        ),
        joints,
    ),
    (
        api(
            "physics",
            "unjoin",
            &[("id", "EntityId"), ("index", "number?")],
            "",
            "Détache un objet : une articulation, ou toutes sans index.",
            "physics.join(self, { kind = \"rope\", at = { 0, 1, 0 }, to_at = { 0, 3, 0 } })\nphysics.unjoin(self) -- lâche la corde",
        ),
        unjoin,
    ),
    (
        api(
            "physics",
            "gravity",
            &[("flat", "boolean?")],
            "Vec2 | Vec3",
            "Gravité du monde 3D, ou du monde 2D avec true (m/s²).",
            "log.info(\"gravité\", physics.gravity()[2])",
        ),
        gravity,
    ),
    (
        api(
            "physics",
            "set_gravity",
            &[("gravity", POINT)],
            "",
            "Change la gravité : deux nombres pour le monde 2D, trois pour le monde 3D.",
            "physics.set_gravity({ 0, -1.62, 0 }) -- comme sur la Lune",
        ),
        set_gravity,
    ),
];

fn id_of(world: &World, entity: Entity) -> Option<EntityId> {
    world.get::<EntityId>(entity).copied()
}

fn missing_physics(dimensions: &str) -> String {
    format!("la physique {dimensions} n'est pas active dans ce monde")
}

/// Point 3D donné par le script, sans l'arrondi de la simple précision (phase 113).
fn exact_point(a: &Args<'_>, name: &str, rounded: Vec3) -> DVec3 {
    let given = a
        .value(name)
        .and_then(|v| serde_json::from_value::<DVec3>(v.clone()).ok());
    given.unwrap_or_else(|| rounded.as_dvec3())
}

fn raycast(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let distance = a.number("distance").unwrap_or(DEFAULT_REACH);
    if !(distance.is_finite() && distance > 0.0) {
        return Err(format!("distance = {distance} (doit être > 0)"));
    }
    let ignore = match a.opt_id("ignore")? {
        Some(id) => Some(find(world, id)?),
        None => None,
    };
    let zero = || "direction nulle : donner un vecteur comme { 0, 0, -1 }".to_owned();
    let (entity, distance, point, normal) = match (a.point("origin")?, a.point("direction")?) {
        (Point::Space(origin), Point::Space(direction)) => {
            use se_physics::rapier3d::prelude as rp;
            let direction = direction.try_normalize().ok_or_else(zero)?;
            let Some(physics) = world.get_resource::<Physics3d>() else {
                return Err(missing_physics("3D"));
            };
            let seen = |_: rp::ColliderHandle, c: &rp::Collider| {
                ignore.is_none_or(|e| entity_from(c.user_data) != e)
            };
            let origin = exact_point(a, "origin", origin);
            let direction = direction.as_dvec3();
            let ray = rp::Ray::new(origin.to_array().into(), direction.to_array().into());
            let filter = rp::QueryFilter::default()
                .exclude_sensors()
                .predicate(&seen);
            let Some((handle, hit)) =
                physics
                    .rapier()
                    .cast_ray_and_get_normal(&ray, f64::from(distance), true, filter)
            else {
                return Ok(Value::Null);
            };
            let point = origin + direction * hit.time_of_impact;
            let normal = Vec3::new(
                hit.normal.x as f32,
                hit.normal.y as f32,
                hit.normal.z as f32,
            );
            (
                physics.entity_of_collider(handle),
                hit.time_of_impact as f32,
                json!(point),
                json!(normal),
            )
        }
        (Point::Plane(origin), Point::Plane(direction)) => {
            use se_physics::rapier2d::prelude as rp;
            let direction = direction.try_normalize().ok_or_else(zero)?;
            let Some(physics) = world.get_resource::<Physics>() else {
                return Err(missing_physics("2D"));
            };
            let seen = |_: rp::ColliderHandle, c: &rp::Collider| {
                ignore.is_none_or(|e| entity_from(c.user_data) != e)
            };
            let ray = rp::Ray::new(
                rp::Vector::new(origin.x, origin.y),
                rp::Vector::new(direction.x, direction.y),
            );
            let filter = rp::QueryFilter::default()
                .exclude_sensors()
                .predicate(&seen);
            let Some((handle, hit)) = physics
                .rapier()
                .cast_ray_and_get_normal(&ray, distance, true, filter)
            else {
                return Ok(Value::Null);
            };
            let point = origin + direction * hit.time_of_impact;
            let entity = physics
                .rapier()
                .colliders
                .get(handle)
                .map(|c| entity_from(c.user_data));
            (
                entity,
                hit.time_of_impact,
                json!(point),
                json!(Vec2::new(hit.normal.x, hit.normal.y)),
            )
        }
        _ => {
            return Err(
                "origin et direction doivent avoir le même nombre de valeurs (2 ou 3)".to_owned(),
            );
        }
    };
    let Some(id) = entity.and_then(|e| id_of(world, e)) else {
        return Ok(Value::Null);
    };
    Ok(json!({ "entity": id, "distance": distance, "point": point, "normal": normal }))
}

#[allow(clippy::cast_possible_truncation)]
fn entity_from(user_data: u128) -> Entity {
    Entity::from_bits(user_data as u64)
}

fn overlap(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let radius = a.number("radius").unwrap_or_default();
    if !(radius.is_finite() && radius > 0.0) {
        return Err(format!("radius = {radius} (doit être > 0)"));
    }
    let ignore = a.opt_id("ignore")?;
    let entities: Vec<Entity> = match a.point("center")? {
        Point::Space(p) => {
            use se_physics::rapier3d::prelude as rp;
            let physics = world
                .get_resource::<Physics3d>()
                .ok_or_else(|| missing_physics("3D"))?;
            let ball = rp::Ball::new(radius.into());
            let center = exact_point(a, "center", p);
            physics
                .rapier()
                .intersect_shape(
                    rp::Pose::from_translation(center.to_array().into()),
                    &ball,
                    rp::QueryFilter::default(),
                )
                .map(|(_, c)| entity_from(c.user_data))
                .collect()
        }
        Point::Plane(p) => {
            use se_physics::rapier2d::prelude as rp;
            let physics = world
                .get_resource::<Physics>()
                .ok_or_else(|| missing_physics("2D"))?;
            let ball = rp::Ball::new(radius);
            physics
                .rapier()
                .intersect_shape(
                    rp::Pose::from_translation(rp::Vector::new(p.x, p.y)),
                    &ball,
                    rp::QueryFilter::default(),
                )
                .map(|(_, c)| entity_from(c.user_data))
                .collect()
        }
    };
    let mut ids: Vec<EntityId> = entities
        .into_iter()
        .filter_map(|e| id_of(world, e))
        .filter(|id| Some(*id) != ignore)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    Ok(json!(ids))
}

enum Body {
    Plane(RigidBody),
    Space(RigidBody3d),
}

fn body(world: &mut World, id: EntityId) -> Result<(Entity, Body), String> {
    let e = find(world, id)?;
    if let Some(b) = world.get::<RigidBody3d>(e) {
        return Ok((e, Body::Space(*b)));
    }
    if let Some(b) = world.get::<RigidBody>(e) {
        return Ok((e, Body::Plane(*b)));
    }
    let hint = if world.get::<Collider>(e).is_some() {
        "RigidBody"
    } else {
        "RigidBody3d"
    };
    let collider = if world.get::<Collider3d>(e).is_some() || hint == "RigidBody" {
        ""
    } else {
        " (et un Collider3d pour sa forme)"
    };
    Err(format!(
        "l'entité {id} n'a pas de corps physique ; ajouter : entity.set({id}, \"{hint}\", \
         {{ kind = \"dynamic\" }}){collider}"
    ))
}

fn velocity(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    Ok(match body(world, a.id("id")?)?.1 {
        Body::Plane(b) => json!(b.velocity),
        Body::Space(b) => json!(b.velocity),
    })
}

/// Change la vitesse d'un corps : `change` reçoit la vitesse actuelle et la valeur donnée.
fn change_velocity(
    world: &mut World,
    registry: &ComponentRegistry,
    id: EntityId,
    value: Point,
    change: impl Fn(Vec3, Vec3) -> Vec3,
) -> Result<(), String> {
    match (body(world, id)?.1, value) {
        (Body::Plane(mut b), Point::Plane(v)) => {
            b.velocity = change(b.velocity.extend(0.0), v.extend(0.0)).truncate();
            set_component(world, registry, id, "RigidBody", &b)
        }
        (Body::Space(mut b), Point::Space(v)) => {
            b.velocity = change(b.velocity, v);
            set_component(world, registry, id, "RigidBody3d", &b)
        }
        (Body::Plane(_), _) => Err(format!(
            "l'entité {id} est en 2D : deux nombres attendus, {{ x, y }}"
        )),
        (Body::Space(_), _) => Err(format!(
            "l'entité {id} est en 3D : trois nombres attendus, {{ x, y, z }}"
        )),
    }
}

fn set_velocity(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
) -> Result<Value, String> {
    change_velocity(world, registry, a.id("id")?, a.point("velocity")?, |_, v| v)?;
    Ok(Value::Null)
}

fn push(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (id, value) = (a.id("id")?, a.point("velocity")?);
    change_velocity(world, registry, id, value, |now, v| now + v)?;
    Ok(Value::Null)
}

fn mass_of(world: &mut World, id: EntityId) -> Result<Option<f32>, String> {
    let (entity, body) = body(world, id)?;
    Ok(match body {
        Body::Plane(_) => world
            .get_resource::<Physics>()
            .and_then(|p| p.mass_of(entity)),
        Body::Space(_) => world
            .get_resource::<Physics3d>()
            .and_then(|p| p.mass_of(entity)),
    })
}

fn mass(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    Ok(json!(mass_of(world, a.id("id")?)?))
}

fn impulse(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let value = a.point("impulse")?;
    let mass = mass_of(world, id)?.ok_or_else(|| {
        format!(
            "l'entité {id} n'a pas encore de masse : corps immobile, sans collider, ou créé \
             pendant ce tick (attendre avec timer.after, ou utiliser physics.push)"
        )
    })?;
    change_velocity(world, registry, id, value, |now, v| now + v / mass)?;
    Ok(Value::Null)
}

fn apply(
    world: &mut World,
    registry: &ComponentRegistry,
    id: EntityId,
    edit: JointEdit,
) -> Result<(), String> {
    for (name, value) in edit.components {
        set_component(world, registry, id, name, &value)?;
    }
    Ok(())
}

/// Rang donné par un script : 1 pour la première articulation, comme toute liste Luau.
fn rank(a: &Args<'_>) -> Result<Option<usize>, String> {
    match a.number("index") {
        None => Ok(None),
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Some(n) if n >= 1.0 && n.fract() == 0.0 => Ok(Some(n as usize - 1)),
        Some(n) => Err(format!(
            "index = {n} (entier attendu, 1 pour la première articulation)"
        )),
    }
}

fn join(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let fields = a.value("joint").and_then(Value::as_object);
    let edit = se_physics::add_joint(world, id, fields.ok_or("joint : table attendue")?)?;
    let index = edit.index + 1;
    apply(world, registry, id, edit)?;
    Ok(json!(index))
}

fn motor(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let motor = a.value("motor").cloned().unwrap_or(Value::Null);
    let fields = [("motor".to_owned(), motor)].into_iter().collect();
    let edit = se_physics::change_joint(world, id, rank(a)?.unwrap_or(0), &fields)?;
    apply(world, registry, id, edit)?;
    Ok(Value::Null)
}

fn joints(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    Ok(json!(se_physics::joint_states(world, a.id("id")?)?))
}

fn unjoin(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("id")?;
    let edit = se_physics::remove_joint(world, id, rank(a)?)?;
    apply(world, registry, id, edit)?;
    Ok(Value::Null)
}

fn gravity(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    if a.flag("flat") {
        world
            .get_resource::<PhysicsConfig>()
            .map(|c| json!(c.gravity))
            .ok_or_else(|| missing_physics("2D"))
    } else {
        world
            .get_resource::<Physics3dConfig>()
            .map(|c| json!(c.gravity))
            .ok_or_else(|| missing_physics("3D"))
    }
}

/// Gravités 2D et 3D, pour rejouer une partie.
pub(crate) fn read_gravity(world: &mut World) -> Option<Value> {
    let flat = world.get_resource::<PhysicsConfig>().map(|c| c.gravity);
    let space = world.get_resource::<Physics3dConfig>().map(|c| c.gravity);
    (flat.is_some() || space.is_some()).then(|| json!([flat, space]))
}

/// Remet les gravités relevées par [`read_gravity`].
pub(crate) fn write_gravity(world: &mut World, value: &Value) -> Result<(), String> {
    let recorded: Option<(Option<Vec2>, Option<Vec3>)> =
        serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    let (flat, space) = recorded.unwrap_or_default();
    if let (Some(g), Some(mut c)) = (flat, world.get_resource_mut::<PhysicsConfig>()) {
        c.gravity = g;
    }
    if let (Some(g), Some(mut c)) = (space, world.get_resource_mut::<Physics3dConfig>()) {
        c.gravity = g;
    }
    Ok(())
}

fn set_gravity(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    match a.point("gravity")? {
        Point::Plane(g) => {
            world
                .get_resource_mut::<PhysicsConfig>()
                .ok_or_else(|| missing_physics("2D"))?
                .gravity = g;
        }
        Point::Space(g) => {
            world
                .get_resource_mut::<Physics3dConfig>()
                .ok_or_else(|| missing_physics("3D"))?
                .gravity = g;
        }
    }
    Ok(Value::Null)
}
