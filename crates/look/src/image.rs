//! Images intégrées au moteur, sans fichier.

use se_render::{ImageData, RenderError};

/// Image intégrée au moteur : carré blanc (teinté par `Sprite::color`), pratique pour
/// prototyper sans fichier (raquettes, murs, balles…).
pub const BUILTIN_WHITE: &str = "@white";
/// Damier rose vif dessiné à la place d'une image introuvable.
pub const MISSING_IMAGE: &str = "@introuvable";

/// Image intégrée `name` ; `None` si c'est un fichier.
#[must_use]
pub fn builtin_image(name: &str) -> Option<Result<ImageData, RenderError>> {
    match name {
        BUILTIN_WHITE => Some(ImageData::from_rgba(4, 4, vec![255; 4 * 4 * 4])),
        MISSING_IMAGE => {
            let rgba = (0..64_u32)
                .flat_map(|i| {
                    if (i % 8 / 4 + i / 32) % 2 == 0 {
                        [255, 0, 200, 255]
                    } else {
                        [30, 0, 24, 255]
                    }
                })
                .collect();
            Some(ImageData::from_rgba(8, 8, rgba))
        }
        _ => None,
    }
}
