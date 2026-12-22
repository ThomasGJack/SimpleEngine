//! Aperçu éclairé d'une matière, calculé sans moteur de rendu : une plaque sous une lampe, pour
//! juger d'un coup d'œil la couleur, le relief, les reflets et la lumière émise.

use image::{Rgba, RgbaImage, imageops};

use crate::files::Baked;
use crate::program::Map;

fn linear(v: u8) -> f32 {
    (f32::from(v) / 255.0).powf(2.2)
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    v.map(|c| c / l)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Aperçu de `side` × `side` pixels.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn lit(baked: &Baked, side: u32) -> RgbaImage {
    let side = side.clamp(16, 2048);
    let maps: Vec<Option<RgbaImage>> = [Map::Color, Map::Normal, Map::Surface, Map::Emission]
        .iter()
        .map(|m| {
            let image = baked.maps.get(m)?;
            Some(if image.width() == side {
                image.clone()
            } else {
                imageops::resize(image, side, side, imageops::FilterType::Triangle)
            })
        })
        .collect();
    let at = |i: usize, x: u32, y: u32| maps[i].as_ref().map(|m| m.get_pixel(x, y).0);
    let view = [0.0, -0.35, 0.94];
    RgbaImage::from_fn(side, side, |x, y| {
        let (u, v) = (x as f32 / side as f32 - 0.5, y as f32 / side as f32 - 0.5);
        let color = at(0, x, y).map_or([0.8; 3], |c| [linear(c[0]), linear(c[1]), linear(c[2])]);
        let normal = unit(at(1, x, y).map_or([0.0, 0.0, 1.0], |n| {
            [n[0], n[1], n[2]].map(|c| f32::from(c) / 127.5 - 1.0)
        }));
        let [shade, rough, metal] = at(2, x, y).map_or([1.0, 0.8, 0.0], |s| {
            [s[0], s[1], s[2]].map(|c| f32::from(c) / 255.0)
        });
        let glow = at(3, x, y).map_or([0.0; 3], |c| [linear(c[0]), linear(c[1]), linear(c[2])]);
        let light = unit([0.6 - u * 1.2, 0.55 + v * 1.2, 0.8]);
        let half = unit(std::array::from_fn(|i| light[i] + view[i]));
        let facing = dot(normal, light).max(0.0);
        let a = rough.max(0.04).powi(2);
        let k = dot(normal, half).max(0.0).powi(2) * (a * a - 1.0) + 1.0;
        let shine = (a * a / (std::f32::consts::PI * k * k) * facing * 0.8).min(8.0);
        let mirror = 2.0 * dot(normal, view) * normal[1] - view[1];
        let sky = (0.25 + 0.6 * mirror).clamp(0.05, 1.0) * (1.0 - rough * 0.6) * shade * 0.8;
        let out: [u8; 3] = std::array::from_fn(|i| {
            let reflect = 0.04 * (1.0 - metal) + color[i] * metal;
            let c = color[i] * (1.0 - metal) * (facing + 0.22 * shade)
                + reflect * (shine + sky)
                + glow[i] * baked.sheet.emission * 3.0;
            ((c / (1.0 + c * 0.25)).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8
        });
        Rgba([out[0], out[1], out[2], 255])
    })
}

/// PNG d'une image.
///
/// # Errors
/// Encodage impossible.
pub fn png(image: &RgbaImage) -> Result<Vec<u8>, crate::PatineError> {
    let mut out = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| crate::PatineError::File(e.to_string()))?;
    Ok(out.into_inner())
}
