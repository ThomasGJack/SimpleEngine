//! Ce qui arrête le regard : décor, relief et murs du monde physique.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Vec3};
use se_physics::{BodyKind, Physics3d, QueryFilter3d, RayQuery3d, RigidBody3d};
use se_vehicle::Vehicle;

/// Distance du premier obstacle sur `max` mètres. Passent au travers : le joueur `own`, les
/// personnages, les véhicules et les objets qui roulent ou tombent (la vue ferait des bonds).
#[must_use]
pub fn blocked(
    world: &World,
    own: Option<Entity>,
    from: DVec3,
    dir: Vec3,
    max: f32,
) -> Option<f32> {
    let physics = world.get_resource::<Physics3d>()?;
    let filter = QueryFilter3d {
        origin: from,
        ..QueryFilter3d::solid_ground()
    };
    let ray = RayQuery3d {
        origin: Vec3::ZERO,
        dir,
        max_distance: max,
    };
    let stops = |e: Entity| {
        own != Some(e)
            && world.get::<Vehicle>(e).is_none()
            && world
                .get::<RigidBody3d>(e)
                .is_none_or(|b| b.kind != BodyKind::Dynamic)
    };
    physics
        .cast_ray_where(&ray, &filter, &stops)
        .map(|hit| hit.distance)
}
