//! Effets 2D calculés côté CPU : parallax, météo, normal map générée.
//!
//! Tout est déterministe : mêmes paramètres et même temps ⇒ mêmes sprites (deux clients qui
//! partagent l'heure du serveur voient la même pluie).

use glam::Vec2;
use se_render::{ImageData, RenderError, TextureId};

use crate::Sprite2d;

/// Copies d'un sprite de décor en parallax, pour une caméra centrée en `camera` qui voit
/// le rectangle `[view_min, view_max]`.
///
/// `factor` : 1 = suit le monde normalement, 0 = fixe à l'écran. Avec `repeat_x` /
/// `repeat_y`, le sprite est répété (bord à bord) pour couvrir toute la vue.
#[must_use]
pub fn parallax_sprites(
    base: &Sprite2d,
    factor: Vec2,
    repeat: (bool, bool),
    camera: Vec2,
    view_min: Vec2,
    view_max: Vec2,
) -> Vec<Sprite2d> {
    let origin = base.position + camera * (Vec2::ONE - factor);
    let step = base.size.abs().max(Vec2::splat(1e-3));
    let range = |repeat: bool, o: f32, s: f32, min: f32, max: f32| -> (i64, i64) {
        if !repeat {
            return (0, 0);
        }
        let first = ((min - o) / s - 0.5).floor() as i64;
        let last = ((max - o) / s + 0.5).ceil() as i64;
        // Garde-fou : jamais plus de 512 copies par axe.
        (first.max(-256), last.min(first.max(-256) + 512))
    };
    let (x0, x1) = range(repeat.0, origin.x, step.x, view_min.x, view_max.x);
    let (y0, y1) = range(repeat.1, origin.y, step.y, view_min.y, view_max.y);
    let mut out = Vec::new();
    for j in y0..=y1 {
        for i in x0..=x1 {
            let position = origin + Vec2::new(i as f32 * step.x, j as f32 * step.y);
            let half = step * 0.5;
            if position.x + half.x < view_min.x
                || position.x - half.x > view_max.x
                || position.y + half.y < view_min.y
                || position.y - half.y > view_max.y
            {
                continue;
            }
            out.push(Sprite2d { position, ..*base });
        }
    }
    out
}

/// Type de météo pour [`weather_sprites`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherKind {
    /// Rien.
    Clear,
    /// Pluie.
    Rain,
    /// Neige.
    Snow,
    /// Brouillard.
    Fog,
}

/// Paramètres de météo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weather {
    /// Type.
    pub kind: WeatherKind,
    /// 0 à 1.
    pub intensity: f32,
    /// Vent horizontal, m/s.
    pub wind: f32,
    /// Graine.
    pub seed: u32,
}

/// Nombre maximal de particules de météo par image.
pub const MAX_WEATHER_PARTICLES: usize = 20_000;

