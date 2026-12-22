//! `camera.*` : la caméra du jeu, une entité comme une autre (`Camera3d` ou [`Camera2d`]).
//! Tout l'état est dans l'ECS : un script rechargé garde sa caméra.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::{Command, EntityId, assign_ids, entity_by_id};
use se_core::FixedStep;
use se_ecs::{Camera3d, ComponentRegistry, Transform, Transform3d};
use se_script::api;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Args, Functions, Point, find, json, set_component};

/// Place de la caméra par rapport à l'entité suivie (3D) : derrière et au-dessus.
const DEFAULT_OFFSET: Vec3 = Vec3::new(0.0, 6.0, 10.0);
/// Temps de rattrapage par défaut, en secondes.
const DEFAULT_SMOOTH: f32 = 0.15;

/// Caméra 2D, centrée sur le `Transform` de son entité. Sans elle, le jeu cadre toute la scène.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Camera2d {
    /// Hauteur visible, en mètres (zoom).
    pub height: f32,
}

impl Default for Camera2d {
    fn default() -> Self {
        Self { height: 10.0 }
    }
}

/// Caméra qui suit une entité.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraFollow {
    /// Entité suivie.
    pub target: EntityId,
    /// Position par rapport à l'entité (z sans effet en 2D).
    #[serde(default)]
    pub offset: Vec3,
    /// Temps de rattrapage en secondes (0 = collée à l'entité).
    #[serde(default)]
    pub smooth: f32,
}

/// Marque : caméra prise en main par un script. Le client réseau ne la déplace plus.
#[derive(Component, Debug, Clone, Copy)]
pub struct ScriptCamera;

/// `true` si un script a pris une caméra en main.
#[must_use]
pub fn is_scripted(world: &mut World) -> bool {
    world
        .query_filtered::<(), bevy_ecs::query::With<ScriptCamera>>()
        .iter(world)
        .next()
        .is_some()
}

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "camera",
            "get",
            &[],
            "CameraView?",
            "Caméra du jeu, ou nil s'il n'y en a pas encore.",
            "camera.place({ 0, 5, 10 }, { 0, 0, 0 })\nlocal vue = camera.get()\nif vue then log.info(\"hauteur\", vue.position[2]) end",
        ),
        get,
    ),
    (
        api(
            "camera",
            "place",
            &[("position", "Vec2 | Vec3"), ("target", "Vec3?")],
            "EntityId",
            "Place la caméra (la crée au besoin) et arrête de suivre. En 3D, target = point regardé ; en 2D, position = centre de l'image.",
            "camera.place({ 0, 5, 10 }, { 0, 1, 0 })",
        ),
        place,
    ),
    (
        api(
            "camera",
            "follow",
            &[
                ("id", "EntityId"),
                ("options", "{offset: (Vec2 | Vec3)?, smooth: number?}?"),
            ],
            "EntityId",
            "La caméra suit une entité, en 2D ou en 3D. offset = place par rapport à elle ; smooth = temps de rattrapage en secondes (0 : collée).",
            "camera.follow(self, { offset = { 0, 4, 8 }, smooth = 0.2 })",
        ),
        follow,
    ),
    (
        api(
            "camera",
            "stop_follow",
            &[],
            "",
            "La caméra reste où elle est.",
            "camera.follow(self)\ncamera.stop_follow()",
        ),
        stop_follow,
    ),
    (
        api(
            "camera",
            "zoom",
            &[("value", "number")],
            "",
            "Angle de vue en degrés (3D) ou hauteur visible en mètres (2D) : plus petit = plus proche.",
            "camera.place({ 0, 5, 10 }, { 0, 0, 0 })\ncamera.zoom(35)",
        ),
        zoom,
    ),
];

/// Entité caméra : la première `Camera3d` (celle que le rendu utilise), sinon la première
/// `Camera2d`.
fn camera_entity(world: &mut World) -> Option<(EntityId, Entity, bool)> {
    let mut cameras = world
        .query_filtered::<(&EntityId, Entity, Option<&Camera3d>), bevy_ecs::query::Or<(
            bevy_ecs::query::With<Camera3d>,
            bevy_ecs::query::With<Camera2d>,
        )>>();
    cameras
        .iter(world)
        .map(|(id, e, c)| (*id, e, c.is_some()))
        .min_by_key(|(id, _, space)| (!space, *id))
}

/// Caméra du bon genre, créée si la scène n'en a pas.
fn ensure(
    world: &mut World,
    registry: &ComponentRegistry,
    space: bool,
) -> Result<EntityId, String> {
    // La caméra d'une scène peut ne pas avoir encore de numéro.
    assign_ids(world, registry);
    if let Some((id, _, found)) = camera_entity(world)
        && found == space
    {
        return Ok(id);
    }
    let components = if space {
        json!({ "Name": "Caméra", "Transform3d": { "translation": [0, 0, 0] }, "Camera3d": {} })
    } else {
        json!({ "Name": "Caméra", "Transform": { "translation": [0, 0] }, "Camera2d": {} })
    };
    let Value::Object(components) = components else {
        return Err("caméra impossible à créer".to_owned());
    };
    Command::CreateEntity {
        id: None,
        components: components.into_iter().collect(),
        scene_order: None,
    }
    .apply_forward(world, registry)
    .map_err(|e| e.to_string())?
    .entity
    .ok_or_else(|| "caméra impossible à créer".to_owned())
}

