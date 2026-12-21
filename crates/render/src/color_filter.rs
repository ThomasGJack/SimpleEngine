//! Filtres de couleur d'accessibilité (phase 64) : types et matrices dans [`se_color`],
//! réexportés ici ; ce module ajoute l'application à une image ([`filter_image`]).

use se_color::{ColorMatrix, apply_color_matrix};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_keeps_image() -> Result<(), crate::RenderError> {
        let img = crate::ImageData::from_rgba(1, 1, vec![200, 10, 30, 255])?;
        let out = filter_image(&img, &se_color::IDENTITY);
        assert_eq!(out.rgba(), img.rgba());
        Ok(())
    }
}
