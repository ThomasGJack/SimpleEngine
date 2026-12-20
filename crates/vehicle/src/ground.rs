//! Sol vu par les véhicules : hauteur, normale, eau.
//!
//! Le trait [`Ground`] est volontairement minimal pour être branché plus tard sur le terrain
//! de la phase 26 (`se_terrain` : heightmap, rivières) et sur le streaming de monde de la
//! phase 27, sans que ce crate en dépende. [`SimpleGround`] (plat ou collines, avec des
//! lacs rectangulaires) sert aux tests, aux bots et au serveur tant que le terrain n'existe pas.
//!
//! **Déterminisme** : serveur et clients doivent utiliser le même sol, et une implémentation
//! doit être une fonction pure de (x, z) — c'est elle que la prédiction rejoue.

use std::sync::Arc;

use bevy_ecs::resource::Resource;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Sol interrogé par la physique des véhicules (coordonnées monde, Y vers le haut).
pub trait Ground: Send + Sync {
    /// Hauteur du sol (fond de l'eau compris) en (x, z).
    fn height(&self, x: f32, z: f32) -> f32;

    /// Normale unitaire du sol en (x, z). Par défaut : différences finies sur 0,5 m.
    fn normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        let dx = self.height(x + e, z) - self.height(x - e, z);
        let dz = self.height(x, z + e) - self.height(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize_or(Vec3::Y)
    }

    /// Niveau de la surface de l'eau en (x, z), `None` s'il n'y a pas d'eau. L'eau est
    /// profonde de `niveau - height(x, z)` (rien si négatif).
    fn water_level(&self, x: f32, z: f32) -> Option<f32>;
}

/// Lac rectangulaire (aligné sur les axes) : fond plat à `level - depth`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lake {
    /// Coin minimal (x, z).
    pub min: Vec2,
    /// Coin maximal (x, z).
    pub max: Vec2,
    /// Niveau de l'eau (m).
    pub level: f32,
    /// Profondeur (m).
    pub depth: f32,
}

impl Lake {
    fn contains(&self, x: f32, z: f32) -> bool {
        x >= self.min.x && x <= self.max.x && z >= self.min.y && z <= self.max.y
    }
}

/// Sol de test : plan à `base`, collines sinusoïdales optionnelles, lacs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SimpleGround {
    /// Hauteur du plan (m).
    pub base: f32,
    /// Amplitude des collines (m) ; 0 = plat.
    #[serde(default)]
    pub hill_height: f32,
    /// Longueur d'onde des collines (m).
    #[serde(default = "default_wavelength")]
    pub hill_wavelength: f32,
    /// Lacs (prioritaires sur les collines).
    #[serde(default)]
    pub lakes: Vec<Lake>,
}

fn default_wavelength() -> f32 {
    80.0
}

impl SimpleGround {
    /// Sol plat à la hauteur 0, sans eau.
    #[must_use]
    pub fn flat() -> Self {
        Self {
            hill_wavelength: default_wavelength(),
            ..Self::default()
        }
    }

    /// Ajoute un lac.
    #[must_use]
    pub fn with_lake(mut self, lake: Lake) -> Self {
        self.lakes.push(lake);
        self
    }

    /// Ajoute des collines.
    #[must_use]
    pub fn with_hills(mut self, height: f32, wavelength: f32) -> Self {
        self.hill_height = height;
        self.hill_wavelength = wavelength.max(1.0);
        self
    }

    fn lake_at(&self, x: f32, z: f32) -> Option<&Lake> {
        self.lakes.iter().find(|l| l.contains(x, z))
    }

    fn hills(&self, x: f32, z: f32) -> f32 {
        if self.hill_height == 0.0 {
            return 0.0;
        }
        let k = std::f32::consts::TAU / self.hill_wavelength;
        self.hill_height * (x * k).sin() * (z * k).cos()
    }
}

impl Ground for SimpleGround {
    fn height(&self, x: f32, z: f32) -> f32 {
        match self.lake_at(x, z) {
            Some(lake) => lake.level - lake.depth,
            None => self.base + self.hills(x, z),
        }
    }

    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        self.lake_at(x, z).map(|l| l.level)
    }
}

/// Sol partagé du monde (ressource ECS) : le même côté serveur et côté client.
#[derive(Resource, Clone)]
pub struct GroundResource(pub Arc<dyn Ground>);

impl GroundResource {
    /// Enveloppe un sol.
    #[must_use]
    pub fn new(ground: impl Ground + 'static) -> Self {
        Self(Arc::new(ground))
    }
}

impl Default for GroundResource {
    fn default() -> Self {
        Self::new(SimpleGround::flat())
    }
}

impl std::fmt::Debug for GroundResource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GroundResource(..)")
    }
}

/// Profondeur d'eau en (x, z) (0 si pas d'eau).
#[must_use]
pub fn water_depth(ground: &dyn Ground, x: f32, z: f32) -> f32 {
    ground
        .water_level(x, z)
        .map_or(0.0, |level| (level - ground.height(x, z)).max(0.0))
}

/// Le terrain de la phase 26 sert directement de sol aux véhicules (bateaux compris).
impl Ground for se_terrain::Terrain {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.height_at(x, z)
    }

    fn normal(&self, x: f32, z: f32) -> Vec3 {
        self.normal_at(x, z)
    }

    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        self.water_surface_at(x, z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lake_and_hills() {
        let g = SimpleGround::flat().with_hills(2.0, 40.0).with_lake(Lake {
            min: Vec2::new(100.0, 100.0),
            max: Vec2::new(200.0, 200.0),
            level: 0.0,
            depth: 3.0,
        });
        assert_eq!(g.height(150.0, 150.0), -3.0);
        assert_eq!(g.water_level(150.0, 150.0), Some(0.0));
        assert!((water_depth(&g, 150.0, 150.0) - 3.0).abs() < 1e-6);
        assert_eq!(g.water_level(0.0, 0.0), None);
        assert!(g.height(10.0, 0.0).abs() > 1.0, "colline");
        let n = SimpleGround::flat().normal(3.0, 4.0);
        assert!((n - Vec3::Y).length() < 1e-6);
        let tilted = g.normal(0.0, 0.0);
        assert!(tilted.x < -0.1, "pente montante vers +X : {tilted}");
    }

    #[test]
    fn terrain_is_vehicle_ground() {
        let mut t = se_terrain::Terrain::flat("t", Vec2::splat(64.0), 1.0, 3.0).expect("terrain");
        assert!((Ground::height(&t, 1.0, 2.0) - 3.0).abs() < 1e-4);
        assert_eq!(t.water_level(0.0, 0.0), None);
        t.water_level = 4.5;
        assert_eq!(Ground::water_level(&t, 0.0, 0.0), Some(4.5));
    }
}
