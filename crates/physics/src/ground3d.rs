//! Hauteur du sol en 3D (phase 31) : rayon vertical vers le bas dans le monde physique
//! commun (phase 114 : terrain, bâtiments, véhicules, caisses), utilisable pendant le rendu
//! (IK des pieds).
//!
//! Sans [`Physics3d`] installé (outil, test, aperçu), la hauteur vient directement des
//! `Collider3d` du monde ECS (boîtes orientées, sphères).
//!
//! Les personnages, leurs membres et les capteurs sont ignorés : un pied ne se pose pas sur
//! le corps de son propre personnage.

use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use se_ecs::Transform3d;

use crate::physics3d::{Collider3d, ColliderShape3d, Physics3d};
use crate::query3d::QueryFilter3d;

/// Profondeur maximale (m) à laquelle un sol est cherché.
const MAX_DEPTH: f32 = 1000.0;

/// Hauteur (Y) de la première surface sous `from` (rayon vers le bas, à partir de `from.y`
/// compris), ou `None` s'il n'y a rien dessous.
#[must_use]
pub fn ground_height_3d(world: &World, from: Vec3) -> Option<f32> {
    if let Some(physics) = world.get_resource::<Physics3d>() {
        return physics
            .ground_below(from, MAX_DEPTH, &QueryFilter3d::solid_ground())
            .map(|hit| hit.point.y);
    }
    let mut best: Option<f32> = None;
    let entities = world.iter_entities();
    for entity in entities {
        let (Some(collider), Some(transform)) =
            (entity.get::<Collider3d>(), entity.get::<Transform3d>())
        else {
            continue;
        };
        if collider.sensor {
            continue;
        }
        let hit = match &collider.shape {
            ColliderShape3d::Box { half_extents } => {
                ray_down_box(&transform.matrix(), *half_extents, from)
            }
            ColliderShape3d::Sphere { radius } => {
                ray_down_sphere(transform.translation, radius * max_scale(transform), from)
            }
            ColliderShape3d::Capsule { .. } => None,
            // Sans monde physique, la boîte qui contient la forme suffit.
            other => {
                let (low, high) = other.bounds();
                let center = Mat4::from_translation((low + high) * 0.5);
                ray_down_box(&(transform.matrix() * center), (high - low) * 0.5, from)
            }
        };
        if let Some(y) = hit
            && y <= from.y + 1e-4
            && best.is_none_or(|b| y > b)
        {
            best = Some(y);
        }
    }
    best
}

fn max_scale(t: &Transform3d) -> f32 {
    t.scale.abs().max_element()
}

/// Premier point d'entrée du rayon `from + s·(−Y)` (s ≥ 0) dans la boîte orientée.
fn ray_down_box(matrix: &Mat4, half: Vec3, from: Vec3) -> Option<f32> {
    let inv = matrix.inverse();
    let o = inv.transform_point3(from);
    let d = inv.transform_vector3(Vec3::NEG_Y);
    let (mut t_min, mut t_max) = (f32::NEG_INFINITY, f32::INFINITY);
    for axis in 0..3 {
        let (oa, da, h) = (o[axis], d[axis], half[axis]);
        if da.abs() < 1e-9 {
            if oa.abs() > h {
                return None;
            }
            continue;
        }
        let (a, b) = ((-h - oa) / da, (h - oa) / da);
        t_min = t_min.max(a.min(b));
        t_max = t_max.min(a.max(b));
    }
    if t_max < t_min || t_max < 0.0 {
        return None;
    }
    // Départ dans la boîte : la surface est le dessus (sortie vers le haut = −t_min).
    let s = if t_min >= 0.0 { t_min } else { t_min.max(-1e3) };
    Some(from.y - s)
}

fn ray_down_sphere(center: Vec3, radius: f32, from: Vec3) -> Option<f32> {
    let dx = from.x - center.x;
    let dz = from.z - center.z;
    let r2 = radius * radius - dx * dx - dz * dz;
    (r2 >= 0.0).then(|| center.y + r2.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(world: &mut World, center: Vec3, half: Vec3, yaw: f32) {
        world.spawn((
            Transform3d {
                translation: center,
                rotation: Vec3::new(0.0, yaw, 0.0),
                ..Transform3d::IDENTITY
            },
            Collider3d::new(ColliderShape3d::Box { half_extents: half }),
        ));
    }

    #[test]
    fn stairs_and_floor() {
        let mut world = World::new();
        block(
            &mut world,
            Vec3::new(0.0, -0.01, 0.0),
            Vec3::new(50.0, 0.01, 50.0),
            0.0,
        );
        for k in 1..=3 {
            let top = 0.15 * k as f32;
            let z = -(2.0 + 0.3 * k as f32 - 0.15);
            block(
                &mut world,
                Vec3::new(0.0, top / 2.0, z),
                Vec3::new(0.8, top / 2.0, 0.15),
                0.0,
            );
        }
        // Personnage : capsule ignorée.
        world.spawn((
            Transform3d::from_xyz(0.0, 1.0, 0.0),
            Collider3d::new(ColliderShape3d::Capsule {
                half_height: 0.6,
                radius: 0.3,
            }),
        ));
        let at = |z: f32, from: f32| ground_height_3d(&world, Vec3::new(0.0, from, z));
        assert!((at(0.0, 2.0).unwrap() - 0.0).abs() < 1e-5);
        assert!((at(-2.1, 2.0).unwrap() - 0.15).abs() < 1e-5);
        assert!((at(-2.5, 2.0).unwrap() - 0.30).abs() < 1e-5);
        assert!((at(-2.75, 2.0).unwrap() - 0.45).abs() < 1e-5);
        // Rayon parti sous la 3e marche : la 2e ou le sol plus bas ne comptent pas au-dessus.
        assert!((at(-2.75, 0.2).unwrap() - 0.45).abs() > 0.1);
        assert!(at(100.0, 2.0).is_none());
    }

    #[test]
    fn rotated_box() {
        let mut world = World::new();
        block(
            &mut world,
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::new(2.0, 0.5, 0.1),
            90.0,
        );
        // Tournée de 90° : longue selon Z.
        assert!((ground_height_3d(&world, Vec3::new(0.0, 3.0, 1.5)).unwrap() - 1.0).abs() < 1e-4);
        assert!(ground_height_3d(&world, Vec3::new(1.5, 3.0, 0.0)).is_none());
    }
}
