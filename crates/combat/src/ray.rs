//! Rayon contre boîte alignée (méthode des « slabs »).

use glam::Vec2;
use se_physics::Aabb;

/// Distance `t` (en fraction de `dir`, dans `[0, 1]`) à laquelle le segment
/// `origin → origin + dir` entre dans `aabb`, ou `None` s'il la manque.
/// Un segment qui part de l'intérieur touche à `t = 0`.
#[must_use]
pub fn ray_aabb(origin: Vec2, dir: Vec2, aabb: &Aabb) -> Option<f32> {
    let mut t_min = 0.0f32;
    let mut t_max = 1.0f32;
    for axis in 0..2 {
        let (o, d, lo, hi) = (origin[axis], dir[axis], aabb.min[axis], aabb.max[axis]);
        if d.abs() < 1e-9 {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let (mut t0, mut t1) = ((lo - o) / d, (hi - o) / d);
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        t_min = t_min.max(t0);
        t_max = t_max.min(t1);
        if t_min > t_max {
            return None;
        }
    }
    Some(t_min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_and_misses() {
        let b = Aabb::from_center(Vec2::new(5.0, 0.0), Vec2::splat(0.5));
        let t = ray_aabb(Vec2::ZERO, Vec2::new(10.0, 0.0), &b).unwrap();
        assert!((t - 0.45).abs() < 1e-6);
        assert!(ray_aabb(Vec2::ZERO, Vec2::new(10.0, 2.0), &b).is_none());
        assert!(
            ray_aabb(Vec2::ZERO, Vec2::new(4.0, 0.0), &b).is_none(),
            "trop court"
        );
        assert_eq!(
            ray_aabb(Vec2::new(5.0, 0.2), Vec2::new(0.0, 3.0), &b),
            Some(0.0)
        );
        assert!(ray_aabb(Vec2::new(0.0, 0.6), Vec2::new(10.0, 0.0), &b).is_none());
    }
}
