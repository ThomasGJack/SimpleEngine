//! Globes vus de l'espace : relief, océans et nuages tirés d'un bruit, sans fichier.

use glam::Vec3;

use super::{MaterialData, ModelData};
use crate::ImageData;

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 512;

fn hash(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (cell.x as i32, cell.y as i32, cell.z as i32);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let edge = |dy: i32, dz: i32| mix(hash(x, y + dy, z + dz), hash(x + 1, y + dy, z + dz), u.x);
    mix(
        mix(edge(0, 0), edge(1, 0), u.y),
        mix(edge(0, 1), edge(1, 1), u.y),
        u.z,
    )
}

fn fbm(mut p: Vec3, octaves: u32) -> f32 {
    let (mut sum, mut amp) = (0.0, 0.5);
    for _ in 0..octaves {
        sum += noise(p) * amp;
        p = p * 2.03 + Vec3::new(1.7, 9.2, 3.1);
        amp *= 0.5;
    }
    sum
}

/// Couleur (sRGB, 0 à 1) d'une planète habitable en `n`.
fn blue(n: Vec3) -> Vec3 {
    let land = fbm(n * 2.1 + Vec3::splat(8.0), 7) - 0.5;
    let cold = (n.y.abs() + 0.12 * (fbm(n * 6.0, 4) - 0.5)).clamp(0.0, 1.0);
    let mut color = if land < 0.0 {
        let shore = (1.0 + land * 14.0).clamp(0.0, 1.0);
        Vec3::new(0.03, 0.12, 0.30).lerp(Vec3::new(0.08, 0.32, 0.44), shore)
    } else {
        let dry =
            (fbm(n * 3.3 + Vec3::splat(11.0), 5) * 2.2 - 0.6 - (cold - 0.35).abs()).clamp(0.0, 1.0);
        let green = Vec3::new(0.16, 0.28, 0.12).lerp(Vec3::new(0.58, 0.48, 0.32), dry);
        green.lerp(
            Vec3::new(0.42, 0.38, 0.34),
            (land * 6.0 - 1.2).clamp(0.0, 1.0),
        )
    };
    color = color.lerp(Vec3::splat(0.93), ((cold - 0.86) * 14.0).clamp(0.0, 1.0));
    // Nuages, étirés par la rotation.
    let swirl = Vec3::new(n.x, n.y * 2.4, n.z) * 3.4;
    let warp = Vec3::new(fbm(swirl, 3), fbm(swirl + Vec3::splat(7.0), 3), 0.0);
    let cloud = ((fbm(swirl + warp * 2.0, 6) - 0.5) * 5.0).clamp(0.0, 0.92);
    color.lerp(Vec3::splat(0.95), cloud)
}

/// Couleur d'un astre sans air : roche grise, mers sombres et cratères.
fn grey(n: Vec3) -> Vec3 {
    let mare = ((fbm(n * 1.7 + Vec3::splat(3.0), 5) - 0.46) * 6.0).clamp(0.0, 1.0);
    let mut shade = 0.42 + 0.2 * mare + 0.18 * (fbm(n * 14.0, 5) - 0.5);
    for scale in [5.0f32, 11.0, 23.0] {
        let p = n * scale;
        let cell = p.floor();
        let id = (cell.x as i32, cell.y as i32, cell.z as i32);
        let jitter = Vec3::new(
            hash(id.0, id.1, id.2 + 91),
            hash(id.0, id.1 + 57, id.2),
            hash(id.0 + 33, id.1, id.2),
        );
        let center = cell + Vec3::splat(0.3) + jitter * 0.4;
        let size = 0.12 + 0.16 * hash(id.0 + 7, id.1 + 5, id.2 + 3);
        let d = p.distance(center) / size;
        if d < 1.0 {
            shade += if d > 0.8 { 0.1 } else { -0.07 };
        }
    }
    Vec3::new(shade, shade * 0.98, shade * 0.94).clamp(Vec3::splat(0.08), Vec3::ONE)
}

/// Globe de 1 m de diamètre ; `alive` : océans, terres et nuages.
pub(super) fn planet(name: &str, alive: bool) -> ModelData {
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        let v = (y as f32 + 0.5) / HEIGHT as f32;
        let (radius, height) = (v * std::f32::consts::PI).sin_cos();
        for x in 0..WIDTH {
            let u = (x as f32 + 0.5) / WIDTH as f32;
            let (sin, cos) = (u * std::f32::consts::TAU).sin_cos();
            // Les mêmes axes que ceux de la sphère.
            let n = Vec3::new(radius * cos, height, -radius * sin);
            let color = if alive { blue(n) } else { grey(n) };
            rgba.extend((color * 255.0).round().to_array().map(|c| c as u8));
            rgba.push(255);
        }
    }
    let mut model = ModelData::globe(name, 1.0, [1.0; 4], (256, 512));
    if let Ok(image) = ImageData::from_rgba(WIDTH, HEIGHT, rgba) {
        model.images.push(image);
        model.materials = vec![MaterialData {
            name: name.to_owned(),
            base_color_texture: Some(0),
            metallic: 0.0,
            roughness: 0.9,
            ..MaterialData::default()
        }];
    }
    model
}
