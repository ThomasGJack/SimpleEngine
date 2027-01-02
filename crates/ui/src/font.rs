use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont, VariableFont};
#[cfg(feature = "render")]
use se_render::ImageData;

use crate::shape::{Shaper, TextLayout, TextRequest};
use crate::{RichText, UiError};

/// Graisse des textes ordinaires (polices variables).
const NORMAL_WEIGHT: f32 = 600.0;
/// Graisse des textes en gras.
const BOLD_WEIGHT: f32 = 800.0;

/// Une police, dans ses deux graisses.
pub(crate) struct Face {
    normal: Arc<FontVec>,
    /// Même fichier en gras ; absent si la police n'a qu'une graisse (gras simulé).
    bold: Option<FontVec>,
}

impl Face {
    /// Octets du fichier, partagés avec la mise en forme.
    pub(crate) fn bytes(&self) -> Arc<dyn AsRef<[u8]> + Send + Sync> {
        Arc::new(FaceBytes(Arc::clone(&self.normal)))
    }

    /// Police à dessiner, et vrai si le gras doit être simulé.
    #[cfg(feature = "render")]
    fn weight(&self, bold: bool) -> (&FontVec, bool) {
        match (&self.bold, bold) {
            (Some(b), true) => (b, false),
            (None, true) => (&self.normal, true),
            (_, false) => (&self.normal, false),
        }
    }
}

struct FaceBytes(Arc<FontVec>);

impl AsRef<[u8]> for FaceBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// Police TrueType partagée (clonage bon marché), avec des polices de secours éventuelles.
///
/// Chaque caractère est dessiné avec la première police qui le contient : la police principale
/// (ex. Manrope : latin, cyrillique) puis les secours (ex. Noto Sans CJK : japonais, chinois).
/// Les métriques de ligne viennent toujours de la police principale.
///
/// Phase 143 : la mise en forme passe par Parley, pour toutes les écritures : lettres arabes
/// liées, signes hindis réordonnés, sens de lecture mélangés, coupure des lignes.
#[derive(Clone)]
pub struct Font {
    faces: Arc<[Arc<Face>]>,
    shaper: Arc<Mutex<Shaper>>,
    name: Arc<str>,
}

impl std::fmt::Debug for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Font")
            .field("name", &self.name)
            .field("fonts", &self.faces.len())
            .finish()
    }
}

/// Police de secours CJK livrée avec le moteur (chemin relatif au dossier des assets).
pub const CJK_FALLBACK_FONT: &str = "fonts/NotoSansCJK-subset.ttf";
/// Police principale par défaut (chemin relatif au dossier des assets).
pub const DEFAULT_FONT: &str = "fonts/Manrope.ttf";
/// Polices de secours livrées avec le moteur, dans l'ordre : arabe, hébreu, hindi, puis
/// japonais et chinois (chemins relatifs au dossier des assets).
pub const FALLBACK_FONTS: [&str; 4] = [
    "fonts/NotoSansArabic.ttf",
    "fonts/NotoSansHebrew.ttf",
    "fonts/NotoSansDevanagari.ttf",
    CJK_FALLBACK_FONT,
];

/// Polices intégrées au moteur : principale, puis secours.
const ENGINE_FONTS: [(&str, &[u8]); 5] = [
    (
        DEFAULT_FONT,
        include_bytes!("../../../assets/fonts/Manrope.ttf"),
    ),
    (
        FALLBACK_FONTS[0],
        include_bytes!("../../../assets/fonts/NotoSansArabic.ttf"),
    ),
    (
        FALLBACK_FONTS[1],
        include_bytes!("../../../assets/fonts/NotoSansHebrew.ttf"),
    ),
    (
        FALLBACK_FONTS[2],
        include_bytes!("../../../assets/fonts/NotoSansDevanagari.ttf"),
    ),
    (
        FALLBACK_FONTS[3],
        include_bytes!("../../../assets/fonts/NotoSansCJK-subset.ttf"),
    ),
];

/// Polices intégrées au moteur : chemin dans les assets et contenu du fichier.
pub fn engine_fonts() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    ENGINE_FONTS.iter().map(|(file, bytes)| (*file, *bytes))
}

