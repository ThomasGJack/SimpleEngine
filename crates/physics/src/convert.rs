//! Passage entre les nombres du moteur (simple précision) et ceux de rapier 3D (double
//! précision, phase 113 : même précision à 100 km du centre du monde qu'au centre).

use glam::{DVec3, Quat, Vec3};
use rapier3d::prelude as rp;
use se_ecs::Transform3d;

/// Vecteur du moteur, pour rapier.
#[must_use]
pub fn v(x: Vec3) -> rp::Vector {
    rp::Vector::new(x.x.into(), x.y.into(), x.z.into())
}

/// Vecteur de rapier, arrondi : vitesses, normales, tailles.
#[must_use]
pub fn from_v(x: rp::Vector) -> Vec3 {
    Vec3::new(x.x as f32, x.y as f32, x.z as f32)
}

/// Nombre de rapier ramené à celui du moteur.
#[must_use]
pub fn single(x: impl Into<f64>) -> f32 {
    x.into() as f32
}

/// Position exacte du monde, pour rapier.
#[must_use]
pub fn exact(p: DVec3) -> rp::Vector {
    rp::Vector::new(p.x, p.y, p.z)
}

/// Position de rapier, sans arrondi.
#[must_use]
pub fn from_exact(p: rp::Vector) -> DVec3 {
    DVec3::new(p.x, p.y, p.z)
}

/// Pose à une position simple.
#[must_use]
pub fn pose_of(translation: Vec3, q: Quat) -> rp::Pose {
    pose_at(translation.as_dvec3(), q)
}

/// Pose à une position exacte.
#[must_use]
pub fn pose_at(place: DVec3, q: Quat) -> rp::Pose {
    rp::Pose::from_parts(exact(place), rotation(q))
}

/// Rotation du moteur, pour rapier.
#[must_use]
pub fn rotation(q: Quat) -> rp::Rotation {
    rp::Rotation::from_xyzw(q.x.into(), q.y.into(), q.z.into(), q.w.into())
}

/// Rotation de rapier, arrondie.
#[must_use]
pub fn from_q(q: rp::Rotation) -> Quat {
    Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32)
}

/// Pose exacte d'une entité.
#[must_use]
pub fn pose(t: &Transform3d) -> rp::Pose {
    pose_at(t.position(), t.quat())
}
