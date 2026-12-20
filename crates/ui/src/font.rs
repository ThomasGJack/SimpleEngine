use std::path::Path;
use std::sync::Arc;

use ab_glyph::{Font as _, FontArc, PxScale, ScaleFont, VariableFont};
#[cfg(feature = "render")]
use se_render::ImageData;

use crate::UiError;

/// Police TrueType partagée (clonage bon marché).
#[derive(Clone)]
pub struct Font {
    font: FontArc,
    name: Arc<str>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font").field("name", &self.name).finish()
    }
}

impl Font {
    /// Charge une police `.ttf` / `.otf`. Police variable : graisse 600 (semi-gras), lisible en jeu.
    ///
    /// # Errors
    /// [`UiError::Font`] si le fichier est absent ou invalide.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, UiError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| UiError::Font {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        Self::from_bytes(bytes, &path.display().to_string())
    }

    /// Police depuis des octets en mémoire (`origin` pour les messages d'erreur).
    ///
    /// # Errors
    /// [`UiError::Font`] si les octets ne sont pas une police valide.
    pub fn from_bytes(bytes: Vec<u8>, origin: &str) -> Result<Self, UiError> {
        let mut font = ab_glyph::FontVec::try_from_vec(bytes).map_err(|e| UiError::Font {
            path: origin.into(),
            reason: e.to_string(),
        })?;
        // Sans effet sur une police non variable.
        font.set_variation(b"wght", 600.0);
        Ok(Self {
            font: FontArc::new(font),
            name: origin.into(),
        })
    }

    /// Hauteur d'une ligne de texte à cette taille.
    #[must_use]
    pub fn line_height(&self, size: f32) -> f32 {
        let scaled = self.font.as_scaled(PxScale::from(size));
        scaled.ascent() - scaled.descent()
    }

    /// Largeur et hauteur d'un texte sur une ligne.
    #[must_use]
    pub fn measure(&self, text: &str, size: f32) -> (f32, f32) {
        let scaled = self.font.as_scaled(PxScale::from(size));
        let mut width = 0.0;
        let mut previous = None;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(prev) = previous {
                width += scaled.kern(prev, id);
            }
            width += scaled.h_advance(id);
            previous = Some(id);
        }
        (width, scaled.ascent() - scaled.descent())
    }

    #[cfg(feature = "render")]
    /// Rastérise un texte en blanc (l'alpha porte la couverture) ; la couleur vient de la teinte du sprite.
    ///
    /// # Errors
    /// Voir [`ImageData::from_rgba`] (taille nulle impossible : au moins 1×1).
    pub fn rasterize(&self, text: &str, size_px: f32) -> Result<ImageData, UiError> {
        let scaled = self.font.as_scaled(PxScale::from(size_px));
        let (w, h) = self.measure(text, size_px);
        let width = (w.ceil() as u32 + 2).max(1);
        let height = (h.ceil() as u32 + 2).max(1);
        let mut coverage = vec![0.0_f32; (width * height) as usize];
        let mut x = 1.0;
        let mut previous = None;
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(prev) = previous {
                x += scaled.kern(prev, id);
            }
            let glyph = id.with_scale_and_position(
                PxScale::from(size_px),
                ab_glyph::point(x, 1.0 + scaled.ascent()),
            );
            x += scaled.h_advance(id);
            previous = Some(id);
            if let Some(outline) = self.font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|gx, gy, c| {
                    let px = bounds.min.x as i64 + i64::from(gx);
                    let py = bounds.min.y as i64 + i64::from(gy);
                    if px >= 0 && py >= 0 && (px as u32) < width && (py as u32) < height {
                        let i = (py as u32 * width + px as u32) as usize;
                        if let Some(v) = coverage.get_mut(i) {
                            *v = (*v + c).min(1.0);
                        }
                    }
                });
            }
        }
        let rgba = coverage
            .iter()
            .flat_map(|c| [255, 255, 255, (c * 255.0).round() as u8])
            .collect();
        Ok(ImageData::from_rgba(width, height, rgba)?)
    }
}