/// Polices intégrées déjà lues : le HUD, le chat et les menus les partagent.
static ENGINE_CACHE: [std::sync::OnceLock<Font>; ENGINE_FONTS.len()] =
    [const { std::sync::OnceLock::new() }; ENGINE_FONTS.len()];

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

    /// Police par défaut d'un dossier d'assets : [`DEFAULT_FONT`], plus celles de
    /// [`FALLBACK_FONTS`] qui existent (arabe, hébreu, hindi, japonais, chinois).
    ///
    /// # Errors
    /// [`UiError::Font`] si la police principale manque ou si un secours est invalide.
    pub fn default_with_fallbacks(assets: impl AsRef<Path>) -> Result<Self, UiError> {
        let assets = assets.as_ref();
        Self::from_file(assets.join(DEFAULT_FONT))?.with_fallbacks_of(assets)
    }

    /// Police des textes d'un jeu : [`DEFAULT_FONT`] et [`FALLBACK_FONTS`] du dossier d'assets,
    /// ou celles intégrées au moteur quand le projet ne les a pas. Un jeu créé depuis un
    /// modèle affiche ainsi toutes les écritures sans rien copier.
    ///
    /// # Errors
    /// [`UiError::Font`] si une police du projet est illisible.
    pub fn for_project(assets: impl AsRef<Path>) -> Result<Self, UiError> {
        let assets = assets.as_ref();
        let mut faces = Vec::new();
        let mut names = Vec::new();
        for (i, (file, bytes)) in ENGINE_FONTS.iter().enumerate() {
            let own = assets.join(file);
            let font = if own.is_file() {
                Self::from_file(own)?
            } else if let Some(shared) = ENGINE_CACHE.get(i).and_then(std::sync::OnceLock::get) {
                shared.clone()
            } else {
                let font = Self::from_bytes(bytes.to_vec(), &format!("{file} (moteur)"))?;
                ENGINE_CACHE
                    .get(i)
                    .map_or(font.clone(), |c| c.get_or_init(|| font).clone())
            };
            faces.extend(font.faces.iter().cloned());
            names.push(font.name.to_string());
        }
        Ok(Self::from_faces(faces, names.join(" + ")))
    }

    /// Ajoute les polices de [`FALLBACK_FONTS`] présentes dans un dossier d'assets.
    ///
    /// # Errors
    /// [`UiError::Font`] si un secours est invalide.
    pub fn with_fallbacks_of(self, assets: impl AsRef<Path>) -> Result<Self, UiError> {
        let mut faces: Vec<Arc<Face>> = self.faces.to_vec();
        let mut name = self.name.to_string();
        for file in FALLBACK_FONTS {
            let path = assets.as_ref().join(file);
            if path.is_file() {
                let font = Self::from_file(path)?;
                faces.extend(font.faces.iter().cloned());
                name = format!("{name} + {}", font.name);
            }
        }
        Ok(Self::from_faces(faces, name))
    }

    /// Police depuis des octets en mémoire (`origin` pour les messages d'erreur).
    ///
    /// # Errors
    /// [`UiError::Font`] si les octets ne sont pas une police valide.
    pub fn from_bytes(bytes: Vec<u8>, origin: &str) -> Result<Self, UiError> {
        let load = |bytes: Vec<u8>| {
            FontVec::try_from_vec(bytes).map_err(|e| UiError::Font {
                path: origin.into(),
                reason: e.to_string(),
            })
        };
        let mut normal = load(bytes)?;
        // Une police non variable garde sa seule graisse.
        let bold = if normal.variations().iter().any(|a| &a.tag == b"wght") {
            let mut bold = load(normal.as_slice().to_vec())?;
            bold.set_variation(b"wght", BOLD_WEIGHT);
            normal.set_variation(b"wght", NORMAL_WEIGHT);
            Some(bold)
        } else {
            None
        };
        let face = Face {
            normal: Arc::new(normal),
            bold,
        };
        Ok(Self::from_faces(vec![Arc::new(face)], origin.to_owned()))
    }

    fn from_faces(faces: Vec<Arc<Face>>, name: String) -> Self {
        Self {
            shaper: Arc::new(Mutex::new(Shaper::new(
                &faces,
                (NORMAL_WEIGHT, BOLD_WEIGHT),
            ))),
            faces: Arc::from(faces),
            name: name.into(),
        }
    }

    /// Ajoute les polices de `fallback` en secours, après les polices actuelles.
    #[must_use]
    pub fn with_fallback(&self, fallback: &Self) -> Self {
        let faces = self.faces.iter().chain(fallback.faces.iter()).cloned();
        Self::from_faces(
            faces.collect(),
            format!("{} + {}", self.name, fallback.name),
        )
    }

    /// Nombre de polices (principale + secours).
    #[must_use]
    pub fn font_count(&self) -> usize {
        self.faces.len()
    }

    /// Vrai si une des polices sait dessiner ce caractère.
    #[must_use]
    pub fn has_glyph(&self, c: char) -> bool {
        self.faces.iter().any(|f| f.normal.glyph_id(c).0 != 0)
    }

    /// Caractères de `text` qu'aucune police ne sait dessiner (affichés en carré vide).
    #[must_use]
    pub fn missing_glyphs(&self, text: &str) -> Vec<char> {
        let mut out: Vec<char> = text
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control() && !invisible(*c))
            .filter(|c| !self.has_glyph(*c))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Hauteur d'une ligne de texte à cette taille.
    #[must_use]
    pub fn line_height(&self, size: f32) -> f32 {
        let (ascent, descent) = self.vertical(size);
        ascent - descent
    }

    /// Montée et descente (négative) de la police principale.
    fn vertical(&self, size: f32) -> (f32, f32) {
        self.faces.first().map_or((size, 0.0), |f| {
            let scaled = f.normal.as_scaled(PxScale::from(size));
            (scaled.ascent(), scaled.descent())
        })
    }

    /// Mise en forme d'un texte : glyphes placés, lignes, icônes. Le résultat est gardé en
    /// mémoire : redemander le même texte ne coûte presque rien.
    pub(crate) fn layout(&self, request: &TextRequest) -> Arc<TextLayout> {
        let size = f32::from_bits(request.size);
        let (ascent, descent) = self.vertical(size);
        // La taille d'une police de `ab_glyph` est la hauteur de ligne ; Parley veut le cadratin.
        let em = self
            .faces
            .first()
            .map_or(size, |f| size * em_per_height(&f.normal));
        self.shaper
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .layout(request, em, (ascent, descent))
    }

    /// Largeur et hauteur d'un texte, sans retour à la ligne automatique.
    #[must_use]
    pub fn measure(&self, text: &str, size: f32) -> (f32, f32) {
        let layout = self.layout(&TextRequest::line(RichText::plain(text), size));
        (layout.width, layout.height)
    }

    /// Largeur et hauteur d'un texte enrichi, coupé à `max_width` si elle est donnée.
    #[must_use]
    pub fn measure_rich(&self, text: &RichText, size: f32, max_width: Option<f32>) -> (f32, f32) {
        let layout = self.layout(&TextRequest::paragraph(text.clone(), size, max_width));
        (layout.width, layout.height)
    }

    /// Position horizontale du curseur de saisie avant l'octet `byte` d'un texte d'une ligne.
    #[must_use]
    pub fn caret_x(&self, text: &str, size: f32, byte: usize) -> f32 {
        let em = self
            .faces
            .first()
            .map_or(size, |f| size * em_per_height(&f.normal));
        self.shaper
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .caret_x(text, em, byte)
    }

    #[cfg(feature = "render")]
    /// Rastérise un texte en blanc (l'alpha porte la couverture) ; la couleur vient de la teinte du sprite.
    ///
    /// # Errors
    /// Voir [`ImageData::from_rgba`] (taille nulle impossible : au moins 1×1).
    pub fn rasterize(&self, text: &str, size_px: f32) -> Result<ImageData, UiError> {
        let request = TextRequest::line(RichText::plain(text), size_px);
        Ok(self.draw(&request, Ink::WHITE, 1.0)?.image)
    }

    /// Dessine un texte ; `scale` = pixels par unité, `ink` = encre des morceaux sans
    /// couleur.
    #[cfg(feature = "render")]
    pub(crate) fn draw(
        &self,
        request: &TextRequest,
        ink: Ink,
        scale: f32,
    ) -> Result<TextImage, UiError> {
        let base = ink.base;
        let layout = self.layout(request);
        let scale = scale * shrink(layout.width * scale, layout.height * scale);
        let mut outlines = Vec::with_capacity(layout.glyphs.len());
        // Zone de l'image : les lignes, plus les signes qui en dépassent (voyelles arabes et
        // hindies au-dessus et au-dessous).
        let (mut x0, mut y0) = (0.0_f32, 0.0_f32);
        let (mut x1, mut y1) = (layout.width * scale, layout.height * scale);
        for g in &layout.glyphs {
            let Some(face) = self.faces.get(g.face) else {
                continue;
            };
            let (font, fake_bold) = face.weight(g.bold);
            let em_px = layout.em * scale;
            let px = PxScale::from(em_px / em_per_height(font));
            let copies = if fake_bold { 2 } else { 1 };
            for copy in 0..copies {
                let x = g.x * scale + copy as f32 * em_px * 0.04;
                let glyph = ab_glyph::GlyphId(g.id)
                    .with_scale_and_position(px, ab_glyph::point(x, g.y * scale));
                if let Some(outline) = font.outline_glyph(glyph) {
                    let b = outline.px_bounds();
                    x0 = x0.min(b.min.x);
                    y0 = y0.min(b.min.y);
                    x1 = x1.max(b.max.x);
                    y1 = y1.max(b.max.y);
                    outlines.push((outline, g.color.unwrap_or(base)));
                }
            }
        }
        // 1 pixel de marge : le filtrage de la texture ne coupe pas les bords.
        let origin = (x0.floor() - 1.0, y0.floor() - 1.0);
        let width = ((x1.ceil() - origin.0) as u32 + 1).max(1);
        let height = ((y1.ceil() - origin.1) as u32 + 1).max(1);
        let mut canvas = Canvas::new(width, height, ink);
        for (outline, color) in outlines {
            let b = outline.px_bounds();
            let (dx, dy) = ((b.min.x - origin.0) as i64, (b.min.y - origin.1) as i64);
            outline.draw(|x, y, c| canvas.add(dx + i64::from(x), dy + i64::from(y), c, color));
        }
        for line in &layout.underlines {
            let color = line.color.unwrap_or(base);
            let top = (line.y * scale - origin.1).round() as i64;
            let thick = ((layout.em * scale * 0.07).round() as i64).max(1);
            let (from, to) = (line.x0 * scale - origin.0, line.x1 * scale - origin.0);
            for y in top..top + thick {
                for x in from.round() as i64..to.round() as i64 {
                    canvas.add(x, y, 1.0, color);
                }
            }
        }
        Ok(TextImage {
            image: canvas.into_image()?,
            origin,
            scale,
        })
    }
}

