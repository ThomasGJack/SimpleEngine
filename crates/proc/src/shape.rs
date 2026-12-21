//! Formes de terrain procédurales : île, montagnes, canyon, plaines. Chaque forme devient
//! une recette `se_terrain` (reliefs placés au hasard de la graine) ; la recette est rendue à
//! l'IA, qui peut la corriger et la renvoyer telle quelle.

use se_terrain::{ErosionSettings, Feature, TerrainRecipe};
use serde::{Deserialize, Serialize};

use crate::ProcError;
use crate::rng::ProcRng;

/// Forme générale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainKind {
    /// Île entourée d'eau, montagne centrale.
    Island,
    /// Chaîne de montagnes enneigées.
    Mountains,
    /// Plateau entaillé par un canyon sinueux.
    Canyon,
    /// Plaines douces avec quelques collines.
    Plains,
}

fn d_kind() -> TerrainKind {
    TerrainKind::Island
}
fn d_size() -> f32 {
    1024.0
}
fn d_resolution() -> f32 {
    2.0
}
fn d_height() -> f32 {
    1.0
}

/// Réglages d'un terrain procédural.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainShapeParams {
    /// Forme.
    #[serde(default = "d_kind")]
    pub kind: TerrainKind,
    /// Côté du carré (m, 128 à 4096).
    #[serde(default = "d_size")]
    pub size: f32,
    /// Mètres par échantillon.
    #[serde(default = "d_resolution")]
    pub resolution: f32,
    /// Échelle des hauteurs (0,2 à 4 ; 1 = normal).
    #[serde(default = "d_height")]
    pub height: f32,
    /// Montagne principale (île) ou nombre de sommets (chaîne) : `false` = aucune.
    #[serde(default = "d_true")]
    pub mountain: bool,
    /// Lac intérieur.
    #[serde(default)]
    pub lake: bool,
}

fn d_true() -> bool {
    true
}

impl Default for TerrainShapeParams {
    fn default() -> Self {
        Self {
            kind: d_kind(),
            size: d_size(),
            resolution: d_resolution(),
            height: d_height(),
            mountain: true,
            lake: false,
        }
    }
}

/// Recette correspondant à une forme (déterministe pour une graine donnée).
///
/// # Errors
/// Taille, résolution ou échelle hors limites.
pub fn shape_recipe(p: &TerrainShapeParams, seed: u64) -> Result<TerrainRecipe, ProcError> {
    if !(128.0..=4096.0).contains(&p.size) {
        return Err(ProcError::Invalid(format!(
            "terrain : size = {} hors limites (128 à 4096 m)",
            p.size
        )));
    }
    if !(0.5..=16.0).contains(&p.resolution) || (p.size / p.resolution).powi(2) > 4.2e6 {
        return Err(ProcError::Invalid(format!(
            "terrain : resolution = {} m invalide pour {} m (0,5 à 16 m, 4,2 millions d'échantillons au plus)",
            p.resolution, p.size
        )));
    }
    if !(0.2..=4.0).contains(&p.height) {
        return Err(ProcError::Invalid(format!(
            "terrain : height = {} hors limites (0,2 à 4)",
            p.height
        )));
    }
    let mut rng = ProcRng::new(seed);
    let s = p.size;
    let k = p.height;
    let jitter = |rng: &mut ProcRng, r: f32| [rng.range_f32(-r, r), rng.range_f32(-r, r)];
    let mut features = Vec::new();
    let mut recipe = TerrainRecipe {
        name: "semis".to_owned(),
        size: [s, s],
        resolution: p.resolution,
        seed: (seed & 0xffff_ffff) as u32,
        erosion: ErosionSettings::default(),
        ..TerrainRecipe::default()
    };
    match p.kind {
        TerrainKind::Island => {
            recipe.base_height = 8.0 * k;
            recipe.roughness = 6.0 * k;
            if p.mountain {
                let c = jitter(&mut rng, s * 0.06);
                features.push(Feature::Mountain {
                    center: [c[0], c[1] - s * 0.08],
                    radius: s * 0.2,
                    height: 150.0 * k,
                    snow: k >= 0.9,
                    sharpness: 0.55,
                });
            }
            for _ in 0..3 {
                let c = jitter(&mut rng, s * 0.25);
                features.push(Feature::Hill {
                    center: c,
                    radius: s * rng.range_f32(0.06, 0.1),
                    height: rng.range_f32(10.0, 25.0) * k,
                });
            }
            if p.lake {
                let c = jitter(&mut rng, s * 0.15);
                features.push(Feature::Lake {
                    center: [c[0], c[1] + s * 0.12],
                    radius: s * 0.05,
                    depth: 6.0,
                });
            }
            features.push(Feature::Island {
                center: [0.0, 0.0],
                radius: s * 0.42,
            });
        }
        TerrainKind::Mountains => {
            recipe.base_height = 40.0 * k;
            recipe.roughness = 14.0 * k;
            let n = if p.mountain { 5 } else { 0 };
            let angle = rng.range_f32(0.0, std::f32::consts::PI);
            let (dx, dz) = (angle.cos(), angle.sin());
            for i in 0..n {
                let t = (i as f32 / (n - 1).max(1) as f32 - 0.5) * s * 0.7;
                let off = jitter(&mut rng, s * 0.05);
                features.push(Feature::Mountain {
                    center: [dx * t + off[0], dz * t + off[1]],
                    radius: s * rng.range_f32(0.12, 0.18),
                    height: rng.range_f32(220.0, 380.0) * k,
                    snow: true,
                    sharpness: rng.range_f32(0.5, 0.8),
                });
            }
            if p.lake {
                features.push(Feature::Lake {
                    center: [-dz * s * 0.25, dx * s * 0.25],
                    radius: s * 0.06,
                    depth: 8.0,
                });
                recipe.water_level = 30.0 * k;
            }
        }
        TerrainKind::Canyon => {
            recipe.base_height = 20.0 * k;
            recipe.roughness = 5.0 * k;
            features.push(Feature::Plateau {
                center: [0.0, 0.0],
                radius: s * 0.48,
                height: 60.0 * k,
            });
            let mut pts = Vec::new();
            let mut x = rng.range_f32(-0.2, 0.2) * s;
            for i in 0..=6 {
                let z = (i as f32 / 6.0 - 0.5) * s * 1.1;
                x = (x + rng.range_f32(-0.12, 0.12) * s).clamp(-0.35 * s, 0.35 * s);
                pts.push([x, z]);
            }
            features.push(Feature::Valley {
                points: pts.clone(),
                width: s * 0.12,
                depth: 70.0 * k,
            });
            features.push(Feature::River {
                points: pts,
                width: 12.0,
                depth: 3.0,
            });
        }
        TerrainKind::Plains => {
            recipe.base_height = 15.0 * k;
            recipe.roughness = 3.0 * k;
            for _ in 0..4 {
                let c = jitter(&mut rng, s * 0.4);
                features.push(Feature::Hill {
                    center: c,
                    radius: s * rng.range_f32(0.06, 0.12),
                    height: rng.range_f32(8.0, 20.0) * k,
                });
            }
            features.push(Feature::Plain {
                center: [0.0, 0.0],
                radius: s * 0.3,
                flatness: 0.6,
            });
            if p.lake {
                let c = jitter(&mut rng, s * 0.2);
                features.push(Feature::Lake {
                    center: c,
                    radius: s * 0.06,
                    depth: 5.0,
                });
                recipe.water_level = 12.0 * k;
            }
        }
    }
    recipe.features = features;
    Ok(recipe)
}
