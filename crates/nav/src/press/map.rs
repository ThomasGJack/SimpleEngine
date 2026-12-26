//! Carte de la foule : densité et pression par mètre carré, maintenant et au pire.
//!
//! Le créateur y voit où son stade ou sa salle coince. Ce sont des repères de jeu, pas un
//! calcul de sécurité.

use std::collections::BTreeMap;

use glam::Vec2;
use se_ecs::prelude::{Resource, World};
use serde::{Deserialize, Serialize};

use super::person::PressState;
use super::place::PressWorld;
use super::step::Row;

/// Hauteur d'une tranche d'étage (m).
const FLOOR_M: f32 = 2.5;
/// Ticks entre deux relevés, et temps de lissage (s).
const EVERY: u64 = 4;
const SMOOTH_S: f32 = 1.0;
/// Densités (personnes par m²) à partir desquelles une foule est serrée, puis dangereuse : on
/// ne choisit plus où l'on va vers 5 par m² (Fruin, 1993 ; Still, 2000).
const DENSE: f32 = 2.5;
const RISKY: f32 = 5.0;
/// Pression (N/m) à partir de laquelle la foule fait mal (Helbing et al., 2000), et la moitié.
const PRESSED: f32 = 800.0;
const HARMFUL: f32 = 1600.0;

/// Danger d'un mètre carré.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PressLevel {
    /// On circule.
    #[default]
    Free,
    /// Serré : on avance au pas.
    Dense,
    /// Dangereux : on ne choisit plus où l'on va, ou la pression monte.
    Risky,
    /// La pression blesse.
    Harmful,
}

/// Un mètre carré de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct PressSpot {
    /// Coin de la case (m, coordonnées du monde).
    pub x: i32,
    /// Coin de la case (m).
    pub z: i32,
    /// Hauteur du sol (m).
    pub y: f32,
    /// Personnes par m², lissées sur une seconde.
    pub density: f32,
    /// Pression la plus forte (N/m).
    pub squeeze: f32,
    /// Plus forte densité vue.
    pub peak_density: f32,
    /// Plus forte pression vue.
    pub peak_squeeze: f32,
}

impl PressSpot {
    fn level(density: f32, squeeze: f32) -> PressLevel {
        if squeeze >= HARMFUL {
            PressLevel::Harmful
        } else if density >= RISKY || squeeze >= PRESSED {
            PressLevel::Risky
        } else if density >= DENSE {
            PressLevel::Dense
        } else {
            PressLevel::Free
        }
    }

    /// Danger en ce moment.
    #[must_use]
    pub fn now(&self) -> PressLevel {
        Self::level(self.density, self.squeeze)
    }

    /// Pire danger vu.
    #[must_use]
    pub fn worst(&self) -> PressLevel {
        Self::level(self.peak_density, self.peak_squeeze)
    }
}

/// Carte de la foule serrée (ressource) : une case par mètre carré où quelqu'un est passé.
#[derive(Resource, Debug, Clone, Default)]
pub struct PressMap {
    spots: BTreeMap<(i32, i32, i32), PressSpot>,
    tally: BTreeMap<(i32, i32, i32), (f32, f32, f32)>,
}

impl PressMap {
    /// Cases, triées par étage puis par position.
    pub fn spots(&self) -> impl Iterator<Item = &PressSpot> {
        self.spots.values()
    }

    /// Oublie tout (nouvel essai).
    pub fn clear(&mut self) {
        self.spots.clear();
    }

    /// Mètres carrés passés par chaque niveau de danger : serré, dangereux, blessant.
    #[must_use]
    pub fn areas(&self) -> [usize; 3] {
        let mut out = [0; 3];
        for s in self.spots.values() {
            match s.worst() {
                PressLevel::Free => {}
                PressLevel::Dense => out[0] += 1,
                PressLevel::Risky => out[1] += 1,
                PressLevel::Harmful => out[2] += 1,
            }
        }
        out
    }

    /// Case la plus chargée depuis le début, par densité.
    #[must_use]
    pub fn densest(&self) -> Option<&PressSpot> {
        self.spots
            .values()
            .max_by(|a, b| a.peak_density.total_cmp(&b.peak_density))
    }

    /// Case à la plus forte pression depuis le début.
    #[must_use]
    pub fn hardest(&self) -> Option<&PressSpot> {
        self.spots
            .values()
            .max_by(|a, b| a.peak_squeeze.total_cmp(&b.peak_squeeze))
    }

    pub(super) fn note(&mut self, place: &PressWorld, rows: &[Row], tick: u64, dt: f32) {
        if !tick.is_multiple_of(EVERY) {
            return;
        }
        self.tally.clear();
        // Dehors, on se rassemble : ce n'est plus un danger du lieu.
        for r in rows.iter().filter(|r| r.press.state != PressState::Out) {
            let at = place.world(r.pos).floor();
            let floor = (r.y / FLOOR_M).floor() as i32;
            let cell = self
                .tally
                .entry((floor, at.y as i32, at.x as i32))
                .or_default();
            cell.0 += 1.0;
            cell.1 = cell.1.max(r.press.squeeze);
            cell.2 = r.y;
        }
        let keep = (-dt * EVERY as f32 / SMOOTH_S).exp();
        for s in self.spots.values_mut() {
            s.density *= keep;
            s.squeeze = 0.0;
        }
        for (&(floor, z, x), &(n, squeeze, y)) in &self.tally {
            let s = self.spots.entry((floor, z, x)).or_insert(PressSpot {
                x,
                z,
                ..PressSpot::default()
            });
            s.y = y;
            s.density += n * (1.0 - keep);
            s.squeeze = squeeze;
            s.peak_density = s.peak_density.max(s.density);
            s.peak_squeeze = s.peak_squeeze.max(squeeze);
        }
    }
}

/// Murs vus de dessus à la hauteur `y`, pour dessiner un plan : quatre coins (coordonnées du
/// monde) et arrondi.
#[must_use]
pub fn press_walls(world: &World, y: f32) -> Vec<([Vec2; 4], f32)> {
    let Some(place) = world.get_resource::<PressWorld>() else {
        return Vec::new();
    };
    place
        .walls
        .outlines(y)
        .map(|(corners, round)| (corners.map(|c| place.world(c)), round))
        .collect()
}
