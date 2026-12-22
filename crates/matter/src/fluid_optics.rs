//! Lumière dans un liquide : reflet et réfraction par les équations de Fresnel, couleur
//! selon l'épaisseur par la loi de Beer-Lambert et le bilan de Kubelka-Munk.

use std::sync::Arc;

use serde::Serialize;

use crate::optics::{Observer, SAMPLES};
use crate::{Library, Material, MatterError, Origin, Property, reflectance_color};

/// Indice supposé d'un liquide jamais mesuré : celui de l'eau.
const WATER_IOR: f64 = 1.333;

/// Cosinus de l'angle réfracté en passant d'un milieu d'indice `n1` à un milieu `n2`
/// (Snell-Descartes), ou `None` en réflexion totale.
#[must_use]
pub fn refracted_cosine(n1: f64, n2: f64, cosine: f64) -> Option<f64> {
    let sine2 = (n1 / n2).powi(2) * (1.0 - cosine.clamp(0.0, 1.0).powi(2));
    (sine2 < 1.0).then(|| (1.0 - sine2).sqrt())
}

/// Part de lumière non polarisée réfléchie entre deux milieux transparents (Fresnel exact).
///
/// `cosine` : cosinus de l'angle entre le rayon et la normale, du côté de `n1`.
#[must_use]
pub fn fresnel(n1: f64, n2: f64, cosine: f64) -> f64 {
    let ci = cosine.clamp(0.0, 1.0);
    let Some(ct) = refracted_cosine(n1, n2, ci) else {
        return 1.0;
    };
    let s = (n1 * ci - n2 * ct) / (n1 * ci + n2 * ct);
    let p = (n1 * ct - n2 * ci) / (n1 * ct + n2 * ci);
    f64::midpoint(s * s, p * p)
}

/// Comme [`fresnel`], de l'air vers un milieu absorbant d'indice `n + ik` (métal liquide).
#[must_use]
pub fn fresnel_absorbing(n: f64, k: f64, cosine: f64) -> f64 {
    let c = cosine.clamp(0.0, 1.0);
    let (c2, s2) = (c * c, 1.0 - c * c);
    let t0 = n * n - k * k - s2;
    let a2b2 = (t0 * t0 + 4.0 * n * n * k * k).sqrt();
    let a = f64::midpoint(a2b2, t0).max(0.0).sqrt();
    let s = (a2b2 + c2 - 2.0 * a * c) / (a2b2 + c2 + 2.0 * a * c);
    let (t3, t4) = (c2 * a2b2 + s2 * s2, 2.0 * a * c * s2);
    let p = s * (t3 - t4) / (t3 + t4);
    f64::midpoint(s, p)
}

/// Ce que devient la lumière qui entre dans un liquide.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiquidOptics {
    /// Identifiant du liquide.
    pub id: String,
    /// Indice de réfraction à 590 nm.
    pub ior: f64,
    /// Origine de l'indice.
    pub ior_origin: Origin,
    /// Couleur réfléchie de face par un liquide opaque (métal fondu, lave) ; `None` s'il est
    /// transparent ou trouble.
    pub opaque: Option<[f32; 3]>,
    /// Absorption (1/m) : 41 longueurs d'onde de 380 à 780 nm, ou rouge, vert et bleu.
    #[serde(skip)]
    absorption: Vec<f64>,
    /// Diffusion réduite (1/m), aux mêmes points.
    #[serde(skip)]
    scattering: Vec<f64>,
    /// Indice complexe d'un métal liquide, de 380 à 780 nm.
    #[serde(skip)]
    metal: Vec<(f64, f64)>,
    /// Origine de la couleur.
    pub color_origin: Origin,
    /// Source de la couleur, en clair.
    pub color_detail: String,
    #[serde(skip)]
    observer: Arc<Observer>,
}

impl Library {
    /// Optique d'un liquide. Ce qui n'a jamais été mesuré est signalé par son [`Origin`].
    ///
    /// # Errors
    /// Matériau inconnu ou solide.
    pub fn liquid_optics(&self, name: &str) -> Result<LiquidOptics, MatterError> {
        let material = self.material(name)?;
        if !material.is_liquid() && !material.is_gas() {
            return Err(MatterError::NotLiquid(material.name_fr.clone()));
        }
        Ok(self.optics_of(material))
    }

    fn optics_of(&self, material: &Material) -> LiquidOptics {
        let spectrum = material
            .spectrum
            .as_deref()
            .and_then(|id| self.spectrum(id));
        let clear = || vec![0.0; 3];
        let (ior, ior_origin) = match material.value(Property::Ior) {
            Some(value) => (value, Origin::Measured),
            None => (WATER_IOR, Origin::EngineDefault),
        };
        let (absorption, scattering, color_origin, color_detail) =
            match (&material.absorption, spectrum) {
                (Some(a), _) => (
                    a.value.to_vec(),
                    material
                        .scattering
                        .as_ref()
                        .map_or_else(clear, |s| s.value.to_vec()),
                    if a.estimated {
                        Origin::Estimated
                    } else {
                        Origin::Measured
                    },
                    a.note.clone().unwrap_or_else(|| a.source.clone()),
                ),
                (None, Some(s)) => (
                    s.absorption(),
                    s.scattering.clone().unwrap_or_else(|| vec![0.0; SAMPLES]),
                    if s.extinction_measured {
                        Origin::Computed
                    } else {
                        Origin::EngineDefault
                    },
                    if s.extinction_measured {
                        format!("calculée depuis l'absorption mesurée : {}", s.reference)
                    } else {
                        "absorption jamais mesurée dans le visible : incolore".to_owned()
                    },
                ),
                (None, None) => (
                    clear(),
                    clear(),
                    Origin::EngineDefault,
                    "absorption inconnue : incolore".to_owned(),
                ),
            };
        let opaque = (!material.is_transparent()).then(|| match (spectrum, &material.color) {
            (Some(s), _) => reflectance_color(self, s),
            (None, Some(c)) => c.value,
            (None, None) => [0.5; 3],
        });
        LiquidOptics {
            id: material.id.clone(),
            ior,
            ior_origin,
            opaque,
            absorption,
            scattering,
            metal: match (opaque, spectrum) {
                (Some(_), Some(s)) => s.n.iter().copied().zip(s.k.iter().copied()).collect(),
                _ => Vec::new(),
            },
            color_origin: match (&material.color, opaque) {
                (Some(c), Some(_)) if c.estimated => Origin::Estimated,
                (_, Some(_)) => Origin::Computed,
                _ => color_origin,
            },
            color_detail: match (&material.color, opaque) {
                (Some(c), Some(_)) => c.note.clone().unwrap_or_else(|| c.source.clone()),
                (None, Some(_)) => "réflexion calculée depuis l'indice complexe".to_owned(),
                _ => color_detail,
            },
            observer: self.shared_observer(),
        }
    }
}

