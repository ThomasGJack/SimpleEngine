//! Objets lâchés : un objet à porter sans corps physique tombe jusqu'au sol au lieu de rester
//! suspendu là où étaient les mains.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Has, With};
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{Model3d, Transform3d};
use se_net::Player;
use se_physics::{Collider3d, Physics3d, Physics3dConfig, QueryFilter3d, RayQuery3d, RigidBody3d};
use se_xr::Held;

/// Hauteur cherchée sous l'objet (m). Rien dessous : il reste où il est.
const DEEPEST: f32 = 200.0;

/// Objet en train de tomber ; `speed` en m/s vers le bas.
#[derive(Component, Debug, Clone, Copy, Default)]
struct Dropped {
    speed: f32,
}

/// `object` vient d'être lâché.
pub(crate) fn let_go(world: &mut World, object: Entity) {
    if let Ok(mut e) = world.get_entity_mut(object)
        && e.contains::<Transform3d>()
        && !e.contains::<RigidBody3d>()
    {
        e.insert(Dropped::default());
    }
}

/// Fait tomber d'un pas `dt` les objets lâchés.
pub(crate) fn fall(world: &mut World, dt: f32) {
    let falling: Vec<(Entity, f32, Vec3, f32, bool)> = world
        .query::<(
            Entity,
            &Dropped,
            &Transform3d,
            Option<&Collider3d>,
            Option<&Model3d>,
            Has<Held>,
        )>()
        .iter(world)
        .map(|(e, d, t, c, m, held)| (e, d.speed, t.translation, foot(t, c, m), held))
        .collect();
    if falling.is_empty() {
        return;
    }
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(0.0, |c| -c.gravity.y);
    let players: Vec<Entity> = world
        .query_filtered::<Entity, With<Player>>()
        .iter(world)
        .collect();
    for (entity, speed, at, foot, held) in falling {
        // Repris en vol, sans pesanteur, ou rien sous lui.
        let ground = (!held && gravity > 0.0)
            .then(|| below(world, entity, at, &players))
            .flatten();
        let Some(room) = ground.map(|d| d - foot) else {
            world.entity_mut(entity).remove::<Dropped>();
            continue;
        };
        let speed = speed + gravity * dt;
        let landed = room <= speed * dt;
        // Un objet tenu un peu dans le sol remonte à sa surface.
        let down = if landed { room } else { speed * dt };
        if let Some(mut t) = world.get_mut::<Transform3d>(entity) {
            t.translation.y -= down;
        }
        if landed {
            world.entity_mut(entity).remove::<Dropped>();
        } else {
            world.entity_mut(entity).insert(Dropped { speed });
        }
    }
}

/// Distance entre le centre de l'objet et ce qui se trouve dessous.
fn below(world: &World, object: Entity, at: Vec3, players: &[Entity]) -> Option<f32> {
    let ray = RayQuery3d {
        origin: at,
        dir: Vec3::NEG_Y,
        max_distance: DEEPEST,
    };
    world
        .get_resource::<Physics3d>()?
        .cast_ray_where(&ray, &QueryFilter3d::default(), &|e| {
            e != object && !players.contains(&e)
        })
        .map(|hit| hit.distance)
}

/// Distance entre l'origine de l'objet et son point le plus bas.
fn foot(t: &Transform3d, collider: Option<&Collider3d>, model: Option<&Model3d>) -> f32 {
    let (low, high) = match (collider, model) {
        (Some(c), _) => c.shape.bounds(),
        // Les formes intégrées mesurent un mètre et sont centrées.
        (None, Some(m)) if m.model.starts_with('@') => (Vec3::splat(-0.5), Vec3::splat(0.5)),
        // Un modèle importé a son origine à sa base.
        _ => return 0.0,
    };
    let turn = t.quat();
    let mut lowest = f32::MAX;
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { low.x } else { high.x },
            if i & 2 == 0 { low.y } else { high.y },
            if i & 4 == 0 { low.z } else { high.z },
        );
        lowest = lowest.min((turn * (corner * t.scale)).y);
    }
    -lowest
}
