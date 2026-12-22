//! Obstacles d'un déplacement décidé hors de la physique (phase 125 : déplacement porté par
//! une animation) et ligne dégagée entre deux points.
//!
//! La phase 115 (personnage solide) donnera ces réponses à tous les déplacements ; ici, un
//! personnage debout est un cylindre sondé à deux hauteurs.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use rapier3d::prelude as rp;

use crate::Physics3d;

/// Rayon d'un personnage debout (m).
const BODY_RADIUS: f32 = 0.3;
/// Hauteurs sondées au-dessus des pieds (m) : au-dessus d'une marche, et la poitrine.
const PROBES: [f32; 2] = [0.45, 1.2];

fn vector(p: Vec3) -> rp::Vector {
    rp::Vector::new(p.x, p.y, p.z)
}

/// Arrivée de `entity` partie de `from` vers `to` : elle s'arrête devant les murs et les
/// autres personnages, et glisse le long. La hauteur demandée est gardée. Sans monde
/// physique, `to`.
#[must_use]
pub fn stop_at_walls(world: &World, entity: Entity, from: Vec3, to: Vec3) -> Vec3 {
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return to;
    };
    let mut position = from;
    let mut wanted = (to - from) * Vec3::new(1.0, 0.0, 1.0);
    // Un pas droit, puis au plus deux glissements (coin de deux murs).
    for _ in 0..3 {
        let length = wanted.length();
        if length < 1e-6 {
            break;
        }
        let dir = wanted / length;
        match nearest(physics, entity, position, dir, length + BODY_RADIUS) {
            None => {
                position += wanted;
                break;
            }
            Some((distance, normal)) => {
                let free = (distance - BODY_RADIUS).clamp(0.0, length);
                position += dir * free;
                let rest = dir * (length - free);
                let normal = Vec3::new(normal.x, 0.0, normal.z).normalize_or_zero();
                wanted = rest - normal * rest.dot(normal).min(0.0);
                if wanted.dot(rest) <= 1e-9 {
                    break;
                }
            }
        }
    }
    Vec3::new(position.x, to.y, position.z)
}

/// Obstacle le plus proche dans la direction `dir` (unité), sur la largeur du corps.
fn nearest(
    physics: &Physics3d,
    entity: Entity,
    feet: Vec3,
    dir: Vec3,
    reach: f32,
) -> Option<(f32, Vec3)> {
    let rapier = physics.rapier();
    let not_me = |handle: rp::ColliderHandle, _: &rp::Collider| {
        physics.entity_of_collider(handle) != Some(entity)
    };
    let filter = rp::QueryFilter::exclude_dynamic()
        .exclude_sensors()
        .predicate(&not_me);
    let side = Vec3::new(-dir.z, 0.0, dir.x) * (BODY_RADIUS * 0.8);
    let mut best: Option<(f32, Vec3)> = None;
    for height in PROBES {
        for shift in [Vec3::ZERO, side, -side] {
            let origin = feet + Vec3::Y * height + shift;
            let ray = rp::Ray::new(vector(origin), vector(dir));
            if let Some((_, hit)) = rapier.cast_ray_and_get_normal(&ray, reach, true, filter) {
                // Déjà dans un autre corps (deux personnages collés) : on peut en sortir.
                if hit.time_of_impact <= 0.0 {
                    continue;
                }
                if best.is_none_or(|(d, _)| hit.time_of_impact < d) {
                    let n = hit.normal;
                    best = Some((hit.time_of_impact, Vec3::new(n.x, n.y, n.z)));
                }
            }
        }
    }
    best
}

/// `true` si aucun décor fixe ne se trouve entre `a` et `b` (ou sans monde physique).
#[must_use]
pub fn clear_between(world: &World, a: Vec3, b: Vec3) -> bool {
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return true;
    };
    let line = b - a;
    let length = line.length();
    if length < 1e-4 {
        return true;
    }
    let filter = rp::QueryFilter::only_fixed().exclude_sensors();
    let ray = rp::Ray::new(vector(a), vector(line / length));
    physics
        .rapier()
        .cast_ray_and_get_normal(&ray, length, true, filter)
        .is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d, install_physics3d,
    };
    use se_core::Engine;
    use se_ecs::Transform3d;

    #[test]
    fn a_wall_stops_the_step_and_lets_it_slide() {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        let wall = Collider3d::new(ColliderShape3d::Box {
            half_extents: Vec3::new(5.0, 1.5, 0.1),
        });
        engine
            .world
            .spawn((Transform3d::from_xyz(0.0, 1.5, -2.0), wall));
        let me = engine
            .world
            .spawn((
                Transform3d::from_xyz(0.0, 0.9, 0.0),
                RigidBody3d::new(BodyKind::Kinematic),
                Collider3d::new(ColliderShape3d::Capsule {
                    half_height: 0.6,
                    radius: 0.3,
                }),
            ))
            .id();
        engine.tick();
        let go = |to: Vec3| stop_at_walls(&engine.world, me, Vec3::ZERO, to);
        let free = go(Vec3::new(0.0, 0.0, -1.0));
        assert_eq!(free, Vec3::new(0.0, 0.0, -1.0));
        let stopped = go(Vec3::new(0.0, 0.0, -3.0));
        assert!((stopped.z + 1.6).abs() < 1e-3, "{stopped}");
        let slid = go(Vec3::new(3.0, 0.2, -3.0));
        assert!(
            (slid.x - 3.0).abs() < 0.05 && slid.z > -1.61 && slid.y == 0.2,
            "{slid}"
        );
        let eye = Vec3::Y;
        assert!(clear_between(&engine.world, eye, Vec3::new(0.0, 1.0, -1.5)));
        assert!(!clear_between(
            &engine.world,
            eye,
            Vec3::new(0.0, 1.0, -3.0)
        ));
    }
}
