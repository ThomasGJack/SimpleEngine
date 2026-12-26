//! Matières Patine (phase 172) : images d'un dossier `.patine` prêtes à habiller un modèle.

use std::collections::HashSet;

use glam::Vec3;
use se_ecs::PatineSheet;
use se_render::{ImageData, RenderError, SurfaceImages};

/// Tailles différentes d'un même objet habillé avant d'arrondir davantage.
const FINE_SIZES: usize = 48;

/// Images dont le rendu se sert, parmi celles de la fiche.
pub const PATINE_MAPS: [&str; 4] = ["color", "normal", "surface", "emission"];

/// Réunit les images d'une matière ; `map` donne une image par son nom (voir [`PATINE_MAPS`]).
///
/// # Errors
/// Image illisible.
pub fn patine_images(
    sheet: &PatineSheet,
    map: impl Fn(&str) -> Result<Option<ImageData>, RenderError>,
) -> Result<SurfaceImages, RenderError> {
    let map = |name: &str| {
        if sheet.maps.iter().any(|m| m == name) {
            map(name)
        } else {
            Ok(None)
        }
    };
    Ok(SurfaceImages {
        color: map("color")?.map_or_else(|| ImageData::from_rgba(1, 1, vec![255; 4]), Ok)?,
        normal: map("normal")?,
        surface: map("surface")?,
        emission: map("emission")?,
        emission_strength: sheet.emission,
        normal_strength: sheet.normal,
        transparent: sheet.transparent,
        relief: sheet.relief(),
    })
}

/// Échelle à 5 % près, pour que des objets de tailles voisines partagent un modèle ; à 40 % près
/// quand `sizes`, les tailles déjà vues, en compte trop. Une échelle de 1 reste exacte.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn patine_scale(scale: Vec3, sizes: &mut HashSet<[i32; 3]>) -> Vec3 {
    let at = |step: f32| {
        scale
            .abs()
            .max(Vec3::splat(1e-3))
            .min(Vec3::splat(1e4))
            .to_array()
            .map(|s| (s.ln() / step).round() as i32)
    };
    let mut step = 0.05;
    let mut key = at(step);
    if !sizes.contains(&key) {
        if sizes.len() < FINE_SIZES {
            sizes.insert(key);
        } else {
            step = 0.4;
            key = at(step);
        }
    }
    Vec3::from_array(key.map(|k| (k as f32 * step).exp()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_sizes_share_a_model_and_many_sizes_stay_bounded() {
        let mut sizes = HashSet::new();
        assert_eq!(patine_scale(Vec3::ONE, &mut sizes), Vec3::ONE);
        assert_eq!(
            patine_scale(Vec3::splat(2.0), &mut sizes),
            patine_scale(Vec3::splat(2.03), &mut sizes)
        );
        let all: HashSet<String> = (1..5000_u16)
            .map(|i| patine_scale(Vec3::splat(f32::from(i) * 0.01), &mut sizes).to_string())
            .collect();
        assert!(all.len() < 80, "{} tailles", all.len());
    }
}
