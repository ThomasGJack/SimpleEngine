use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Fit, RichText};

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

/// Image RGBA calculée par le jeu (carte d'un monde). Son numéro reste le même quand son contenu
/// change : le rendu met à jour la même texture.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    id: u64,
    revision: u64,
    size: (u32, u32),
    rgba: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Picture {{ id: {}, revision: {}, size: {:?} }}",
            self.id, self.revision, self.size
        )
    }
}

impl Picture {
    /// Image `width` × `height` (sRGB, 4 octets par pixel, ligne du haut d'abord). `None` si la
    /// taille ne correspond pas aux données.
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        (width > 0 && height > 0 && rgba.len() == width as usize * height as usize * 4).then(|| {
            Self {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                revision: 0,
                size: (width, height),
                rgba,
            }
        })
    }

    /// Même image avec un nouveau contenu. `None` si les données n'ont pas la bonne longueur.
    #[must_use]
    pub fn updated(&self, width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let mut new = Self::new(width, height, rgba)?;
        new.id = self.id;
        new.revision = self.revision + 1;
        Some(new)
    }

    /// Numéro, unique pendant la vie du programme.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Augmente à chaque changement de contenu.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Taille en pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Pixels sRGB, ligne du haut d'abord.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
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
    /// Texte enrichi ou sur plusieurs lignes (phase 143), mis en forme dans `rect`.
    Paragraph {
        /// Zone donnée au texte.
        rect: Rect,
        /// Contenu : morceaux gras, colorés, soulignés, icônes.
        text: RichText,
        /// Taille de police (unités virtuelles).
        size: f32,
        /// Couleur des morceaux qui n'ont pas la leur.
        color: Color,
        /// Retour à la ligne automatique à la largeur de `rect`.
        wrap: bool,
        /// Lignes collées à droite (interface en miroir).
        right: bool,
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
    /// Image calculée par le jeu (carte), dont on montre une partie, éventuellement tournée,
    /// dans un cadre qui ne bouge pas (phase 144).
    Picture {
        /// Cadre.
        rect: Rect,
        /// Image.
        picture: Arc<Picture>,
        /// Partie affichée `[u0, v0, u1, v1]`.
        uv: [f32; 4],
        /// Rotation de l'image dans le cadre (radians, sens anti-horaire).
        rotation: f32,
        /// Rayon des coins (moitié du côté = disque).
        radius: f32,
    },
    /// Rectangle plein tourné autour de son centre (flèches et losanges d'une carte).
    Shape {
        /// Centre.
        center: glam::Vec2,
        /// Largeur, hauteur.
        size: glam::Vec2,
        /// Rotation (radians, sens horaire à l'écran).
        rotation: f32,
        /// Couleur.
        color: Color,
    },
    /// Arc de cercle (cadran d'un compteur).
    Arc {
        /// Centre.
        center: glam::Vec2,
        /// Rayon extérieur.
        radius: f32,
        /// Épaisseur, vers l'intérieur.
        width: f32,
        /// Départ, en radians depuis le haut, sens horaire.
        start: f32,
        /// Ouverture, en radians, sens horaire.
        sweep: f32,
        /// Couleur.
        color: Color,
    },
    /// Image PNG.
    Image {
        /// Zone.
        rect: Rect,
        /// Chemin du PNG.
        path: String,
        /// Teinte.
        tint: Color,
        /// Place dans la zone.
        fit: Fit,
    },
}

impl DrawCmd {
    /// Texte affiché, sans balise ni icône (`None` pour une forme ou une image).
    #[must_use]
    pub fn text(&self) -> Option<String> {
        match self {
            Self::Text { text, .. } => Some(text.clone()),
            Self::Paragraph { text, .. } => Some(text.to_plain()),
            _ => None,
        }
    }

    /// Zone de la primitive (`None` pour une forme tournée ou un arc, placés par leur centre).
    pub fn rect_mut(&mut self) -> Option<&mut Rect> {
        Some(match self {
            Self::Rect { rect, .. }
            | Self::Text { rect, .. }
            | Self::Paragraph { rect, .. }
            | Self::RoundRect { rect, .. }
            | Self::Picture { rect, .. }
            | Self::Image { rect, .. } => rect,
            Self::Shape { .. } | Self::Arc { .. } => return None,
        })
    }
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
