//! Filtres de couleur d'accessibilité (phase 64) : une matrice 3×3 appliquée à toute l'image
//! 2D ([`crate::SpriteRenderer::color_matrix`]).
//!
//! - **Correction** (pour les joueurs) : « daltonisation » — l'information de couleur perdue
//!   par l'œil est déplacée vers des axes encore perçus.
//! - **Simulation** (pour les créateurs et l'IA) : montre ce que voit une personne daltonienne,
//!   pour vérifier qu'un jeu reste lisible (ex. capture MCP).
//!
//! Matrices de simulation : Machado, Oliveira et Fernandes (2009), sévérité 1, RGB linéaire.

use serde::{Deserialize, Serialize};

/// Matrice 3×3 en lignes (RGB linéaire).
pub type ColorMatrix = [[f32; 3]; 3];

/// Matrice identité (aucun filtre).
pub const IDENTITY: ColorMatrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Type de vision des couleurs visé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorFilter {
    /// Aucun filtre.
    #[default]
    None,
    /// Protanopie (rouge peu perçu).
    Protanopia,
    /// Deutéranopie (vert peu perçu, la plus fréquente).
    Deuteranopia,
    /// Tritanopie (bleu peu perçu).
    Tritanopia,
    /// Niveaux de gris (achromatopsie ; aussi utile pour vérifier les contrastes).
    Grayscale,
}

/// Mode d'application du filtre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorFilterMode {
    /// Corrige les couleurs pour une personne daltonienne.
    #[default]
    Correction,
    /// Simule la vision daltonienne (vérification par un créateur ou par l'IA).
    Simulation,
}

impl ColorFilter {
    /// Tous les filtres, dans l'ordre des menus.
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Protanopia,
        Self::Deuteranopia,
        Self::Tritanopia,
        Self::Grayscale,
    ];

    /// Nom court (fichiers, MCP) : `none`, `protanopia`…
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Protanopia => "protanopia",
            Self::Deuteranopia => "deuteranopia",
            Self::Tritanopia => "tritanopia",
            Self::Grayscale => "grayscale",
        }
    }

    /// Filtre depuis son nom court.
    ///
    /// # Errors
    /// Message listant les noms acceptés.
    pub fn from_name(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|f| f.name() == name)
            .ok_or_else(|| {
                format!(
                    "filtre de couleur « {name} » inconnu ; filtres : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Filtre suivant (boucle), pour un menu gauche/droite.
    #[must_use]
    pub fn next(self, step: i32) -> Self {
        let n = Self::ALL.len() as i32;
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0) as i32;
        Self::ALL[((i + step).rem_euclid(n)) as usize]
    }

    /// Matrice de simulation de cette vision.
    #[must_use]
    pub fn simulation(self) -> ColorMatrix {
        match self {
            Self::None => IDENTITY,
            Self::Protanopia => [
                [0.152_286, 1.052_583, -0.204_868],
                [0.114_503, 0.786_281, 0.099_216],
                [-0.003_882, -0.048_116, 1.051_998],
            ],
            Self::Deuteranopia => [
                [0.367_322, 0.860_646, -0.227_968],
                [0.280_085, 0.672_501, 0.047_413],
                [-0.011_820, 0.042_940, 0.968_881],
            ],
            Self::Tritanopia => [
                [1.255_528, -0.076_749, -0.178_779],
                [-0.078_411, 0.930_809, 0.147_602],
                [0.004_733, 0.691_367, 0.303_900],
            ],
            Self::Grayscale => {
                let l = [0.2126, 0.7152, 0.0722];
                [l, l, l]
            }
        }
    }

    /// Matrice de correction (daltonisation) : `I + E·(I − S)`, où `S` est la simulation et `E`
    /// redistribue l'erreur sur les canaux encore perçus.
    #[must_use]
    pub fn correction(self) -> ColorMatrix {
        let error: ColorMatrix = match self {
            // Rien à redistribuer : le niveau de gris est volontaire.
            Self::None | Self::Grayscale => return self.simulation(),
            Self::Protanopia | Self::Deuteranopia => {
                [[0.0, 0.0, 0.0], [0.7, 1.0, 0.0], [0.7, 0.0, 1.0]]
            }
            Self::Tritanopia => [[1.0, 0.0, 0.7], [0.0, 1.0, 0.7], [0.0, 0.0, 0.0]],
        };
        let lost = sub(&IDENTITY, &self.simulation());
        add(&IDENTITY, &mul(&error, &lost))
    }

    /// Matrice finale : mode choisi, puis mélange avec l'identité selon `strength` (0 à 1).
    #[must_use]
    pub fn matrix(self, mode: ColorFilterMode, strength: f32) -> ColorMatrix {
        let full = match mode {
            ColorFilterMode::Correction => self.correction(),
            ColorFilterMode::Simulation => self.simulation(),
        };
        let t = strength.clamp(0.0, 1.0);
        let mut out = IDENTITY;
        for (r, row) in out.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v += (full[r][c] - *v) * t;
            }
        }
        out
    }
}

