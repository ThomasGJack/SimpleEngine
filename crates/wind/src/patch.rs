//! Vent autour de la caméra, échantillonné pour le rendu : herbe, arbres et pluie lisent la même
//! grille, donc penchent du même côté au même moment.
//!
//! Ce qui ne bouge pas (vent moyen, abris, sources) est gardé d'une image à l'autre ; seules les
//! rafales sont recalculées.

use bevy_ecs::resource::Resource;
use glam::{Vec2, Vec3};

use crate::field::{Steady, Still, WindField};

/// Une couche : `SIDE` × `SIDE` cellules centrées sur la caméra.
#[derive(Debug, Clone)]
struct Layer<const SIDE: usize> {
    /// Taille d'une cellule (m).
    cell: f32,
    /// Hauteur au-dessus du sol (m).
    height: f32,
    /// Cellule du centre.
    origin: Option<[i32; 2]>,
    still: Vec<Still>,
    wind: Vec<[f32; 2]>,
}

impl<const SIDE: usize> Layer<SIDE> {
    fn new(cell: f32, height: f32) -> Self {
        Self {
            cell,
            height,
            origin: None,
            still: vec![Still::default(); SIDE * SIDE],
            wind: vec![[0.0; 2]; SIDE * SIDE],
        }
    }

    fn update(&mut self, field: &WindField, eye: Vec3, steady: bool) {
        let half = (SIDE / 2) as i32;
        let origin = [eye.x, eye.z].map(|x| (x / self.cell).round() as i32);
        let old = self.origin.filter(|_| steady);
        if old != Some(origin) {
            // La caméra avance : les cellules communes glissent, le bord se calcule.
            let kept = old.map(|old| {
                (
                    std::mem::take(&mut self.still),
                    [origin[0] - old[0], origin[1] - old[1]],
                )
            });
            self.still.clear();
            for j in 0..SIDE as i32 {
                for i in 0..SIDE as i32 {
                    let inside = 0..SIDE as i32;
                    let known = kept.as_ref().and_then(|(still, [dx, dz])| {
                        let (x, z) = (i.checked_add(*dx)?, j.checked_add(*dz)?);
                        (inside.contains(&x) && inside.contains(&z))
                            .then(|| still[z as usize * SIDE + x as usize])
                    });
                    self.still.push(known.unwrap_or_else(|| {
                        let x = (origin[0] + i - half) as f32 * self.cell;
                        let z = (origin[1] + j - half) as f32 * self.cell;
                        let ground = field.ground_at(Vec3::new(x, eye.y, z));
                        field.still(Vec3::new(x, ground + self.height, z))
                    }));
                }
            }
            self.origin = Some(origin);
        }
        for (wind, still) in self.wind.iter_mut().zip(&self.still) {
            let v = field.gusty(still);
            *wind = [v.x, v.z];
        }
    }

    fn center(&self) -> Vec2 {
        let [x, z] = self.origin.unwrap_or_default();
        Vec2::new(x as f32, z as f32) * self.cell
    }
}

/// Vent autour d'un point de vue, à deux hauteurs.
#[derive(Resource, Debug, Clone)]
pub struct WindPatch {
    low: Layer<{ Self::LOW_SIDE }>,
    high: Layer<{ Self::HIGH_SIDE }>,
    steady: Option<Steady>,
}

impl Default for WindPatch {
    fn default() -> Self {
        Self {
            low: Layer::new(Self::LOW_CELL, Self::LOW_HEIGHT),
            high: Layer::new(Self::HIGH_CELL, Self::HIGH_HEIGHT),
            steady: None,
        }
    }
}

impl WindPatch {
    /// Côté de la couche basse, en cellules.
    pub const LOW_SIDE: usize = 48;
    /// Côté de la couche haute, en cellules.
    pub const HIGH_SIDE: usize = 32;
    /// Cellule de la couche basse (m) : un mur y fait de l'ombre.
    pub const LOW_CELL: f32 = 2.0;
    /// Cellule de la couche haute (m).
    pub const HIGH_CELL: f32 = 16.0;
    /// Hauteur de la couche basse au-dessus du sol (m).
    pub const LOW_HEIGHT: f32 = 1.0;
    /// Hauteur de la couche haute au-dessus du sol (m).
    pub const HIGH_HEIGHT: f32 = 8.0;

    /// Refait la grille autour de `eye`.
    pub fn update(&mut self, field: &WindField, eye: Vec3) {
        if !eye.is_finite() || eye.abs().max_element() > 1e7 {
            return;
        }
        let field = &field.near(eye, 400.0);
        let steady = field.steady();
        let same = steady.is_some() && self.steady == steady;
        self.low.update(field, eye, same);
        self.high.update(field, eye, same);
        self.steady = steady;
    }

    /// Vent (X, Z) en m/s près du sol, ligne par ligne vers +Z, et centre de la grille.
    #[must_use]
    pub fn low(&self) -> (Vec2, &[[f32; 2]]) {
        (self.low.center(), &self.low.wind)
    }

    /// Vent (X, Z) en m/s à hauteur des arbres, et centre de la grille.
    #[must_use]
    pub fn high(&self) -> (Vec2, &[[f32; 2]]) {
        (self.high.center(), &self.high.wind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::Ambient;
    use std::sync::Arc;

    fn field(drift: f32) -> WindField {
        let ambient = Ambient {
            wind: Vec2::new(9.0, 3.0),
            gusts: 1.0,
            roughness: 0.05,
            drift: [drift, 0.0],
        };
        WindField::new(ambient, 0.0, None, None, Arc::default(), Arc::default())
    }

    #[test]
    fn a_moving_camera_reads_the_same_wind_as_the_field() {
        let mut patch = WindPatch::default();
        for (n, x) in [0.0, 3.0, 40.0, 900.0, 895.0].into_iter().enumerate() {
            let field = field(n as f32 * 7.0);
            patch.update(&field, Vec3::new(x, 2.0, -x));
            let (center, wind) = patch.low();
            for (i, j) in [(0, 0), (47, 10), (24, 24), (5, 47)] {
                let p = Vec3::new(
                    center.x + (i as f32 - 24.0) * WindPatch::LOW_CELL,
                    WindPatch::LOW_HEIGHT,
                    center.y + (j as f32 - 24.0) * WindPatch::LOW_CELL,
                );
                let v = field.at(p);
                let [a, b] = wind[j * 48 + i];
                assert!(Vec2::new(v.x - a, v.z - b).length() < 1e-4, "{p}");
            }
        }
    }
}
