//! Pinceaux de sculpture : relever, abaisser, lisser, aplatir, bruit.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::noise::Fbm;
use crate::{Heightmap, TerrainError};

/// Atténuation du pinceau du centre vers le bord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Falloff {
    /// Pleine force partout dans le disque.
    Constant,
    /// Décroissance linéaire.
    Linear,
    /// Décroissance douce (smoothstep), par défaut.
    #[default]
    Smooth,
}

impl Falloff {
    /// Poids (0 à 1) à la distance relative `t` (0 = centre, 1 = bord).
    #[must_use]
    pub fn weight(self, t: f32) -> f32 {
        if t >= 1.0 {
            return 0.0;
        }
        let t = t.max(0.0);
        match self {
            Self::Constant => 1.0,
            Self::Linear => 1.0 - t,
            Self::Smooth => {
                let u = 1.0 - t;
                u * u * (3.0 - 2.0 * u)
            }
        }
    }
}

/// Action d'un pinceau de sculpture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrushKind {
    /// Relève de `strength` mètres au centre.
    Raise,
    /// Abaisse de `strength` mètres au centre.
    Lower,
    /// Lisse (moyenne des voisins) ; `strength` de 0 à 1.
    Smooth,
    /// Aplatit vers `target` mètres (hauteur du centre si absent) ; `strength` de 0 à 1.
    Flatten {
        /// Hauteur visée.
        #[serde(default)]
        target: Option<f32>,
    },
    /// Ajoute du relief aléatoire de ± `strength` mètres (`scale` = taille des bosses, m).
    Noise {
        /// Graine.
        #[serde(default)]
        seed: u32,
        /// Taille des bosses en mètres.
        #[serde(default = "default_noise_scale")]
        scale: f32,
    },
}

fn default_noise_scale() -> f32 {
    20.0
}

/// Coup de pinceau en (x, z).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    /// Action.
    #[serde(flatten)]
    pub kind: BrushKind,
    /// Rayon en mètres.
    pub radius: f32,
    /// Force (mètres pour relever/abaisser/bruit, 0 à 1 pour lisser/aplatir).
    pub strength: f32,
    /// Atténuation.
    #[serde(default)]
    pub falloff: Falloff,
}

impl Brush {
    /// Vérifie rayon et force.
    ///
    /// # Errors
    /// Rayon ou force hors limites.
    pub fn validate(&self) -> Result<(), TerrainError> {
        if !(self.radius.is_finite() && self.radius > 0.0 && self.radius <= 5000.0) {
            return Err(TerrainError::Invalid(format!(
                "rayon de pinceau {} m invalide (de 0 à 5000 m)",
                self.radius
            )));
        }
        let max = match self.kind {
            BrushKind::Smooth | BrushKind::Flatten { .. } => 1.0,
            _ => 2000.0,
        };
        if !(self.strength.is_finite() && self.strength >= 0.0 && self.strength <= max) {
            return Err(TerrainError::Invalid(format!(
                "force {} invalide pour ce pinceau (de 0 à {max})",
                self.strength
            )));
        }
        Ok(())
    }

