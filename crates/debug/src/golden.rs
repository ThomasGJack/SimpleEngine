//! Golden images : compare une image rendue à une image de référence.
//!
//! Un pixel « diffère » si l'un de ses canaux RGBA s'écarte de plus de
//! [`GoldenTolerance::channel`]. Le test passe si la part de pixels différents ne dépasse
//! pas [`GoldenTolerance::max_ratio`]. L'image de diff montre la référence assombrie en
//! gris, avec les pixels différents en rouge vif : l'IA (ou un humain) voit tout de suite
//! où le rendu a changé.

use std::path::Path;

use image::{ImageFormat, Rgba, RgbaImage};
use serde::Serialize;

use crate::DebugError;

/// Tolérance d'une comparaison.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GoldenTolerance {
    /// Écart maximal toléré par canal (0-255). Défaut : 8 (petites différences de
    /// pilote GPU).
    pub channel: u8,
    /// Part maximale de pixels différents (0.0-1.0). Défaut : 0.0002 (0,02 %).
    pub max_ratio: f64,
}

impl Default for GoldenTolerance {
    fn default() -> Self {
        Self {
            channel: 8,
            max_ratio: 0.0002,
        }
    }
}

/// Résultat d'une comparaison.
#[derive(Debug, Clone, Serialize)]
pub struct GoldenResult {
    /// Largeur.
    pub width: u32,
    /// Hauteur.
    pub height: u32,
    /// Nombre de pixels différents.
    pub differing_pixels: u64,
    /// Part de pixels différents (0.0-1.0).
    pub ratio: f64,
    /// Plus grand écart de canal rencontré.
    pub max_channel_diff: u8,
    /// Rectangle englobant des différences `[x, y, largeur, hauteur]`.
    pub bounds: Option<[u32; 4]>,
    /// Tolérance utilisée.
    pub tolerance: GoldenTolerance,
    /// `true` si l'image est conforme à la référence.
    pub passed: bool,
    /// Image de diff.
    #[serde(skip)]
    pub diff: RgbaImage,
}

impl GoldenResult {
    /// Phrase lisible (« conforme » ou détail de l'écart).
    #[must_use]
    pub fn summary(&self) -> String {
        if self.passed {
            format!(
                "conforme : {} pixel(s) différent(s) sur {} ({:.3} %, tolérance {:.3} %)",
                self.differing_pixels,
                u64::from(self.width) * u64::from(self.height),
                self.ratio * 100.0,
                self.tolerance.max_ratio * 100.0
            )
        } else {
            let zone = self
                .bounds
                .map(|[x, y, w, h]| format!(" dans la zone x={x} y={y} {w}×{h}"))
                .unwrap_or_default();
            format!(
                "DIFFÉRENT : {} pixel(s) ({:.3} %, tolérance {:.3} %){zone}, écart max {} \
                 par canal (tolérance {})",
                self.differing_pixels,
                self.ratio * 100.0,
                self.tolerance.max_ratio * 100.0,
                self.max_channel_diff,
                self.tolerance.channel
            )
        }
    }

    /// Image de diff encodée en PNG.
    ///
    /// # Errors
    /// Encodage impossible.
    pub fn diff_png(&self) -> Result<Vec<u8>, DebugError> {
        encode_png(&self.diff)
    }
}

/// Encode une image RGBA en PNG.
///
/// # Errors
/// Encodage impossible.
pub fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, DebugError> {
    let mut out = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| DebugError::Image {
            what: "diff".to_owned(),
            reason: e.to_string(),
        })?;
    Ok(out.into_inner())
}

/// Décode un PNG.
///
/// # Errors
/// PNG invalide.
pub fn decode_png(bytes: &[u8], what: &str) -> Result<RgbaImage, DebugError> {
    image::load_from_memory_with_format(bytes, ImageFormat::Png)
        .map(|i| i.to_rgba8())
        .map_err(|e| DebugError::Image {
            what: what.to_owned(),
            reason: e.to_string(),
        })
}

