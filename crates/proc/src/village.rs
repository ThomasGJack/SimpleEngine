//! Villages : un petit bourg (rues, maisons basses, place, jardins) posé sur un terrain
//! aplani, construit avec la ville procédurale de `se_populate` et ses kits.

use se_populate::{CityParams, Style};
use serde::{Deserialize, Serialize};

use crate::ProcError;

fn d_radius() -> f32 {
    70.0
}
fn d_density() -> f32 {
    0.6
}
fn d_floors() -> [u32; 2] {
    [1, 2]
}
fn d_style() -> Style {
    Style::Village
}

/// Réglages d'un village.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VillageParams {
    /// Centre `[x, z]` ; absent = endroit plat choisi automatiquement.
    #[serde(default)]
    pub at: Option<[f32; 2]>,
    /// Rayon (m, 30 à 250).
    #[serde(default = "d_radius")]
    pub radius: f32,
    /// Part des parcelles bâties (0 à 1).
    #[serde(default = "d_density")]
    pub density: f32,
    /// Étages `[min, max]`.
    #[serde(default = "d_floors")]
    pub floors: [u32; 2],
    /// Style (`village`, `modern`, `mixed`).
    #[serde(default = "d_style")]
    pub style: Style,
}

impl Default for VillageParams {
    fn default() -> Self {
        Self {
            at: None,
            radius: d_radius(),
            density: d_density(),
            floors: d_floors(),
            style: d_style(),
        }
    }
}

/// Paramètres de ville équivalents (îlots courts, pas d'avenue, peu d'étages).
///
/// # Errors
/// Rayon, densité ou étages hors limites.
pub fn village_city_params(
    p: &VillageParams,
    center: [f32; 2],
    seed: u64,
) -> Result<CityParams, ProcError> {
    if !(30.0..=250.0).contains(&p.radius) || !(0.0..=1.0).contains(&p.density) {
        return Err(ProcError::Invalid(format!(
            "village : radius {} (30 à 250 m) / density {} (0 à 1) hors limites",
            p.radius, p.density
        )));
    }
    if p.floors[0] == 0 || p.floors[1] < p.floors[0] || p.floors[1] > 4 {
        return Err(ProcError::Invalid(format!(
            "village : floors {:?} invalide (1 ≤ min ≤ max ≤ 4)",
            p.floors
        )));
    }
    let side = p.radius * 2.0;
    Ok(CityParams {
        seed,
        size: [side, side],
        center,
        block_size: (side / 3.0).clamp(26.0, 48.0),
        jitter: 0.3,
        road_width: 6.0,
        avenue_width: 6.0,
        avenue_every: 99,
        sidewalk: 1.5,
        max_parcel: 16.0,
        setback: 2.5,
        density: p.density,
        floors: p.floors,
        plaza_ratio: 0.12,
        park_ratio: 0.12,
        style: p.style,
        vegetation: 0.5,
        lamp_spacing: 0.0,
        street_tree_spacing: 0.0,
    })
}
