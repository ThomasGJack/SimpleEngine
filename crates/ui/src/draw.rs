/// Couleur RGBA linéaire (0 à 1).
pub type Color = [f32; 4];

/// Couleur sRGB (comme dans un éditeur d'image, 0 à 1) → couleur linéaire attendue par le rendu.
#[must_use]
pub fn srgb(r: f32, g: f32, b: f32, a: f32) -> Color {
    let lin = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [lin(r), lin(g), lin(b), a]
}

/// Couleur depuis un code hexadécimal sRGB `0xRRGGBB` et une opacité.
#[must_use]
pub fn hex(rgb: u32, alpha: f32) -> Color {
    let c = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
    srgb(c(16), c(8), c(0), alpha)
}

/// Rectangle en unités UI virtuelles (origine en haut à gauche, Y vers le bas).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Bord gauche.
    pub x: f32,
    /// Bord haut.
    pub y: f32,
    /// Largeur.
    pub w: f32,
    /// Hauteur.
    pub h: f32,
}

impl Rect {
    /// Centre du rectangle.
    #[must_use]
    pub fn center(&self) -> glam::Vec2 {
        glam::Vec2::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }

    /// Vrai si le point est dans le rectangle.
    #[must_use]
    pub fn contains(&self, p: glam::Vec2) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }

    /// Rectangle rétréci de `d` de chaque côté.
    #[must_use]
    pub fn inset(&self, d: f32) -> Self {
        Self {
            x: self.x + d,
            y: self.y + d,
            w: (self.w - 2.0 * d).max(0.0),
            h: (self.h - 2.0 * d).max(0.0),
        }
    }
}

/// Primitive de dessin produite par [`crate::Ui::draw_list`], dans l'ordre (fond d'abord).
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCmd {
    /// Rectangle plein.
    Rect {
        /// Zone.
        rect: Rect,
        /// Couleur.
        color: Color,
    },
    /// Texte sur une ligne ; `rect.x/y` = coin haut gauche du texte.
    Text {
        /// Zone occupée par le texte.
        rect: Rect,
        /// Contenu.
        text: String,
        /// Taille de police (unités virtuelles).
        size: f32,
        /// Couleur.
        color: Color,
    },
    /// Rectangle aux coins arrondis (`radius` = 0 : rectangle ; `radius` ≥ moitié du côté : pastille ou disque).
    RoundRect {
        /// Zone.
        rect: Rect,
        /// Couleur.
        color: Color,
        /// Rayon des coins (unités virtuelles).
        radius: f32,
    },
    /// Image PNG.
    Image {
        /// Zone.
        rect: Rect,
        /// Chemin du PNG.
        path: String,
        /// Teinte.
        tint: Color,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_conversion() {
        assert_eq!(hex(0xffffff, 1.0), [1.0; 4]);
        assert_eq!(hex(0x000000, 0.5), [0.0, 0.0, 0.0, 0.5]);
        let mid = srgb(0.5, 0.5, 0.5, 1.0)[0];
        assert!((mid - 0.214).abs() < 0.001, "{mid}");
    }
}
