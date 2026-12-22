//! Un corps animé dans le vent : il se penche pour garder l'équilibre, et une rafale trop forte
//! pour ses semelles l'emporte (voir [`WindStance`] pour les lois).

use bevy_ecs::entity::Entity;
use bevy_ecs::world::{EntityRef, World};
use glam::{DVec3, Mat4, Quat, Vec3};
use se_ecs::{AttachedTo, Transform3d};
use se_physics::{CharacterController, Collider3d, CollisionLayer, WindStance};
use se_wind::WindField;

use crate::active_ragdoll::ActiveRagdoll;

/// Hauteur (m) où l'air pousse un adulte debout.
const CHEST: f32 = 1.0;
/// Inclinaison (rad) trop faible pour se voir.
const UPRIGHT: f32 = 2e-3;
/// Le corps suit les rafales avec retard : le vent est moyenné sur les instants qui précèdent (s).
const REACTION: [f32; 3] = [0.0, 0.3, 0.6];

/// Prise au vent d'un personnage : `None` pour un objet, ou un corps porté (assis, en voiture).
fn stance(entity: &EntityRef<'_>) -> Option<WindStance> {
    if entity.contains::<AttachedTo>() {
        return None;
    }
    if let Some(walker) = entity.get::<CharacterController>() {
        return Some(walker.config.stance(walker.state.crouched));
    }
    if let Some(rag) = entity.get::<ActiveRagdoll>() {
        return Some(body_stance(rag.mass));
    }
    entity
        .get::<Collider3d>()
        .filter(|c| c.layer == CollisionLayer::Character)
        .map(|_| WindStance::default())
}

/// Un corps de même forme offre une surface qui suit sa masse à la puissance 2/3.
pub(crate) fn body_stance(mass: f32) -> WindStance {
    let usual = WindStance::default();
    WindStance {
        mass,
        area: usual.area * (mass / usual.mass).max(0.0).powf(2.0 / 3.0),
        ..usual
    }
}

/// Air (m/s) qui entoure un corps dont les pieds sont en `feet`.
pub(crate) fn air_around(world: &World, feet: Vec3) -> Vec3 {
    world
        .get_resource::<WindField>()
        .filter(|field| !field.is_calm())
        .map_or(Vec3::ZERO, |field| field.at(feet + Vec3::Y * CHEST))
}

/// Inclinaison d'un corps debout en `feet` (mesuré depuis `origin`), autour de ses pieds.
#[must_use]
pub fn lean_at(field: &WindField, stance: &WindStance, feet: Vec3, origin: DVec3) -> Option<Mat4> {
    if field.is_calm() || !feet.is_finite() {
        return None;
    }
    let chest = (origin + feet.as_dvec3()).as_vec3() + Vec3::Y * CHEST;
    // Les rafales voyagent avec le vent : celle d'il y a un instant est un peu plus loin.
    let mean = field.mean_at(chest);
    let air = REACTION
        .iter()
        .map(|&ago| field.at(chest + mean * ago))
        .sum::<Vec3>()
        / REACTION.len() as f32;
    let lean = stance.lean(air);
    (lean.length() > UPRIGHT).then(|| {
        Mat4::from_translation(feet)
            * Mat4::from_quat(Quat::from_scaled_axis(lean))
            * Mat4::from_translation(-feet)
    })
}

/// Inclinaison de `entity`, dont le modèle est placé par `root`, mesuré depuis `origin` ; `None`
/// sans vent, pour un objet ou un corps en l'air.
#[must_use]
pub fn wind_lean(world: &World, entity: Entity, root: &Mat4, origin: DVec3) -> Option<Mat4> {
    let field = world.get_resource::<WindField>()?;
    let entity = world.get_entity(entity).ok()?;
    if entity
        .get::<CharacterController>()
        .is_some_and(|c| !c.state.grounded)
    {
        return None;
    }
    lean_at(field, &stance(&entity)?, root.w_axis.truncate(), origin)
}

/// Comme [`wind_lean`] pour un personnage modulaire, qui se penche même sans forme de collision.
#[must_use]
pub fn character_lean(
    field: &WindField,
    entity: &EntityRef<'_>,
    root: &Mat4,
    origin: DVec3,
) -> Option<Mat4> {
    let airborne = (entity.get::<CharacterController>()).is_some_and(|c| !c.state.grounded);
    if airborne || entity.contains::<AttachedTo>() {
        return None;
    }
    let stance = stance(entity).unwrap_or_default();
    lean_at(field, &stance, root.w_axis.truncate(), origin)
}

/// Mesures du vent sur un corps debout (outil MCP `wind_state`) ; `None` pour un objet.
#[must_use]
pub fn wind_report(world: &World, entity: Entity) -> Option<serde_json::Value> {
    let field = world.get_resource::<WindField>()?;
    let entity = world.get_entity(entity).ok()?;
    let stance = stance(&entity)?;
    let feet = entity.get::<Transform3d>()?.translation;
    let air = field.at(feet + Vec3::Y * CHEST);
    let force = stance.force(air);
    let lean = lean_at(field, &stance, feet, DVec3::ZERO).map_or(0.0, |m| {
        m.transform_vector3(Vec3::Y)
            .angle_between(Vec3::Y)
            .to_degrees()
    });
    let round = |x: f32| (f64::from(x) * 100.0).round() / 100.0;
    let blown = (entity.get::<CharacterController>()).map_or(Vec3::ZERO, |c| c.state.blown);
    Some(serde_json::json!({
        "air": air.to_array().map(round),
        "force": force.to_array().map(round),
        "hold": round(stance.hold()),
        "slips": force.length() > stance.hold(),
        "slip_speed": round(stance.slip_speed()),
        "lean_degrees": round(lean),
        "blown": blown.to_array().map(round),
    }))
}

/// Penche une pose déjà placée, mesurée depuis `origin`.
pub(crate) fn lean_pose(
    world: &World,
    entity: Entity,
    (root, origin): (&Mat4, DVec3),
    globals: &mut [Mat4],
) {
    if let Some(lean) = wind_lean(world, entity, root, origin) {
        for g in globals {
            *g = lean * *g;
        }
    }
}