impl LiquidOptics {
    /// Part de lumière de l'air réfléchie par la surface, selon le cosinus de l'angle.
    #[must_use]
    pub fn reflectance(&self, cosine: f64) -> f64 {
        // 590 nm, comme l'indice.
        match self.metal.get(21) {
            Some(&(n, k)) => fresnel_absorbing(n, k, cosine),
            None => fresnel(1.0, self.ior, cosine),
        }
    }

    /// Métal liquide : tout se passe à la surface, et le reflet est coloré.
    #[must_use]
    pub fn is_metal(&self) -> bool {
        !self.metal.is_empty()
    }

    /// Reflet en couleur (RGB linéaire), utile pour un métal liquide.
    #[must_use]
    pub fn reflectance_rgb(&self, cosine: f64) -> [f32; 3] {
        if self.metal.is_empty() {
            return [self.reflectance(cosine) as f32; 3];
        }
        let values: Vec<f64> = self
            .metal
            .iter()
            .map(|&(n, k)| fresnel_absorbing(n, k, cosine))
            .collect();
        self.observer.color(&values)
    }

    fn color(&self, of: impl Fn(f64, f64) -> f64) -> [f32; 3] {
        let values: Vec<f64> = self
            .absorption
            .iter()
            .zip(&self.scattering)
            .map(|(a, s)| of(*a, *s))
            .collect();
        match values[..] {
            [r, g, b] => [r, g, b].map(|c| c.clamp(0.0, 1.0) as f32),
            _ => self.observer.color(&values),
        }
    }

    /// Couleur de la lumière blanche qui a traversé `thickness` mètres tout droit
    /// (Beer-Lambert, absorption et diffusion réduite).
    #[must_use]
    pub fn transmission(&self, thickness: f64) -> [f32; 3] {
        if self.opaque.is_some() {
            return [0.0; 3];
        }
        let d = thickness.max(0.0);
        self.color(|a, s| (-(a + s) * d).exp())
    }

    /// Part de lumière diffuse renvoyée vers le haut par une couche de `thickness` mètres
    /// au-dessus d'un fond noir (Kubelka-Munk) : le bleu de l'eau profonde, le blanc du lait.
    #[must_use]
    pub fn glow(&self, thickness: f64) -> [f32; 3] {
        if self.opaque.is_some() {
            // Lave, bitume : la couleur mesurée de la surface, quelle que soit l'épaisseur.
            return match self.opaque {
                Some(color) if self.metal.is_empty() => color,
                _ => [0.0; 3],
            };
        }
        let d = thickness.max(0.0);
        self.color(|absorption, scattering| {
            // Deux flux : K = 2 a, S = 3/4 de la diffusion réduite.
            let (k, s) = (2.0 * absorption, 0.75 * scattering);
            if s <= 0.0 {
                return 0.0;
            }
            if k <= 1e-12 * s {
                return s * d / (1.0 + s * d);
            }
            let a = (s + k) / s;
            let b = (a * a - 1.0).sqrt();
            let t = (b * s * d).tanh();
            t / (a * t + b)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresnel_known_values() {
        // Eau, incidence normale : ((1,333 - 1) / (1,333 + 1))².
        assert!((fresnel(1.0, 1.333, 1.0) - 0.020_373).abs() < 1e-5);
        assert_eq!(fresnel(1.0, 1.333, 0.0), 1.0);
        // Angle de Brewster : seule la polarisation s se réfléchit.
        let brewster = 1.333_f64.atan().cos();
        let s = fresnel(1.0, 1.333, brewster) * 2.0;
        let ct = refracted_cosine(1.0, 1.333, brewster).unwrap_or(0.0);
        let rs = ((brewster - 1.333 * ct) / (brewster + 1.333 * ct)).powi(2);
        assert!((s - rs).abs() < 1e-12);
        // Sous l'eau, au-delà de 48,6° : réflexion totale.
        assert_eq!(fresnel(1.333, 1.0, 50.0_f64.to_radians().cos()), 1.0);
        assert!(fresnel(1.333, 1.0, 40.0_f64.to_radians().cos()) < 0.1);
    }

    #[test]
    fn absorbing_formula_joins_the_transparent_one() {
        for degrees in (0..=90).step_by(5) {
            let c = f64::from(degrees).to_radians().cos();
            assert!((fresnel_absorbing(1.333, 0.0, c) - fresnel(1.0, 1.333, c)).abs() < 1e-9);
        }
        // Mercure à 580 nm, de face : environ 73 à 80 % mesurés.
        assert!((0.70..0.85).contains(&fresnel_absorbing(1.55, 4.6, 1.0)));
    }
}
