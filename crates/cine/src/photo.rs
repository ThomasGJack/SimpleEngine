//! Mode photo : filtres appliqués sur le CPU à une image RGBA 8 bits (sRGB).

use serde::{Deserialize, Serialize};

/// Réglages du mode photo. Valeurs neutres par défaut.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhotoFilters {
    /// Exposition en IL (−3 à +3) : chaque cran double ou divise la lumière.
    pub exposure: f32,
    /// Contraste (1 = neutre, 0 = gris uni, 2 = fort).
    pub contrast: f32,
    /// Saturation (1 = neutre, 0 = gris, 2 = vif).
    pub saturation: f32,
    /// Vignette (0 = aucune, 1 = bords noirs).
    pub vignette: f32,
    /// Grain (0 = aucun, 1 = fort). Déterministe pour une même `seed`.
    pub grain: f32,
    /// Noir et blanc.
    pub monochrome: bool,
    /// Graine du grain.
    pub seed: u32,
}

impl Default for PhotoFilters {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            vignette: 0.0,
            grain: 0.0,
            monochrome: false,
            seed: 0,
        }
    }
}

impl PhotoFilters {
    /// `true` si aucun filtre ne change l'image.
    #[must_use]
    pub fn is_neutral(&self) -> bool {
        *self
            == Self {
                seed: self.seed,
                ..Self::default()
            }
    }

    /// Ramène chaque réglage dans sa plage valide.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        self.exposure = self.exposure.clamp(-3.0, 3.0);
        self.contrast = self.contrast.clamp(0.0, 3.0);
        self.saturation = self.saturation.clamp(0.0, 3.0);
        self.vignette = self.vignette.clamp(0.0, 1.0);
        self.grain = self.grain.clamp(0.0, 1.0);
        self
    }

    /// Applique les filtres à `rgba` (`width` × `height` pixels, 4 octets chacun).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn apply(&self, rgba: &mut [u8], width: u32, height: u32) {
        if self.is_neutral() || width == 0 || height == 0 {
            return;
        }
        let f = self.clamped();
        let gain = 2f32.powf(f.exposure);
        let (w, h) = (width as f32, height as f32);
        let max_r = (0.5f32 * 0.5 + 0.5 * 0.5).sqrt();
        for (i, px) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i as u32 % width) as f32;
            let y = (i as u32 / width) as f32;
            let mut c = [
                to_linear(px[0]) * gain,
                to_linear(px[1]) * gain,
                to_linear(px[2]) * gain,
            ];
            // Contraste et saturation dans l'espace sRGB (plus intuitif).
            let mut s = c.map(to_srgb_f);
            let luma = 0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2];
            let sat = if f.monochrome { 0.0 } else { f.saturation };
            for v in &mut s {
                *v = luma + (*v - luma) * sat;
                *v = (*v - 0.5) * f.contrast + 0.5;
            }
            if f.vignette > 0.0 {
                let dx = (x + 0.5) / w - 0.5;
                let dy = (y + 0.5) / h - 0.5;
                let r = (dx * dx + dy * dy).sqrt() / max_r;
                let k = 1.0 - f.vignette * smooth(0.35, 1.0, r);
                for v in &mut s {
                    *v *= k;
                }
            }
            if f.grain > 0.0 {
                let n = hash(i as u32 ^ f.seed.wrapping_mul(0x9E37_79B9)) - 0.5;
                for v in &mut s {
                    *v += n * f.grain * 0.25;
                }
            }
            c = s;
            for (dst, v) in px.iter_mut().zip(c) {
                *dst = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
}

fn to_linear(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb_f(v: f32) -> f32 {
    let v = v.max(0.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bruit pseudo-aléatoire déterministe dans [0, 1].
#[allow(clippy::cast_precision_loss)]
fn hash(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 0x00ff_ffff) as f32 / 16_777_215.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_filters_keep_pixels() {
        let mut img = vec![10, 128, 250, 255, 0, 0, 0, 255];
        let orig = img.clone();
        PhotoFilters::default().apply(&mut img, 2, 1);
        assert_eq!(img, orig);
    }

    #[test]
    fn monochrome_exposure_and_vignette() {
        let mut img = [200u8, 50, 50, 255].repeat(16);
        let filters = PhotoFilters {
            monochrome: true,
            ..PhotoFilters::default()
        };
        filters.apply(&mut img, 4, 4);
        assert!(img.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]));
        assert!(img.chunks(4).all(|p| p[3] == 255), "alpha conservé");

        let mut bright = vec![100u8, 100, 100, 255];
        PhotoFilters {
            exposure: 1.0,
            ..PhotoFilters::default()
        }
        .apply(&mut bright, 1, 1);
        assert!(bright[0] > 120);

        let mut v = [200u8, 200, 200, 255].repeat(100);
        PhotoFilters {
            vignette: 1.0,
            ..PhotoFilters::default()
        }
        .apply(&mut v, 10, 10);
        let corner = v[0];
        let center = v[(5 * 10 + 5) * 4];
        assert!(corner < center / 2, "coin {corner} centre {center}");
    }
}