/// Encre d'un texte.
#[cfg(feature = "render")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Ink {
    /// Couleur sRGB écrite dans l'image.
    pub(crate) base: [u8; 3],
    /// L'image sera teintée d'une couleur sombre au dessin.
    pub(crate) dark: bool,
}

#[cfg(feature = "render")]
impl Ink {
    pub(crate) const WHITE: Self = Self {
        base: [255; 3],
        dark: false,
    };

    /// Couleur plus proche du noir que du blanc à l'œil.
    pub(crate) fn is_dark([r, g, b]: [u8; 3]) -> bool {
        0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) < 127.5
    }
}

/// Texte dessiné : `origin` = position du coin de l'image par rapport au coin du texte (pixels).
#[cfg(feature = "render")]
pub(crate) struct TextImage {
    pub(crate) image: ImageData,
    pub(crate) origin: (f32, f32),
    /// Pixels par unité de l'image : moins que demandé pour un texte démesuré.
    pub(crate) scale: f32,
}

/// Plus long côté d'une image de texte, et plus grande surface (pixels). Au-delà, la mémoire
/// manque et le programme entier s'arrête : mieux vaut un texte flou.
#[cfg(feature = "render")]
const LARGEST_IMAGE: (f32, f32) = (8_000.0, 16e6);