fn get(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    let Some((id, e, space)) = camera_entity(world) else {
        return Ok(Value::Null);
    };
    let following = world.get::<CameraFollow>(e).map(|f| f.target);
    if space {
        let position = world
            .get::<Transform3d>(e)
            .map_or(Vec3::ZERO, |t| t.translation);
        let camera = world.get::<Camera3d>(e).copied().unwrap_or_default();
        Ok(json!({
            "entity": id, "position": position, "target": camera.target,
            "zoom": camera.fov, "following": following,
        }))
    } else {
        let position = world
            .get::<Transform>(e)
            .map_or(Vec2::ZERO, |t| t.translation);
        let camera = world.get::<Camera2d>(e).copied().unwrap_or_default();
        Ok(json!({
            "entity": id, "position": position, "zoom": camera.height, "following": following,
        }))
    }
}

fn place(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = match a.point("position")? {
        Point::Space(position) => {
            let id = ensure(world, registry, true)?;
            let e = find(world, id)?;
            let mut t = world.get::<Transform3d>(e).copied().unwrap_or_default();
            t.translation = position;
            set_component(world, registry, id, "Transform3d", &t)?;
            if a.value("target").is_some() {
                let mut camera = world.get::<Camera3d>(e).copied().unwrap_or_default();
                camera.target = Some(a.vec3("target")?);
                set_component(world, registry, id, "Camera3d", &camera)?;
            }
            id
        }
        Point::Plane(position) => {
            let id = ensure(world, registry, false)?;
            let e = find(world, id)?;
            let mut t = world.get::<Transform>(e).copied().unwrap_or_default();
            t.translation = position;
            set_component(world, registry, id, "Transform", &t)?;
            id
        }
    };
    let e = find(world, id)?;
    world
        .entity_mut(e)
        .remove::<CameraFollow>()
        .insert(ScriptCamera);
    json(id)
}

fn follow(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let target = a.id("id")?;
    let e = find(world, target)?;
    let space = world.get::<Transform3d>(e).is_some();
    if !space && world.get::<Transform>(e).is_none() {
        return Err(format!(
            "l'entité {target} n'a pas de position (Transform ou Transform3d) à suivre"
        ));
    }
    let options = a.value("options");
    let offset = match options
        .and_then(|o| o.get("offset"))
        .filter(|v| !v.is_null())
    {
        None if space => DEFAULT_OFFSET,
        None => Vec3::ZERO,
        Some(v) => match (Point::parse(v)?, space) {
            (Point::Space(o), true) => o,
            (Point::Plane(o), false) => o.extend(0.0),
            _ => {
                return Err(format!(
                    "offset : {} nombres attendus, comme la position de l'entité {target}",
                    if space { 3 } else { 2 }
                ));
            }
        },
    };
    #[allow(clippy::cast_possible_truncation)]
    let smooth = options
        .and_then(|o| o.get("smooth"))
        .and_then(Value::as_f64)
        .map_or(DEFAULT_SMOOTH, |s| s.max(0.0) as f32);
    let id = ensure(world, registry, space)?;
    let camera = find(world, id)?;
    let first = world.get::<CameraFollow>(camera).is_none();
    world.entity_mut(camera).insert(ScriptCamera);
    let value = CameraFollow {
        target,
        offset,
        smooth,
    };
    set_component(world, registry, id, "CameraFollow", &value)?;
    if first {
        // Première image déjà bien placée, sans traverser la scène.
        move_camera(world, camera, value, None);
    }
    json(id)
}

fn stop_follow(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    if let Some((_, e, _)) = camera_entity(world) {
        world.entity_mut(e).remove::<CameraFollow>();
    }
    Ok(Value::Null)
}

fn zoom(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let value = a.number("value").unwrap_or_default();
    let Some((id, e, space)) = camera_entity(world) else {
        return Err("aucune caméra : commencer par camera.place ou camera.follow".to_owned());
    };
    if space {
        if !(1.0..=170.0).contains(&value) {
            return Err(format!("angle de vue = {value} (entre 1 et 170 degrés)"));
        }
        let mut camera = world.get::<Camera3d>(e).copied().unwrap_or_default();
        camera.fov = value;
        set_component(world, registry, id, "Camera3d", &camera)?;
    } else {
        if !(value.is_finite() && value > 0.0) {
            return Err(format!("hauteur visible = {value} (doit être > 0)"));
        }
        set_component(world, registry, id, "Camera2d", &Camera2d { height: value })?;
    }
    Ok(Value::Null)
}

