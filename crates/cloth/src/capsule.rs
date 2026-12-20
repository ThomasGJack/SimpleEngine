//! Collisions avec le corps : capsules attachées aux os (segment + rayon).

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Capsule de collision, dans le repère du monde.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Capsule {
    /// Première extrémité du segment.
    pub a: Vec3,
    /// Seconde extrémité.
    pub b: Vec3,
    /// Rayon (m).
    pub radius: f32,
}

impl Capsule {
    /// Point du segment le plus proche de `p`.
    #[must_use]
    pub fn closest(&self, p: Vec3) -> Vec3 {
        let ab = self.b - self.a;
        let len2 = ab.length_squared();
        let t = if len2 > 0.0 {
            ((p - self.a).dot(ab) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.a + ab * t
    }

    /// Distance signée à la surface (négative = à l'intérieur).
    #[must_use]
    pub fn distance(&self, p: Vec3) -> f32 {
        (p - self.closest(p)).length() - self.radius
    }

    /// Repousse `p` hors de la capsule gonflée de `margin`.
    #[must_use]
    pub fn push_out(&self, p: Vec3, margin: f32) -> Vec3 {
        let c = self.closest(p);
        let d = p - c;
        let len = d.length();
        let r = self.radius + margin;
        if len >= r {
            return p;
        }
        let n = if len > 1e-9 { d / len } else { Vec3::Z };
        c + n * r
    }
}

/// Nombre maximal de capsules par tissu.
pub const MAX_CAPSULES: usize = 16;
