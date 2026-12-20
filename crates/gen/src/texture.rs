//! Textures procédurales (PNG, tuilables) teintées par le guide de style.

use image::{ImageBuffer, Rgba};
use serde::{Deserialize, Serialize};

use crate::rng::{fbm, value_noise};
use crate::{GenError, StyleGuide};

/// Sortes de texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureKind {
    /// Veines de bois.
    Bois,
    /// Pierres irrégulières.
    Pierre,
    /// Herbe.
    Herbe,
    /// Briques.
    Brique,
    /// Tuiles de toit.
    Tuiles,
    /// Tissu tissé.
    Tissu,
    /// Métal brossé.
    Metal,
    /// Eau.
    Eau,
}

impl TextureKind {
    /// Toutes les sortes.
    pub const ALL: [Self; 8] = [
        Self::Bois,
        Self::Pierre,
        Self::Herbe,
        Self::Brique,
        Self::Tuiles,
        Self::Tissu,
        Self::Metal,
        Self::Eau,
    ];

    /// Nom (`bois`, `pierre`…).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bois => "bois",
            Self::Pierre => "pierre",
            Self::Herbe => "herbe",
            Self::Brique => "brique",
            Self::Tuiles => "tuiles",
            Self::Tissu => "tissu",
            Self::Metal => "metal",
            Self::Eau => "eau",
        }
    }

    /// Depuis un nom ou un mot d'une description.
    ///
    /// # Errors
    /// Message listant les sortes.
    pub fn parse(text: &str) -> Result<Self, String> {
        let t = text.to_lowercase();
        let found = Self::ALL
            .into_iter()
            .find(|k| t.contains(k.as_str()))
            .or_else(|| {
                [
                    ("wood", Self::Bois),
                    ("stone", Self::Pierre),
                    ("grass", Self::Herbe),
                    ("brick", Self::Brique),
                    ("roof", Self::Tuiles),
                    ("toit", Self::Tuiles),
                    ("cloth", Self::Tissu),
                    ("métal", Self::Metal),
                    ("water", Self::Eau),
                ]
                .into_iter()
                .find(|(w, _)| t.contains(w))
                .map(|(_, k)| k)
            });
        found.ok_or_else(|| {
            format!(
                "texture « {text} » inconnue ; sortes : {}",
                Self::ALL.map(Self::as_str).join(", ")
            )
        })
    }

    /// Rôle de palette utilisé.
    #[must_use]
    pub fn role(self) -> &'static str {
        match self {
            Self::Bois => "bois",
            Self::Pierre | Self::Brique => "pierre",
            Self::Herbe => "feuillage",
            Self::Tuiles => "toit",
            Self::Tissu => "tissu",
            Self::Metal => "metal",
            Self::Eau => "eau",
        }
    }
}

/// Texture générée : PNG `size`×`size`, tuilable.
///
/// # Errors
/// [`GenError::Request`] si la taille n'est pas une puissance de deux entre 8 et 2048.
pub fn generate_texture(
    kind: TextureKind,
    style: &StyleGuide,
    size: u32,
    seed: u64,
) -> Result<Vec<u8>, GenError> {
    if !size.is_power_of_two() || !(8..=2048).contains(&size) {
        return Err(GenError::Request(format!(
            "taille {size} refusée : puissance de deux entre 8 et 2048"
        )));
    }
    let base = style.color(kind.role());
    let s = size as f32;
    let img = ImageBuffer::from_fn(size, size, |x, y| {
        let (u, v) = (x as f32 / s, y as f32 / s);
        let shade: f32 = match kind {
            TextureKind::Bois => {
                let n = fbm(u * 4.0, v * 16.0, seed, 4);
                let rings = ((v * 12.0 + n * 3.0) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                0.75 + 0.3 * rings * 0.6 + 0.15 * n
            }
            TextureKind::Pierre => {
                let cell = value_noise(u * 6.0, v * 6.0, seed, 6);
                let grain = fbm(u * 8.0, v * 8.0, seed + 1, 8);
                let crack = ((u * 6.0).fract().min(1.0 - (u * 6.0).fract()) * 2.0)
                    .min((v * 6.0 + cell).fract() * 2.0);
                0.7 + 0.25 * cell + 0.15 * grain - if crack < 0.08 { 0.3 } else { 0.0 }
            }
            TextureKind::Herbe => 0.7 + 0.4 * fbm(u * 16.0, v * 16.0, seed, 16),
            TextureKind::Brique | TextureKind::Tuiles => {
                let rows = if kind == TextureKind::Brique {
                    8.0
                } else {
                    6.0
                };
                let row = (v * rows).floor();
                let off = if row as i32 % 2 == 0 { 0.0 } else { 0.5 };
                let bu = (u * rows / 2.0 + off).fract();
                let bv = (v * rows).fract();
                let mortar = bu < 0.06 || bv < 0.1;
                if mortar {
                    0.55
                } else {
                    0.85 + 0.2 * value_noise(u * rows, v * rows, seed, rows as u32)
                }
            }
            TextureKind::Tissu => {
                let w = ((u * 64.0).floor() as i32 + (v * 64.0).floor() as i32) % 2;
                0.85 + if w == 0 { 0.1 } else { -0.05 } + 0.08 * fbm(u * 8.0, v * 8.0, seed, 8)
            }
            TextureKind::Metal => 0.8 + 0.25 * fbm(u * 2.0, v * 64.0, seed, 64),
            TextureKind::Eau => {
                0.8 + 0.3
                    * fbm(
                        u * 6.0 + 0.3 * fbm(u * 3.0, v * 3.0, seed, 3),
                        v * 6.0,
                        seed + 7,
                        6,
                    )
            }
        };
        let px = |c: f32| ((c * shade).clamp(0.0, 1.0) * 255.0).round() as u8;
        Rgba([px(base[0]), px(base[1]), px(base[2]), 255])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| GenError::Request(format!("encodage PNG impossible : {e}")))?;
    Ok(out.into_inner())
}
