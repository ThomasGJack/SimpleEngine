//! Empreintes au sol des obstacles (bâtiments, rochers, constructions des joueurs).

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Forme d'un obstacle dans le plan XZ, autour du centre de son entité.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ObstacleShape {
    /// Rectangle : demi-largeurs `[x, z]` en mètres (tourné avec le lacet de l'entité).
    Box {
        /// Demi-largeurs en X et Z.
        half_extents: [f32; 2],
    },
    /// Disque de rayon donné.
    Circle {
        /// Rayon en mètres.
        radius: f32,
    },
}

/// Obstacle placé dans le monde (plan XZ ; `Vec2::y` = Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footprint {
    /// Centre `(x, z)`.
    pub center: Vec2,
    /// Forme (demi-largeurs déjà multipliées par l'échelle).
    pub shape: ObstacleShape,
    /// Lacet en radians (rotation autour de Y).
    pub yaw: f32,
    /// Bas et haut de l'obstacle (m) ; `None` : il bloque tous les étages.
    pub vertical: Option<[f32; 2]>,
}

impl Footprint {
    /// Rectangle aligné sur les axes.
    #[must_use]
    pub fn rect(center: Vec2, half: Vec2) -> Self {
        Self {
            center,
            shape: ObstacleShape::Box {
                half_extents: [half.x, half.y],
            },
            yaw: 0.0,
            vertical: None,
        }
    }

    /// `true` si l'obstacle gêne un agent haut de `tall` debout à la hauteur `y`, qui
    /// enjambe `step` mètres.
    #[must_use]
    pub fn blocks_height(&self, y: f32, tall: f32, step: f32) -> bool {
        self.vertical
            .is_none_or(|[low, high]| low < y + tall && high > y + step)
    }

    /// `true` si `p` est dans la forme agrandie de `inflate` mètres.
    #[must_use]
    pub fn contains(&self, p: Vec2, inflate: f32) -> bool {
        let d = p - self.center;
        match self.shape {
            ObstacleShape::Circle { radius } => d.length_squared() <= (radius + inflate).powi(2),
            ObstacleShape::Box { half_extents } => {
                let (s, c) = self.yaw.sin_cos();
                // Rotation inverse autour de Y (convention glam : x' = x cos + z sin).
                let lx = d.x * c - d.y * s;
                let lz = d.x * s + d.y * c;
                lx.abs() <= half_extents[0] + inflate && lz.abs() <= half_extents[1] + inflate
            }
        }
    }

    /// Boîte englobante `(min, max)` de la forme agrandie.
    #[must_use]
    pub fn aabb(&self, inflate: f32) -> (Vec2, Vec2) {
        let half = match self.shape {
            ObstacleShape::Circle { radius } => Vec2::splat(radius),
            ObstacleShape::Box { half_extents } => {
                let (s, c) = self.yaw.sin_cos();
                let (hx, hz) = (half_extents[0], half_extents[1]);
                Vec2::new(hx * c.abs() + hz * s.abs(), hx * s.abs() + hz * c.abs())
            }
        } + Vec2::splat(inflate);
        (self.center - half, self.center + half)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_and_circle_containment_with_rotation() {
        let b = Footprint::rect(Vec2::new(10.0, 0.0), Vec2::new(2.0, 1.0));
        assert!(b.contains(Vec2::new(11.9, 0.9), 0.0));
        assert!(!b.contains(Vec2::new(12.5, 0.0), 0.0));
        assert!(b.contains(Vec2::new(12.5, 0.0), 0.6));
        let rotated = Footprint {
            yaw: std::f32::consts::FRAC_PI_2,
            ..b
        };
        assert!(rotated.contains(Vec2::new(10.0, 1.9), 0.0));
        assert!(!rotated.contains(Vec2::new(11.9, 0.0), 0.0));
        let (min, max) = rotated.aabb(0.0);
        assert!((min - Vec2::new(9.0, -2.0)).length() < 1e-4, "{min}");
        assert!((max - Vec2::new(11.0, 2.0)).length() < 1e-4, "{max}");
        let c = Footprint {
            center: Vec2::ZERO,
            shape: ObstacleShape::Circle { radius: 1.0 },
            yaw: 0.0,
            vertical: None,
        };
        assert!(c.contains(Vec2::new(0.7, 0.7), 0.0));
        assert!(!c.contains(Vec2::new(0.8, 0.8), 0.0));
    }
}
