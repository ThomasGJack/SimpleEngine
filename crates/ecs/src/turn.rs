//! Angles d'Euler d'un `Transform3d` ↔ quaternion, au bit près sur toutes les machines.
//!
//! Mêmes formules que `glam` (Shoemake, 1994), mais avec les sinus de `libm` : ceux du système
//! changent au dernier bit entre Windows et Linux, et un éboulis calculé par la physique
//! finissait autrement d'un ordinateur à l'autre.

use glam::{Mat3, Quat, Vec3};

/// Degrés autour de Y, puis X, puis Z (rangés en X, Y, Z) → quaternion.
#[must_use]
pub fn quat_from_degrees(degrees: Vec3) -> Quat {
    let half = |angle: f32| libm::sincosf(angle.to_radians() * 0.5);
    let (sy, cy) = half(degrees.y);
    let (sx, cx) = half(degrees.x);
    let (sz, cz) = half(degrees.z);
    let (cc, cs, sc, ss) = (cy * cz, cy * sz, sy * cz, sy * sz);
    Quat::from_xyzw(
        cx * ss + sx * cc,
        cx * sc - sx * cs,
        cx * cs - sx * sc,
        cx * cc + sx * ss,
    )
}

/// Quaternion → degrés, dans la convention de [`quat_from_degrees`].
#[must_use]
pub fn degrees_from_quat(q: Quat) -> Vec3 {
    let [a, b, c] = Mat3::from_quat(q).to_cols_array_2d();
    let flat = (b[1] * b[1] + a[1] * a[1]).sqrt();
    let pitch = libm::atan2f(-c[1], flat);
    // Le nez droit en l'air ou en bas : lacet et roulis tournent autour du même axe.
    let (yaw, roll) = if flat > 16.0 * f32::EPSILON {
        (libm::atan2f(c[0], c[2]), libm::atan2f(a[1], b[1]))
    } else {
        (libm::atan2f(-a[2], a[0]), 0.0)
    };
    Vec3::new(pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::EulerRot;

    #[test]
    fn the_same_turns_as_glam() {
        for k in 0..4000 {
            let f = k as f32;
            let d = Vec3::new(
                (f * 7.31) % 178.0 - 89.0,
                (f * 53.7) % 358.0 - 179.0,
                (f * 91.1) % 358.0 - 179.0,
            );
            let q = quat_from_degrees(d);
            let r = d.map(f32::to_radians);
            let usual = Quat::from_euler(EulerRot::YXZ, r.y, r.x, r.z);
            assert!(q.abs_diff_eq(usual, 1e-6), "{d} : {q} {usual}");
            let back = degrees_from_quat(q);
            assert!(
                quat_from_degrees(back).dot(q).abs() > 0.999_999,
                "{d} {back}"
            );
            let (y, x, z) = q.to_euler(EulerRot::YXZ);
            let usual = Vec3::new(x, y, z).map(f32::to_degrees);
            assert!(back.abs_diff_eq(usual, 1e-3), "{back} {usual}");
        }
        assert!((degrees_from_quat(quat_from_degrees(Vec3::X * 90.0)).x - 90.0).abs() < 0.05);
    }
}
