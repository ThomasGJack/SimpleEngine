//! Phase 127 : où poser la main sur un objet.

use glam::Vec3;

use crate::ColliderShape3d;

/// Point de la surface de `shape` (à l'échelle `scale` de son entité, comme dans la physique)
/// le plus proche de `from`, et sa direction sortante. Tout est en mètres, dans les axes de la
/// forme. `from` à l'intérieur : la face la plus proche.
#[must_use]
pub fn touch_point(shape: &ColliderShape3d, scale: Vec3, from: Vec3) -> (Vec3, Vec3) {
    let scale = scale.abs();
    let round = |center: Vec3, radius: f32| {
        let normal = (from - center).try_normalize().unwrap_or(Vec3::Y);
        (center + normal * radius, normal)
    };
    match *shape {
        ColliderShape3d::Box { half_extents } => {
            let h = half_extents * scale;
            let clamped = from.clamp(-h, h);
            // Face la plus proche : celle dont `from` dépasse le plus (ou s'éloigne le moins).
            let out = from.abs() - h;
            let axis = if out.x >= out.y && out.x >= out.z {
                0
            } else if out.z >= out.y {
                2
            } else {
                1
            };
            let sign = if from[axis] < 0.0 { -1.0 } else { 1.0 };
            let mut point = clamped;
            point[axis] = h[axis] * sign;
            let mut normal = Vec3::ZERO;
            normal[axis] = sign;
            (point, normal)
        }
        ColliderShape3d::Sphere { radius } => round(Vec3::ZERO, radius * scale.max_element()),
        ColliderShape3d::Capsule {
            half_height,
            radius,
        } => round(Vec3::Y * from.y.clamp(-half_height, half_height), radius),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_face_and_round_shapes() {
        let table = ColliderShape3d::Box {
            half_extents: Vec3::new(1.0, 0.4, 0.5),
        };
        let (p, n) = touch_point(&table, Vec3::ONE, Vec3::new(0.2, 0.9, 0.6));
        assert_eq!((p, n), (Vec3::new(0.2, 0.4, 0.5), Vec3::Y));
        let (p, n) = touch_point(&table, Vec3::ONE, Vec3::new(0.2, 0.1, 2.0));
        assert_eq!((p, n), (Vec3::new(0.2, 0.1, 0.5), Vec3::Z));
        let (p, n) = touch_point(
            &ColliderShape3d::Sphere { radius: 0.25 },
            Vec3::splat(2.0),
            Vec3::X * 3.0,
        );
        assert_eq!((p, n), (Vec3::X * 0.5, Vec3::X));
    }
}