/// Réduction d'une image de `width` × `height` pixels pour tenir dans [`LARGEST_IMAGE`] ; 1 pour un
/// texte ordinaire.
#[cfg(feature = "render")]
fn shrink(width: f32, height: f32) -> f32 {
    let (side, area) = LARGEST_IMAGE;
    let longest = (side / width.max(height).max(1.0)).min(1.0);
    longest.min((area / (width * height).max(1.0)).sqrt())
}

#[cfg(feature = "render")]
struct Canvas {
    width: u32,
    height: u32,
    ink: Ink,
    pixels: Vec<([u8; 3], f32)>,
}

#[cfg(feature = "render")]
impl Canvas {
    fn new(width: u32, height: u32, ink: Ink) -> Self {
        Self {
            width,
            height,
            ink,
            pixels: vec![(ink.base, 0.0); width as usize * height as usize],
        }
    }

    fn add(&mut self, x: i64, y: i64, coverage: f32, color: [u8; 3]) {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return;
        };
        if x >= self.width || y >= self.height || coverage <= 0.0 {
            return;
        }
        let i = y as usize * self.width as usize + x as usize;
        if let Some((rgb, alpha)) = self.pixels.get_mut(i) {
            // Deux morceaux de couleurs différentes se touchent : le plus présent l'emporte.
            if coverage > *alpha {
                *rgb = color;
            }
            *alpha = (*alpha + coverage).min(1.0);
        }
    }

    fn into_image(self) -> Result<ImageData, UiError> {
        let rgba = self
            .pixels
            .iter()
            .flat_map(|(rgb, a)| {
                let [r, g, b] = *rgb;
                // Le mélange se fait en lumière : un bord à moitié couvert par une encre sombre
                // resterait presque clair, et un petit texte noir sur un bouton clair pâlirait.
                let dark = Ink::is_dark(*rgb) || (self.ink.dark && *rgb == self.ink.base);
                let a = if dark { 1.0 - (1.0 - a).powf(2.2) } else { *a };
                [r, g, b, (a * 255.0).round() as u8]
            })
            .collect();
        Ok(ImageData::from_rgba(self.width, self.height, rgba)?)
    }
}