    /// Applique le pinceau en (x, z). Renvoie le nombre d'échantillons modifiés.
    ///
    /// # Errors
    /// Pinceau invalide.
    pub fn apply(&self, map: &mut Heightmap, x: f32, z: f32) -> Result<usize, TerrainError> {
        self.validate()?;
        let Some((i0, j0, i1, j1)) = map.sample_rect(x, z, self.radius) else {
            return Ok(0);
        };
        let center = Vec2::new(x, z);
        let target = match self.kind {
            BrushKind::Flatten { target } => target.unwrap_or_else(|| map.height_at(x, z)),
            _ => 0.0,
        };
        let source = map.clone();
        let fbm = match self.kind {
            BrushKind::Noise { seed, scale } => Some(Fbm {
                seed,
                octaves: 4,
                frequency: 1.0 / scale.max(0.5),
                lacunarity: 2.0,
                gain: 0.5,
            }),
            _ => None,
        };
        let mut changed = 0;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = map.sample_pos(i, j);
                let w = self.falloff.weight(p.distance(center) / self.radius);
                if w <= 0.0 {
                    continue;
                }
                let (ii, jj) = (i as isize, j as isize);
                let h = source.get(ii, jj);
                let new = match self.kind {
                    BrushKind::Raise => h + self.strength * w,
                    BrushKind::Lower => h - self.strength * w,
                    BrushKind::Smooth => {
                        let mut sum = 0.0;
                        for dj in -1..=1 {
                            for di in -1..=1 {
                                sum += source.get(ii + di, jj + dj);
                            }
                        }
                        h + (sum / 9.0 - h) * self.strength * w
                    }
                    BrushKind::Flatten { .. } => h + (target - h) * self.strength * w,
                    BrushKind::Noise { .. } => {
                        h + fbm.map_or(0.0, |f| f.sample(p)) * self.strength * w
                    }
                };
                map.set(i, j, new);
                changed += 1;
            }
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Heightmap {
        Heightmap::flat(Vec2::splat(100.0), 1.0, Vec2::ZERO, 10.0).unwrap()
    }

    #[test]
    fn raise_lower_flatten_smooth() {
        let mut m = map();
        let raise = Brush {
            kind: BrushKind::Raise,
            radius: 10.0,
            strength: 5.0,
            falloff: Falloff::Smooth,
        };
        assert!(raise.apply(&mut m, 50.0, 50.0).unwrap() > 200);
        assert!((m.height_at(50.0, 50.0) - 15.0).abs() < 1e-4);
        assert!((m.height_at(70.0, 50.0) - 10.0).abs() < 1e-6);
        assert!(m.height_at(55.0, 50.0) > 10.0 && m.height_at(55.0, 50.0) < 15.0);

        let flatten = Brush {
            kind: BrushKind::Flatten { target: Some(10.0) },
            radius: 20.0,
            strength: 1.0,
            falloff: Falloff::Constant,
        };
        flatten.apply(&mut m, 50.0, 50.0).unwrap();
        assert!((m.height_at(50.0, 50.0) - 10.0).abs() < 1e-4);

        let lower = Brush {
            kind: BrushKind::Lower,
            radius: 3.0,
            strength: 4.0,
            falloff: Falloff::Linear,
        };
        lower.apply(&mut m, 20.0, 20.0).unwrap();
        let before = m.height_at(20.0, 20.0);
        let smooth = Brush {
            kind: BrushKind::Smooth,
            radius: 6.0,
            strength: 1.0,
            falloff: Falloff::Constant,
        };
        smooth.apply(&mut m, 20.0, 20.0).unwrap();
        assert!(m.height_at(20.0, 20.0) > before, "le creux est comblé");
    }

    #[test]
    fn noise_and_validation() {
        let mut m = map();
        let noise = Brush {
            kind: BrushKind::Noise {
                seed: 1,
                scale: 5.0,
            },
            radius: 30.0,
            strength: 3.0,
            falloff: Falloff::Smooth,
        };
        noise.apply(&mut m, 50.0, 50.0).unwrap();
        let (lo, hi) = m.min_max();
        assert!(hi - lo > 1.0);
        let bad = Brush {
            strength: 2.0,
            kind: BrushKind::Smooth,
            ..noise
        };
        assert!(
            bad.apply(&mut m, 0.0, 0.0)
                .unwrap_err()
                .to_string()
                .contains("de 0 à 1")
        );
        let json: Brush = serde_json::from_str(
            r#"{"kind": "flatten", "target": 3, "radius": 5, "strength": 0.5}"#,
        )
        .unwrap();
        assert_eq!(json.kind, BrushKind::Flatten { target: Some(3.0) });
    }
}