/// Compare deux images RGBA.
///
/// # Errors
/// [`DebugError::SizeMismatch`] si les tailles diffèrent.
pub fn compare_images(
    reference: &RgbaImage,
    actual: &RgbaImage,
    tolerance: GoldenTolerance,
) -> Result<GoldenResult, DebugError> {
    let (w, h) = actual.dimensions();
    let (ref_w, ref_h) = reference.dimensions();
    if (w, h) != (ref_w, ref_h) {
        return Err(DebugError::SizeMismatch { ref_w, ref_h, w, h });
    }
    let mut diff = RgbaImage::new(w, h);
    let mut differing = 0u64;
    let mut max_diff = 0u8;
    let mut bounds: Option<[u32; 4]> = None; // min x, min y, max x, max y
    for (x, y, r) in reference.enumerate_pixels() {
        let a = actual.get_pixel(x, y);
        let d =
            r.0.iter()
                .zip(a.0.iter())
                .map(|(p, q)| p.abs_diff(*q))
                .max()
                .unwrap_or(0);
        max_diff = max_diff.max(d);
        let out = if d > tolerance.channel {
            differing += 1;
            bounds = Some(match bounds {
                None => [x, y, x, y],
                Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
            });
            Rgba([255, 0, 40, 255])
        } else {
            // Gris assombri : la scène reste lisible derrière les différences.
            let lum = (u16::from(r.0[0]) * 3 + u16::from(r.0[1]) * 6 + u16::from(r.0[2])) / 10;
            #[allow(clippy::cast_possible_truncation)]
            let g = (lum / 3 + 20) as u8;
            Rgba([g, g, g, 255])
        };
        diff.put_pixel(x, y, out);
    }
    let total = u64::from(w) * u64::from(h);
    #[allow(clippy::cast_precision_loss)]
    let ratio = if total == 0 {
        0.0
    } else {
        differing as f64 / total as f64
    };
    Ok(GoldenResult {
        width: w,
        height: h,
        differing_pixels: differing,
        ratio,
        max_channel_diff: max_diff,
        bounds: bounds.map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0 + 1, y1 - y0 + 1]),
        tolerance,
        passed: ratio <= tolerance.max_ratio,
        diff,
    })
}

/// Compare deux PNG.
///
/// # Errors
/// PNG invalide ou tailles différentes.
pub fn compare_png(
    reference: &[u8],
    actual: &[u8],
    tolerance: GoldenTolerance,
) -> Result<GoldenResult, DebugError> {
    let reference = decode_png(reference, "référence")?;
    let actual = decode_png(actual, "capture")?;
    compare_images(&reference, &actual, tolerance)
}

/// Compare `actual` (PNG) à la référence `reference_path` et écrit l'image de diff dans
/// `diff_path` si elle diffère.
///
/// # Errors
/// Référence absente ou illisible, tailles différentes, écriture impossible.
pub fn check_file(
    reference_path: &Path,
    actual: &[u8],
    tolerance: GoldenTolerance,
    diff_path: Option<&Path>,
) -> Result<GoldenResult, DebugError> {
    let bytes = std::fs::read(reference_path).map_err(|e| DebugError::io(reference_path, &e))?;
    let result = compare_png(&bytes, actual, tolerance)?;
    if let Some(diff_path) = diff_path {
        if result.passed {
            // Une vieille image de diff serait trompeuse.
            let _ = std::fs::remove_file(diff_path);
        } else {
            if let Some(parent) = diff_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| DebugError::io(parent, &e))?;
            }
            std::fs::write(diff_path, result.diff_png()?)
                .map_err(|e| DebugError::io(diff_path, &e))?;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            if (x / 4 + y / 4) % 2 == 0 {
                Rgba([200, 120, 40, 255])
            } else {
                Rgba([30, 30, 60, 255])
            }
        })
    }

    #[test]
    fn identical_passes() {
        let a = checker(32, 16);
        let r = compare_images(&a, &a, GoldenTolerance::default()).unwrap();
        assert!(r.passed);
        assert_eq!(r.differing_pixels, 0);
        assert_eq!(r.bounds, None);
    }

    #[test]
    fn small_noise_tolerated_change_detected() {
        let a = checker(32, 16);
        let mut noisy = a.clone();
        noisy.put_pixel(3, 3, Rgba([204, 116, 40, 255])); // écart 4 ≤ 8
        assert!(
            compare_images(&a, &noisy, GoldenTolerance::default())
                .unwrap()
                .passed
        );
        let mut changed = a.clone();
        for x in 10..14 {
            for y in 5..7 {
                changed.put_pixel(x, y, Rgba([0, 255, 0, 255]));
            }
        }
        let r = compare_images(&a, &changed, GoldenTolerance::default()).unwrap();
        assert!(!r.passed);
        assert_eq!(r.differing_pixels, 8);
        assert_eq!(r.bounds, Some([10, 5, 4, 2]));
        assert_eq!(*r.diff.get_pixel(11, 6), Rgba([255, 0, 40, 255]));
        assert!(r.summary().contains("DIFFÉRENT"));
        // Aller-retour PNG de l'image de diff.
        let png = r.diff_png().unwrap();
        assert_eq!(decode_png(&png, "diff").unwrap().dimensions(), (32, 16));
    }

    #[test]
    fn size_mismatch_is_readable() {
        let e = compare_images(&checker(8, 8), &checker(16, 8), GoldenTolerance::default())
            .unwrap_err()
            .to_string();
        assert!(e.contains("8×8") && e.contains("16×8"), "{e}");
    }
}