/// Cadratin / hauteur de ligne d'une police.
fn em_per_height(font: &FontVec) -> f32 {
    let height = font.height_unscaled();
    match font.units_per_em() {
        Some(upem) if height > 0.0 => upem / height,
        _ => 1.0,
    }
}

/// Caractères qui guident la mise en forme sans se dessiner (sens de lecture, liaisons).
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

#[cfg(all(test, feature = "render"))]
mod ink_tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Une taille démesurée demandait des millions de gigaoctets et fermait le programme.
    #[test]
    fn a_huge_text_stays_drawable() {
        let (_, bytes) = engine_fonts().next().unwrap();
        let font = Font::from_bytes(bytes.to_vec(), "essai").unwrap();
        let drawn = |size: f32, text: &str| {
            let request = TextRequest::line(RichText::plain(text), size);
            font.draw(&request, Ink::WHITE, 1.5).unwrap()
        };
        assert_eq!(drawn(40.0, "Bonjour").scale, 1.5);
        for (size, text) in [
            (1e9, "Bonjour"),
            (f32::MAX, "Bonjour"),
            (40.0, &"mot ".repeat(5_000)),
        ] {
            let text = drawn(size, text);
            let (w, h) = (text.image.width(), text.image.height());
            assert!(
                text.scale > 0.0 && w <= 8_192 && h <= 8_192,
                "{size} : {w} × {h}"
            );
        }
    }

    /// Un texte sombre garde des bords aussi marqués qu'un texte clair.
    #[test]
    fn dark_text_keeps_its_weight() {
        let edge = |ink: Ink| {
            let mut canvas = Canvas::new(1, 1, ink);
            canvas.add(0, 0, 0.5, ink.base);
            canvas.into_image().unwrap().rgba()[3]
        };
        assert_eq!(edge(Ink::WHITE), 128);
        let tinted = Ink {
            dark: true,
            ..Ink::WHITE
        };
        assert_eq!(edge(tinted), 200);
        let black = Ink {
            base: [10; 3],
            dark: false,
        };
        assert_eq!(edge(black), 200);
    }
}
