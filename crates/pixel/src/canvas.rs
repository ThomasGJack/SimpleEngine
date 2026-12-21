//! Image RGBA en mémoire (une cel : un calque d'une frame).

use crate::{PixelError, Rgba};

/// Côté maximal d'un sprite, en pixels.
pub const MAX_SIZE: u32 = 1024;

/// Grille de pixels, ligne du haut en premier, origine en haut à gauche.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<Rgba>,
}

/// Vérifie une taille de sprite.
///
/// # Errors
/// [`PixelError::BadSize`].
pub fn check_size(width: u32, height: u32) -> Result<(), PixelError> {
    if width == 0 || height == 0 || width > MAX_SIZE || height > MAX_SIZE {
        return Err(PixelError::BadSize {
            width,
            height,
            max: MAX_SIZE,
        });
    }
    Ok(())
}

impl Canvas {
    /// Image transparente.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self::filled(width, height, Rgba::TRANSPARENT)
    }

    /// Image remplie d'une couleur.
    #[must_use]
    pub fn filled(width: u32, height: u32, color: Rgba) -> Self {
        Self {
            width,
            height,
            pixels: vec![color.normalized(); width as usize * height as usize],
        }
    }

    /// Image à partir d'octets RGBA (4 par pixel).
    ///
    /// # Errors
    /// [`PixelError::BadArgument`] si la longueur ne correspond pas à la taille.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self, PixelError> {
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            return Err(PixelError::BadArgument(format!(
                "image {width}×{height} : {expected} octets RGBA attendus, {} reçus",
                rgba.len()
            )));
        }
        Ok(Self {
            width,
            height,
            pixels: rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| Rgba([c[0], c[1], c[2], c[3]]).normalized())
                .collect(),
        })
    }

    /// Largeur en pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Hauteur en pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Pixels, ligne par ligne.
    #[must_use]
    pub fn pixels(&self) -> &[Rgba] {
        &self.pixels
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        (x < self.width && y < self.height).then(|| y as usize * self.width as usize + x as usize)
    }

    /// Couleur en (x, y) ; `None` hors de l'image.
    #[must_use]
    pub fn get(&self, x: i32, y: i32) -> Option<Rgba> {
        self.index(x, y).map(|i| self.pixels[i])
    }

    /// Change un pixel (ignoré hors de l'image). Renvoie `true` s'il a changé.
    pub fn set(&mut self, x: i32, y: i32, color: Rgba) -> bool {
        let color = color.normalized();
        match self.index(x, y) {
            Some(i) if self.pixels[i] != color => {
                self.pixels[i] = color;
                true
            }
            _ => false,
        }
    }

    /// Remplit toute l'image.
    pub fn fill(&mut self, color: Rgba) {
        self.pixels.fill(color.normalized());
    }

    /// `true` si tous les pixels sont transparents.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pixels.iter().all(|p| p.alpha() == 0)
    }

    /// Octets RGBA (4 par pixel).
    #[must_use]
    pub fn to_rgba(&self) -> Vec<u8> {
        self.pixels.iter().flat_map(|p| p.0).collect()
    }

    /// Pose `other` sur cette image en (dx, dy), avec une opacité (0–255).
    pub fn blend_from(&mut self, other: &Self, dx: i32, dy: i32, opacity: u8) {
        for y in 0..other.height {
            for x in 0..other.width {
                let src = other.pixels[y as usize * other.width as usize + x as usize];
                if src.alpha() == 0 {
                    continue;
                }
                let (tx, ty) = (dx + x as i32, dy + y as i32);
                if let Some(i) = self.index(tx, ty) {
                    self.pixels[i] = src.over(self.pixels[i], opacity);
                }
            }
        }
    }

    /// Copie brute de `other` en (dx, dy) (remplace les pixels, transparence comprise).
    pub fn copy_from(&mut self, other: &Self, dx: i32, dy: i32) {
        for y in 0..other.height {
            for x in 0..other.width {
                let src = other.pixels[y as usize * other.width as usize + x as usize];
                if let Some(i) = self.index(dx + x as i32, dy + y as i32) {
                    self.pixels[i] = src;
                }
            }
        }
    }

    /// Agrandit chaque pixel en un carré de `scale`×`scale` (aperçu net).
    #[must_use]
    pub fn scaled(&self, scale: u32) -> Self {
        let scale = scale.max(1);
        let (w, h) = (self.width * scale, self.height * scale);
        let mut pixels = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h {
            for x in 0..w {
                pixels.push(
                    self.pixels[(y / scale) as usize * self.width as usize + (x / scale) as usize],
                );
            }
        }
        Self {
            width: w,
            height: h,
            pixels,
        }
    }

    /// Encode en PNG.
    ///
    /// # Errors
    /// [`PixelError::Image`].
    pub fn to_png(&self) -> Result<Vec<u8>, PixelError> {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image_rgba(&self.to_rgba(), self.width, self.height)
            .map_err(|e| PixelError::Image(e.to_string()))?;
        Ok(out)
    }

    /// Décode un PNG.
    ///
    /// # Errors
    /// [`PixelError::Image`].
    pub fn from_png(bytes: &[u8]) -> Result<Self, PixelError> {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|e| PixelError::Image(e.to_string()))?
            .into_rgba8();
        Self::from_rgba(img.width(), img.height(), img.as_raw())
    }
}

trait PngWrite {
    fn write_image_rgba(self, rgba: &[u8], w: u32, h: u32) -> image::ImageResult<()>;
}

impl<W: std::io::Write> PngWrite for image::codecs::png::PngEncoder<W> {
    fn write_image_rgba(self, rgba: &[u8], w: u32, h: u32) -> image::ImageResult<()> {
        use image::ImageEncoder as _;
        self.write_image(rgba, w, h, image::ExtendedColorType::Rgba8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_and_png_round_trip() {
        let mut c = Canvas::new(3, 2);
        assert!(c.set(2, 1, Rgba::rgb(1, 2, 3)));
        assert!(!c.set(2, 1, Rgba::rgb(1, 2, 3)));
        assert!(!c.set(5, 0, Rgba::WHITE));
        assert_eq!(c.get(2, 1), Some(Rgba::rgb(1, 2, 3)));
        assert_eq!(c.get(-1, 0), None);
        let back = Canvas::from_png(&c.to_png().unwrap()).unwrap();
        assert_eq!(back, c);
        assert_eq!(c.scaled(4).width(), 12);
        assert_eq!(c.scaled(4).get(11, 7), Some(Rgba::rgb(1, 2, 3)));
    }
}
