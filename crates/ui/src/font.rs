use std::path::Path;
use std::sync::Arc;

use ab_glyph::{Font as _, FontArc, PxScale, ScaleFont, VariableFont};
#[cfg(feature = "render")]
use se_render::ImageData;

use crate::UiError;

/// Police TrueType partagée (clonage bon marché), avec des polices de secours éventuelles.
///
/// Chaque caractère est dessiné avec la première police qui le contient : la police principale
/// (ex. Manrope : latin, cyrillique) puis les secours (ex. Noto Sans CJK : japonais, chinois).
/// Les métriques de ligne viennent toujours de la police principale.
#[derive(Clone)]
pub struct Font {
    primary: FontArc,
    fonts: Arc<[FontArc]>,
    name: Arc<str>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font")
            .field("name", &self.name)
            .field("fonts", &self.fonts.len())
            .finish()
    }
}

/// Police de secours CJK livrée avec le moteur (chemin relatif au dossier des assets).
pub const CJK_FALLBACK_FONT: &str = "fonts/NotoSansCJK-subset.ttf";
/// Police principale par défaut (chemin relatif au dossier des assets).
pub const DEFAULT_FONT: &str = "fonts/Manrope.ttf";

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

    /// Police par défaut d'un dossier d'assets : [`DEFAULT_FONT`], plus [`CJK_FALLBACK_FONT`]
    /// en secours si le fichier existe (japonais, chinois).
    ///
    /// # Errors
    /// [`UiError::Font`] si la police principale manque ou si le secours est invalide.
    pub fn default_with_fallbacks(assets: impl AsRef<Path>) -> Result<Self, UiError> {
        let assets = assets.as_ref();
        let font = Self::from_file(assets.join(DEFAULT_FONT))?;
        let cjk = assets.join(CJK_FALLBACK_FONT);
        if cjk.is_file() {
            Ok(font.with_fallback(&Self::from_file(cjk)?))
        } else {
            Ok(font)
        }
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
        let font = FontArc::new(font);
        Ok(Self {
            primary: font.clone(),
            fonts: Arc::from(vec![font]),
            name: origin.into(),
        })
    }

    /// Ajoute les polices de `fallback` en secours, après les polices actuelles.
    #[must_use]
    pub fn with_fallback(&self, fallback: &Self) -> Self {
        let fonts: Vec<FontArc> = self
            .fonts
            .iter()
            .chain(fallback.fonts.iter())
            .cloned()
            .collect();
        Self {
            primary: self.primary.clone(),
            fonts: Arc::from(fonts),
            name: format!("{} + {}", self.name, fallback.name).into(),
        }
    }

    /// Nombre de polices (principale + secours).
    #[must_use]
    pub fn font_count(&self) -> usize {
        self.fonts.len()
    }

    /// Vrai si une des polices sait dessiner ce caractère.
    #[must_use]
    pub fn has_glyph(&self, c: char) -> bool {
        self.fonts.iter().any(|f| f.glyph_id(c).0 != 0)
    }

    /// Caractères de `text` qu'aucune police ne sait dessiner (affichés en carré vide).
    #[must_use]
    pub fn missing_glyphs(&self, text: &str) -> Vec<char> {
        let mut out: Vec<char> = text
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control() && !self.has_glyph(*c))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Police à utiliser pour un caractère (première qui le contient, sinon la principale).
    fn pick(&self, c: char) -> (usize, &FontArc) {
        self.fonts
            .iter()
            .enumerate()
            .find(|(_, f)| f.glyph_id(c).0 != 0)
            .unwrap_or((0, &self.primary))
    }

    fn primary(&self) -> &FontArc {
        &self.primary
    }

    /// Hauteur d'une ligne de texte à cette taille.
    #[must_use]
    pub fn line_height(&self, size: f32) -> f32 {
        let scaled = self.primary().as_scaled(PxScale::from(size));
        scaled.ascent() - scaled.descent()
    }

    /// Avance de chaque caractère (police, glyphe, position x), et largeur totale.
    fn shape(&self, text: &str, size: f32) -> (Vec<(usize, ab_glyph::GlyphId, f32)>, f32) {
        let scale = PxScale::from(size);
        let mut x = 0.0;
        let mut previous: Option<(usize, ab_glyph::GlyphId)> = None;
        let mut out = Vec::with_capacity(text.len());
        for c in text.chars() {
            let (index, font) = self.pick(c);
            let scaled = font.as_scaled(scale);
            let id = scaled.glyph_id(c);
            if let Some((prev_font, prev)) = previous
                && prev_font == index
            {
                x += scaled.kern(prev, id);
            }
            out.push((index, id, x));
            x += scaled.h_advance(id);
            previous = Some((index, id));
        }
        (out, x)
    }

    /// Largeur et hauteur d'un texte sur une ligne.
    #[must_use]
    pub fn measure(&self, text: &str, size: f32) -> (f32, f32) {
        let (_, width) = self.shape(text, size);
        (width, self.line_height(size))
    }

    #[cfg(feature = "render")]
    /// Rastérise un texte en blanc (l'alpha porte la couverture) ; la couleur vient de la teinte du sprite.
    ///
    /// # Errors
    /// Voir [`ImageData::from_rgba`] (taille nulle impossible : au moins 1×1).
    pub fn rasterize(&self, text: &str, size_px: f32) -> Result<ImageData, UiError> {
        let scale = PxScale::from(size_px);
        let ascent = self.primary().as_scaled(scale).ascent();
        let (glyphs, w) = self.shape(text, size_px);
        let h = self.line_height(size_px);
        let width = (w.ceil() as u32 + 2).max(1);
        let height = (h.ceil() as u32 + 2).max(1);
        let mut coverage = vec![0.0_f32; (width * height) as usize];
        for (index, id, x) in glyphs {
            let Some(font) = self.fonts.get(index) else {
                continue;
            };
            let glyph = id.with_scale_and_position(scale, ab_glyph::point(1.0 + x, 1.0 + ascent));
            if let Some(outline) = font.outline_glyph(glyph) {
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