/// Rotation (degrés) d'une caméra qui regarde dans `direction` (avant = −Z).
fn look_rotation(direction: Vec3) -> Vec3 {
    let d = direction.normalize_or(Vec3::NEG_Z);
    let pitch = d.y.clamp(-1.0, 1.0).asin();
    let yaw = if d.x.hypot(d.z) < 1e-6 {
        0.0
    } else {
        (-d.x).atan2(-d.z)
    };
    Vec3::new(pitch.to_degrees(), yaw.to_degrees(), 0.0)
}

/// Rapproche la caméra de sa place ; `dt` absent : place exacte.
fn move_camera(world: &mut World, camera: Entity, follow: CameraFollow, dt: Option<f32>) {
    let Ok(target) = entity_by_id(world, follow.target) else {
        return;
    };
    // Part du chemin faite pendant ce tick : même mouvement quelle que soit la fréquence.
    let part = match dt {
        Some(dt) if follow.smooth > 0.0 => 1.0 - (-dt / follow.smooth).exp(),
        _ => 1.0,
    };
    if world.get::<Camera3d>(camera).is_some() {
        let Some(at) = world.get::<Transform3d>(target).map(Transform3d::position) else {
            return;
        };
        if let Some(mut t) = world.get_mut::<Transform3d>(camera) {
            let wanted = at + follow.offset.as_dvec3();
            let place = t.position().lerp(wanted, f64::from(part));
            t.set_position(place);
        }
        // Direction donnée par la rotation, que le rendu interpole entre deux ticks (un
        // `target` avancerait par saccades).
        if let Some(mut t) = world.get_mut::<Transform3d>(camera) {
            t.rotation = look_rotation(Vec3::Y - follow.offset);
        }
        if let Some(mut c) = world.get_mut::<Camera3d>(camera)
            && c.target.is_some()
        {
            c.target = None;
        }
    } else {
        let Some(at) = world.get::<Transform>(target).map(|t| t.translation) else {
            return;
        };
        if let Some(mut t) = world.get_mut::<Transform>(camera) {
            t.translation = t.translation.lerp(at + follow.offset.truncate(), part);
        }
    }
}

/// Fait suivre les caméras pendant `dt` secondes.
pub fn camera_step(world: &mut World, dt: f32) {
    let mut query = world.query::<(Entity, &CameraFollow)>();
    let followers: Vec<(Entity, CameraFollow)> = query.iter(world).map(|(e, f)| (e, *f)).collect();
    for (camera, follow) in followers {
        move_camera(world, camera, follow, Some(dt));
    }
}

pub(crate) fn follow_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    camera_step(world, dt);
}

/// Caméra 2D choisie par le jeu : centre (interpolé entre deux ticks) et hauteur visible.
#[must_use]
pub fn view_2d(world: &mut World, alpha: f32) -> Option<(Vec2, f32)> {
    let mut query = world.query::<(Entity, &Camera2d, Option<&EntityId>)>();
    let (entity, height) = query
        .iter(world)
        .min_by_key(|(_, _, id)| id.map_or(u64::MAX, |i| i.0))
        .map(|(e, c, _)| (e, c.height))?;
    let entity = world.get_entity(entity).ok()?;
    let t = se_core::interpolated_transform(&entity, alpha)?;
    Some((t.translation, height))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn follow_eases_and_looks_at_the_target() {
        let mut registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        crate::install_world(&mut world, &mut registry).unwrap();
        let hero = world.spawn(Transform3d::from_xyz(0.0, 0.0, 0.0)).id();
        assign_ids(&mut world, &registry);
        let id = *world.get::<EntityId>(hero).unwrap();
        let args = json!({ "id": id, "options": { "offset": [0.0, 1.0, 5.0], "smooth": 0.5 } });
        follow(&mut world, &registry, &Args(args.as_object().unwrap())).unwrap();
        let (_, camera, space) = camera_entity(&mut world).unwrap();
        assert!(space && is_scripted(&mut world));
        // Bien placée dès la première image, à l'horizontale (cible 1 m au-dessus du sol).
        let t = *world.get::<Transform3d>(camera).unwrap();
        assert_eq!(t.translation, Vec3::new(0.0, 1.0, 5.0));
        assert!(t.rotation.length() < 1e-3, "{:?}", t.rotation);
        // Le héros part : la caméra rattrape 63 % du retard en `smooth` secondes.
        world.get_mut::<Transform3d>(hero).unwrap().translation.x = 10.0;
        for _ in 0..10 {
            camera_step(&mut world, 0.05);
        }
        let x = world.get::<Transform3d>(camera).unwrap().translation.x;
        assert!((x - 6.32).abs() < 0.05, "{x}");
    }

    #[test]
    fn rotation_matches_the_direction() {
        for d in [
            Vec3::new(1.0, 0.5, 0.2),
            Vec3::NEG_Y,
            Vec3::new(-3.0, -1.0, 4.0),
        ] {
            let t = Transform3d {
                rotation: look_rotation(d),
                ..Transform3d::default()
            };
            assert!(
                (t.quat() * Vec3::NEG_Z).distance(d.normalize()) < 1e-4,
                "{d}"
            );
        }
    }
}
