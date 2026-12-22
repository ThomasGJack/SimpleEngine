//! Vue : portée, angle, et rayons contre les vrais colliders du monde.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_ecs::root_of;
use se_physics::{Physics, Physics3d};

use crate::component::{SeeThrough, Sight};
use crate::system::Body;

/// Résultat d'un regard vers une cible.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    /// Distance des yeux au centre de la cible (m).
    pub distance: f32,
    /// Écart avec la direction du regard (degrés).
    pub angle: f32,
    /// Dans la portée.
    pub in_range: bool,
    /// Dans le champ de vision, ou assez près pour être senti.
    pub in_view: bool,
    /// Part visible de la cible (0 à 1), 0 si elle est hors de portée ou du champ.
    pub visible: f32,
    /// Premier obstacle rencontré vers le milieu de la cible.
    pub blocker: Option<Entity>,
}

/// Ce que `viewer` voit de `target` à l'instant présent, sans rien retenir.
#[must_use]
pub fn look(world: &World, sight: &Sight, viewer: &Body, target: &Body) -> Look {
    let eye = viewer.eye(sight.eye_height);
    let points = target.points(eye);
    let to = points[1] - eye;
    let distance = to.length();
    let flat_facing = viewer.facing.normalize_or_zero();
    let cos = to.normalize_or_zero().dot(flat_facing).clamp(-1.0, 1.0);
    let angle = if flat_facing == Vec3::ZERO {
        0.0
    } else {
        cos.acos().to_degrees()
    };
    let close = distance <= sight.close_range;
    let in_range = distance <= sight.range;
    let in_view = close || angle <= sight.angle * 0.5;
    let mut out = Look {
        distance,
        angle,
        in_range,
        in_view,
        visible: 0.0,
        blocker: None,
    };
    if viewer.flat != target.flat || sight.range <= 0.0 || !in_range || !in_view {
        return out;
    }
    let roots = [root_of(world, viewer.entity), root_of(world, target.entity)];
    let mut clear = 0_u8;
    for (i, point) in points.iter().enumerate() {
        match first_obstacle(world, eye, *point, viewer.flat, roots) {
            None => clear += 1,
            Some(e) if i == 1 => out.blocker = Some(e),
            Some(_) => {}
        }
    }
    out.visible = f32::from(clear) / 3.0;
    out
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn entity_from(user_data: u128) -> Entity {
    Entity::from_bits(user_data as u64)
}

/// Premier collider opaque sur le segment, hors familles `roots` (objets attachés compris).
pub(crate) fn first_obstacle(
    world: &World,
    from: Vec3,
    to: Vec3,
    flat: bool,
    roots: [Entity; 2],
) -> Option<Entity> {
    let length = (to - from).length();
    let direction = (to - from).try_normalize()?;
    let opaque = |user_data: u128| {
        let e = entity_from(user_data);
        world.get::<SeeThrough>(e).is_none() && !roots.contains(&root_of(world, e))
    };
    if flat {
        use se_physics::rapier2d::prelude as rp;
        let physics = world.get_resource::<Physics>()?;
        let seen = |_: rp::ColliderHandle, c: &rp::Collider| opaque(c.user_data);
        let filter = rp::QueryFilter::default()
            .exclude_sensors()
            .predicate(&seen);
        let direction = direction.truncate();
        let ray = rp::Ray::new(
            rp::Vector::new(from.x, from.y),
            rp::Vector::new(direction.x, direction.y),
        );
        let (handle, _) = physics.rapier().cast_ray(&ray, length, true, filter)?;
        let c = physics.rapier().colliders.get(handle)?;
        Some(entity_from(c.user_data))
    } else {
        use se_physics::rapier3d::prelude as rp;
        let physics = world.get_resource::<Physics3d>()?;
        let seen = |_: rp::ColliderHandle, c: &rp::Collider| opaque(c.user_data);
        let filter = rp::QueryFilter::default()
            .exclude_sensors()
            .predicate(&seen);
        let ray = rp::Ray::new(
            from.to_array().map(f64::from).into(),
            direction.to_array().map(f64::from).into(),
        );
        let (handle, _) = physics
            .rapier()
            .cast_ray(&ray, length.into(), true, filter)?;
        physics.entity_of_collider(handle)
    }
}

/// Perpendiculaire au segment dans le plan 2D.
pub(crate) fn side(from: Vec3, to: Vec3) -> Vec3 {
    let d = (to - from).truncate();
    Vec2::new(-d.y, d.x).normalize_or_zero().extend(0.0)
}