/// Hachage entier rapide et stable (PCG).
fn hash(mut x: u32) -> u32 {
    x = x.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((x >> ((x >> 28) + 4)) ^ x).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

fn unit(x: u32) -> f32 {
    (hash(x) >> 8) as f32 / (1u32 << 24) as f32
}

/// Particules de météo visibles dans `[view_min, view_max]` au temps `time` (secondes),
/// dessinées avec la texture `white` (non éclairées).
///
/// Les particules vivent dans une grille de cellules monde de 4 m : leur position ne dépend
/// que de la cellule, de la graine et du temps, donc la caméra peut bouger librement.
#[must_use]
pub fn weather_sprites(
    weather: &Weather,
    time: f64,
    white: TextureId,
    view_min: Vec2,
    view_max: Vec2,
) -> Vec<Sprite2d> {
    let intensity = weather.intensity.clamp(0.0, 1.0);
    if intensity <= 0.0 || weather.kind == WeatherKind::Clear {
        return Vec::new();
    }
    if weather.kind == WeatherKind::Fog {
        let center = (view_min + view_max) * 0.5;
        let size = (view_max - view_min) * 1.1;
        let mut out = vec![Sprite2d {
            color: [0.75, 0.78, 0.82, 0.55 * intensity],
            lit: false,
            ..Sprite2d::new(white, center, size)
        }];
        // Bancs plus denses qui dérivent avec le vent.
        for i in 0..12u32 {
            let s = weather.seed.wrapping_mul(97).wrapping_add(i);
            let drift = (time as f32 * (weather.wind * 0.3 + 0.2)).rem_euclid(size.x * 1.5);
            let x = view_min.x + (unit(s) * size.x * 1.5 + drift).rem_euclid(size.x * 1.5)
                - size.x * 0.25;
            let y = view_min.y + unit(s ^ 0x5bd1) * size.y;
            out.push(Sprite2d {
                color: [0.8, 0.82, 0.86, 0.12 * intensity],
                lit: false,
                ..Sprite2d::new(
                    white,
                    Vec2::new(x, y),
                    Vec2::new(size.x * 0.4, size.y * 0.15),
                )
            });
        }
        return out;
    }
    let (density, fall, size, color) = match weather.kind {
        WeatherKind::Rain => (3.0, 14.0, Vec2::new(0.03, 0.45), [0.7, 0.78, 0.9, 0.55]),
        _ => (1.5, 1.4, Vec2::splat(0.09), [1.0, 1.0, 1.0, 0.9]),
    };
    const CELL: f32 = 4.0;
    let per_cell = ((density * CELL * CELL * intensity).round() as u32).max(1);
    let cx0 = (view_min.x / CELL).floor() as i32 - 1;
    let cx1 = (view_max.x / CELL).ceil() as i32;
    let cy0 = (view_min.y / CELL).floor() as i32;
    let cy1 = (view_max.y / CELL).ceil() as i32 + 1;
    let angle = (weather.wind / fall).atan();
    let t = time as f32;
    let mut out = Vec::new();
    for cy in cy0..cy1 {
        for cx in cx0..cx1 {
            let cell_seed = hash(
                weather.seed
                    ^ (cx as u32).wrapping_mul(0x9E37_79B9)
                    ^ (cy as u32).wrapping_mul(0x85EB_CA6B),
            );
            for k in 0..per_cell {
                if out.len() >= MAX_WEATHER_PARTICLES {
                    return out;
                }
                let s = cell_seed.wrapping_add(k.wrapping_mul(0x27D4_EB2F));
                let speed = fall * (0.8 + 0.4 * unit(s ^ 3));
                let phase = unit(s ^ 7) * CELL;
                // Chute (boucle sur la hauteur d'une cellule) + vent.
                let fallen = (phase + t * speed).rem_euclid(CELL);
                let mut x = cx as f32 * CELL + unit(s) * CELL + weather.wind * (fallen / speed);
                let y = cy as f32 * CELL + CELL - fallen;
                if weather.kind == WeatherKind::Snow {
                    x += (t * 1.3 + unit(s ^ 11) * 6.28).sin() * 0.25;
                }
                let p = Vec2::new(x, y);
                if p.x < view_min.x - 1.0
                    || p.x > view_max.x + 1.0
                    || p.y < view_min.y - 1.0
                    || p.y > view_max.y + 1.0
                {
                    continue;
                }
                out.push(Sprite2d {
                    rotation: -angle,
                    color,
                    lit: false,
                    ..Sprite2d::new(white, p, size * (0.7 + 0.6 * unit(s ^ 13)))
                });
            }
        }
    }
    out
}

/// Génère une normal map à partir de la luminosité d'une image (les zones claires sont
/// « en relief »). `strength` : 1 = relief normal, 4 = très marqué. Les pixels transparents
/// gardent une normale plate.
///
/// # Errors
/// [`RenderError::InvalidImageData`] ne peut pas arriver pour une image valide.
pub fn generate_normal_map(image: &ImageData, strength: f32) -> Result<ImageData, RenderError> {
    let (w, h) = (image.width(), image.height());
    let height_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, i64::from(w) - 1) as u32;
        let y = y.clamp(0, i64::from(h) - 1) as u32;
        image.pixel(x, y).map_or(0.0, |p| {
            let l = (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]))
                / 255.0;
            l * f32::from(p[3]) / 255.0
        })
    };
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..i64::from(h) {
        for x in 0..i64::from(w) {
            let alpha = image.pixel(x as u32, y as u32).map_or(0, |p| p[3]);
            // Sobel ; y image vers le bas, normale avec vert = haut.
            let dx = (height_at(x + 1, y - 1)
                + 2.0 * height_at(x + 1, y)
                + height_at(x + 1, y + 1))
                - (height_at(x - 1, y - 1) + 2.0 * height_at(x - 1, y) + height_at(x - 1, y + 1));
            let dy = (height_at(x - 1, y + 1)
                + 2.0 * height_at(x, y + 1)
                + height_at(x + 1, y + 1))
                - (height_at(x - 1, y - 1) + 2.0 * height_at(x, y - 1) + height_at(x + 1, y - 1));
            let n = glam::Vec3::new(-dx * strength, dy * strength, 1.0).normalize();
            let enc = |v: f32| ((v * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
            if alpha == 0 {
                rgba.extend_from_slice(&[128, 128, 255, 0]);
            } else {
                rgba.extend_from_slice(&[enc(n.x), enc(n.y), enc(n.z), alpha]);
            }
        }
    }
    ImageData::from_rgba(w, h, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallax_factor_zero_sticks_to_camera() {
        let base = Sprite2d::new(TextureId(0), Vec2::ZERO, Vec2::new(10.0, 5.0));
        let cam = Vec2::new(100.0, 0.0);
        let out = parallax_sprites(
            &base,
            Vec2::ZERO,
            (false, false),
            cam,
            cam - Vec2::splat(5.0),
            cam + Vec2::splat(5.0),
        );
        assert_eq!(out.len(), 1);
        assert!((out[0].position - cam).length() < 1e-4);
    }

    #[test]
    fn parallax_repeat_covers_view() {
        let base = Sprite2d::new(TextureId(0), Vec2::ZERO, Vec2::new(4.0, 4.0));
        let out = parallax_sprites(
            &base,
            Vec2::splat(0.5),
            (true, false),
            Vec2::new(37.0, 0.0),
            Vec2::new(27.0, -5.0),
            Vec2::new(47.0, 5.0),
        );
        // 20 m de large / 4 m par copie : au moins 5 copies, et le bord gauche couvert.
        assert!(out.len() >= 5);
        let min_x = out
            .iter()
            .map(|s| s.position.x - 2.0)
            .fold(f32::MAX, f32::min);
        let max_x = out
            .iter()
            .map(|s| s.position.x + 2.0)
            .fold(f32::MIN, f32::max);
        assert!(min_x <= 27.0 && max_x >= 47.0, "{min_x} {max_x}");
    }

    #[test]
    fn weather_is_deterministic_and_scales_with_intensity() {
        let w = Weather {
            kind: WeatherKind::Rain,
            intensity: 0.5,
            wind: 2.0,
            seed: 7,
        };
        let a = weather_sprites(
            &w,
            3.25,
            TextureId(0),
            Vec2::splat(-10.0),
            Vec2::splat(10.0),
        );
        let b = weather_sprites(
            &w,
            3.25,
            TextureId(0),
            Vec2::splat(-10.0),
            Vec2::splat(10.0),
        );
        assert_eq!(a, b);
        assert!(!a.is_empty() && a.iter().all(|s| !s.lit));
        let strong = Weather {
            intensity: 1.0,
            ..w
        };
        let c = weather_sprites(
            &strong,
            3.25,
            TextureId(0),
            Vec2::splat(-10.0),
            Vec2::splat(10.0),
        );
        assert!(c.len() > a.len());
        let snow = Weather {
            kind: WeatherKind::Snow,
            ..w
        };
        assert!(
            !weather_sprites(&snow, 1.0, TextureId(0), Vec2::ZERO, Vec2::splat(8.0)).is_empty()
        );
        let clear = Weather {
            kind: WeatherKind::Clear,
            ..w
        };
        assert!(weather_sprites(&clear, 1.0, TextureId(0), Vec2::ZERO, Vec2::ONE).is_empty());
    }

    #[test]
    fn normal_map_of_flat_image_is_flat() {
        let img = ImageData::from_rgba(3, 3, vec![200; 36]).unwrap();
        let n = generate_normal_map(&img, 2.0).unwrap();
        assert_eq!(n.pixel(1, 1), Some([128, 128, 255, 200]));
        // Bord droit plus clair : la normale penche vers la gauche (rouge < 128).
        let mut rgba = vec![0u8; 36];
        for y in 0..3 {
            let i = (y * 3 + 2) * 4;
            rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            let j = (y * 3 + 1) * 4;
            rgba[j + 3] = 255;
        }
        let n = generate_normal_map(&ImageData::from_rgba(3, 3, rgba).unwrap(), 1.0).unwrap();
        assert!(n.pixel(1, 1).unwrap()[0] < 128);
    }
}