/// Applique une matrice à une couleur RGB linéaire (sans borner).
#[must_use]
pub fn apply_color_matrix(m: &ColorMatrix, rgb: [f32; 3]) -> [f32; 3] {
    let row = |r: &[f32; 3]| r[0] * rgb[0] + r[1] * rgb[1] + r[2] * rgb[2];
    [row(&m[0]), row(&m[1]), row(&m[2])]
}

/// Applique une matrice à une image RGBA sRGB (capture d'écran) : conversion en linéaire,
/// matrice, retour en sRGB. Sert à simuler une vision daltonienne sur une capture MCP.
#[must_use]
pub fn filter_image(image: &crate::ImageData, m: &ColorMatrix) -> crate::ImageData {
    let to_linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let to_srgb = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    let lut: Vec<f32> = (0..=255u8).map(to_linear).collect();
    let mut rgba = image.rgba().to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        let lin = [
            lut[px[0] as usize],
            lut[px[1] as usize],
            lut[px[2] as usize],
        ];
        let out = apply_color_matrix(m, lin);
        px[0] = to_srgb(out[0]);
        px[1] = to_srgb(out[1]);
        px[2] = to_srgb(out[2]);
    }
    crate::ImageData::from_rgba(image.width(), image.height(), rgba)
        .unwrap_or_else(|_| image.clone())
}

fn mul(a: &ColorMatrix, b: &ColorMatrix) -> ColorMatrix {
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

fn add(a: &ColorMatrix, b: &ColorMatrix) -> ColorMatrix {
    let mut out = *a;
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v += b[r][c];
        }
    }
    out
}

fn sub(a: &ColorMatrix, b: &ColorMatrix) -> ColorMatrix {
    let mut out = *a;
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v -= b[r][c];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
    }

    #[test]
    fn white_and_black_are_preserved() {
        for f in ColorFilter::ALL {
            for mode in [ColorFilterMode::Correction, ColorFilterMode::Simulation] {
                let m = f.matrix(mode, 1.0);
                assert!(
                    close(apply_color_matrix(&m, [1.0; 3]), [1.0; 3]),
                    "{f:?} {mode:?}"
                );
                assert_eq!(apply_color_matrix(&m, [0.0; 3]), [0.0; 3]);
            }
        }
    }

    #[test]
    fn deuteranopia_confuses_red_and_green_and_correction_separates_them() {
        let red = [1.0, 0.0, 0.0];
        let green = [0.0, 1.0, 0.0];
        let sim = ColorFilter::Deuteranopia.simulation();
        let dist = |a: [f32; 3], b: [f32; 3]| {
            a.iter()
                .zip(b)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f32>()
                .sqrt()
        };
        let seen = dist(
            apply_color_matrix(&sim, red),
            apply_color_matrix(&sim, green),
        );
        // Après correction puis vision daltonienne, rouge et vert sont plus distincts.
        let corr = ColorFilter::Deuteranopia.correction();
        let seen_corrected = dist(
            apply_color_matrix(&sim, apply_color_matrix(&corr, red)),
            apply_color_matrix(&sim, apply_color_matrix(&corr, green)),
        );
        assert!(seen_corrected > seen, "{seen_corrected} <= {seen}");
    }

    #[test]
    fn strength_and_names() {
        assert_eq!(
            ColorFilter::Tritanopia.matrix(ColorFilterMode::Correction, 0.0),
            IDENTITY
        );
        let g = ColorFilter::Grayscale.matrix(ColorFilterMode::Correction, 1.0);
        let v = apply_color_matrix(&g, [1.0, 0.0, 0.0]);
        assert!(close(v, [0.2126; 3]));
        assert_eq!(
            ColorFilter::from_name("deuteranopia"),
            Ok(ColorFilter::Deuteranopia)
        );
        assert!(
            ColorFilter::from_name("rouge")
                .unwrap_err()
                .contains("protanopia")
        );
        assert_eq!(ColorFilter::None.next(-1), ColorFilter::Grayscale);
    }
}
