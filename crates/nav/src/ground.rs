//! Le sol vu par la navigation et le placement : hauteur, pente, zones interdites.
//!
//! Le terrain (phase 26, futur `se_terrain`) implémentera [`Ground`] ; en attendant,
//! [`FlatGround`] (sol plat) et [`HeightGrid`] (grille de hauteurs) suffisent.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Sol interrogé en `(x, z)` (Y vers le haut, mètres). Doit être déterministe.
pub trait Ground: Send + Sync {
    /// Hauteur du sol en `(x, z)`.
    fn height(&self, x: f32, z: f32) -> f32;

    /// `true` si l'endroit est interdit aux piétons et à la végétation (eau, lave, vide…).
    fn is_blocked(&self, _x: f32, _z: f32) -> bool {
        false
    }

    /// `true` si l'usure du terrain (`TerrainWear`) s'ajoute à ce sol.
    fn follows_wear(&self) -> bool {
        false
    }

    /// Comme [`Self::is_blocked`], le sol étant monté de `rise` mètres (négatif : creusé).
    fn is_blocked_raised(&self, x: f32, z: f32, _rise: f32) -> bool {
        self.is_blocked(x, z)
    }

    /// Normale du sol (par défaut : différences finies sur 0,5 m).
    fn normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        let dx = self.height(x + e, z) - self.height(x - e, z);
        let dz = self.height(x, z + e) - self.height(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize_or(Vec3::Y)
    }

    /// Pente en degrés (0 = plat, 90 = falaise).
    fn slope_degrees(&self, x: f32, z: f32) -> f32 {
        self.normal(x, z).y.clamp(-1.0, 1.0).acos().to_degrees()
    }
}

/// Sol plat à une hauteur donnée, avec des zones interdites rectangulaires facultatives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct FlatGround {
    /// Hauteur du sol.
    #[serde(default)]
    pub height: f32,
    /// Rectangles interdits `[min_x, min_z, max_x, max_z]` (bassins, rivières…).
    #[serde(default)]
    pub blocked: Vec<[f32; 4]>,
}

impl FlatGround {
    /// Sol plat à la hauteur `height`.
    #[must_use]
    pub fn new(height: f32) -> Self {
        Self {
            height,
            blocked: Vec::new(),
        }
    }
}

impl Ground for FlatGround {
    fn height(&self, _x: f32, _z: f32) -> f32 {
        self.height
    }

    fn is_blocked(&self, x: f32, z: f32) -> bool {
        self.blocked
            .iter()
            .any(|r| x >= r[0] && x <= r[2] && z >= r[1] && z <= r[3])
    }

    fn normal(&self, _x: f32, _z: f32) -> Vec3 {
        Vec3::Y
    }
}

/// Grille de hauteurs (interpolation bilinéaire) avec un niveau d'eau facultatif.
///
/// Hors de la grille, la hauteur du bord le plus proche est utilisée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeightGrid {
    /// Coin `(x, z)` de l'échantillon `[0, 0]`.
    pub origin: Vec2,
    /// Distance entre deux échantillons (m).
    pub spacing: f32,
    /// Nombre d'échantillons en X.
    pub width: usize,
    /// Nombre d'échantillons en Z.
    pub depth: usize,
    /// Hauteurs, ligne par ligne (`z * width + x`).
    pub heights: Vec<f32>,
    /// Sous ce niveau, le sol est de l'eau (interdit).
    #[serde(default)]
    pub water_level: Option<f32>,
}

impl HeightGrid {
    /// Grille `width × depth` remplie par `f(x, z)` (coordonnées monde).
    #[must_use]
    pub fn from_fn(
        origin: Vec2,
        spacing: f32,
        width: usize,
        depth: usize,
        f: impl Fn(f32, f32) -> f32,
    ) -> Self {
        let mut heights = Vec::with_capacity(width * depth);
        for j in 0..depth {
            for i in 0..width {
                heights.push(f(
                    origin.x + i as f32 * spacing,
                    origin.y + j as f32 * spacing,
                ));
            }
        }
        Self {
            origin,
            spacing,
            width,
            depth,
            heights,
            water_level: None,
        }
    }

    fn sample(&self, i: usize, j: usize) -> f32 {
        self.heights
            .get(j.min(self.depth.saturating_sub(1)) * self.width + i.min(self.width - 1))
            .copied()
            .unwrap_or(0.0)
    }
}

impl Ground for HeightGrid {
    fn height(&self, x: f32, z: f32) -> f32 {
        if self.width == 0 || self.depth == 0 || self.spacing <= 0.0 {
            return 0.0;
        }
        let fx = ((x - self.origin.x) / self.spacing).clamp(0.0, (self.width - 1) as f32);
        let fz = ((z - self.origin.y) / self.spacing).clamp(0.0, (self.depth - 1) as f32);
        let (i, j) = (fx.floor() as usize, fz.floor() as usize);
        let (tx, tz) = (fx - i as f32, fz - j as f32);
        let a = self.sample(i, j) * (1.0 - tx) + self.sample(i + 1, j) * tx;
        let b = self.sample(i, j + 1) * (1.0 - tx) + self.sample(i + 1, j + 1) * tx;
        a * (1.0 - tz) + b * tz
    }

    fn is_blocked(&self, x: f32, z: f32) -> bool {
        self.water_level.is_some_and(|w| self.height(x, z) < w)
    }
}

/// Profondeur d'eau que l'on traverse à pied (m) : à mi-cuisse.
const FORD: f32 = 0.5;

/// Le terrain de la phase 26 sert directement de sol aux PNJ : l'eau et les trous
/// (entrées de grottes) sont infranchissables.
impl Ground for se_terrain::Terrain {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.height_at(x, z)
    }

    fn is_blocked(&self, x: f32, z: f32) -> bool {
        self.is_blocked_raised(x, z, 0.0)
    }

    fn follows_wear(&self) -> bool {
        true
    }

    fn is_blocked_raised(&self, x: f32, z: f32, rise: f32) -> bool {
        // Une rivière née du relief a des gués : on y passe tant que l'eau reste basse.
        let ground = self.height_at(x, z) + rise;
        ground < self.water_level
            || self.bed_water_at(x, z).is_some_and(|w| w - ground > FORD)
            || self.still_water_at(x, z).is_some_and(|w| w > ground)
            || self.is_hole(x, z)
    }

    fn normal(&self, x: f32, z: f32) -> Vec3 {
        self.normal_at(x, z)
    }
}

/// Le relief volumique de la phase 83, vu à l'altitude de l'agent : sous une arche, le sol
/// du passage. Les trous (aucun sol) et l'eau sont infranchissables.
impl Ground for se_terrain::ReliefView {
    fn height(&self, x: f32, z: f32) -> f32 {
        se_terrain::ReliefView::height(self, x, z)
    }

    fn is_blocked(&self, x: f32, z: f32) -> bool {
        match self.ground(x, z) {
            None => true,
            Some(h) => self.relief.water_level.is_some_and(|w| h < w),
        }
    }

    fn follows_wear(&self) -> bool {
        true
    }

    fn is_blocked_raised(&self, x: f32, z: f32, rise: f32) -> bool {
        match self.ground(x, z) {
            None => true,
            Some(h) => self.relief.water_level.is_some_and(|w| h + rise < w),
        }
    }

    fn normal(&self, x: f32, z: f32) -> Vec3 {
        se_terrain::ReliefView::normal(self, x, z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_ground_is_flat_and_blocks_rectangles() {
        let g = FlatGround {
            height: 2.0,
            blocked: vec![[0.0, 0.0, 10.0, 5.0]],
        };
        assert_eq!(g.height(100.0, -3.0), 2.0);
        assert!(g.slope_degrees(1.0, 1.0) < 1e-3);
        assert!(g.is_blocked(5.0, 2.0));
        assert!(!g.is_blocked(5.0, 6.0));
    }

    #[test]
    fn height_grid_interpolates_slope_and_water() {
        // Rampe : y = x (pente 45°), eau sous y = 1.
        let mut g = HeightGrid::from_fn(Vec2::ZERO, 1.0, 11, 11, |x, _| x);
        g.water_level = Some(1.0);
        assert!((g.height(2.5, 3.3) - 2.5).abs() < 1e-5);
        assert!((g.slope_degrees(5.0, 5.0) - 45.0).abs() < 0.5);
        assert!(g.is_blocked(0.5, 4.0));
        assert!(!g.is_blocked(3.0, 4.0));
        // Hors grille : bord le plus proche.
        assert!((g.height(-5.0, 0.0)).abs() < 1e-5);
    }

    #[test]
    fn terrain_is_nav_ground() {
        let mut t = se_terrain::Terrain::flat("t", Vec2::splat(64.0), 1.0, 3.0).expect("terrain");
        assert!((Ground::height(&t, 1.0, 2.0) - 3.0).abs() < 1e-4);
        assert!(!t.is_blocked(0.0, 0.0));
        t.water_level = 10.0;
        assert!(t.is_blocked(0.0, 0.0), "sous l'eau = bloqué");
    }

    #[test]
    fn relief_view_is_nav_ground() {
        let mut r = se_terrain::Relief::flat(
            "r",
            Vec3::new(-32.0, -8.0, -32.0),
            Vec3::new(32.0, 24.0, 32.0),
            1.0,
            16,
            0.0,
        )
        .expect("relief");
        // Surplomb au-dessus de l'origine.
        r.sculpt(se_terrain::SculptOp {
            mode: se_terrain::SculptMode::Add,
            shape: se_terrain::Shape::Box {
                center: [0.0, 8.0, 0.0],
                half_size: [6.0, 1.5, 6.0],
                yaw_degrees: 0.0,
            },
            smooth: 0.0,
        })
        .expect("surplomb");
        let view = se_terrain::ReliefView::new(std::sync::Arc::new(r), 0.0);
        assert!(
            Ground::height(&view, 0.0, 0.0).abs() < 0.1,
            "sol sous le surplomb"
        );
        assert!(!Ground::is_blocked(&view, 0.0, 0.0));
        assert!(Ground::is_blocked(&view, 100.0, 0.0), "hors région");
        assert!(Ground::normal(&view, 0.0, 0.0).y > 0.9);
    }
}
