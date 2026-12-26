//! Écorce : un relief calculé, puis sa couleur, ses normales et ses creux.

use glam::{Vec2, Vec3};

use crate::math::{cells, fractal, mix, noise, sin, smooth, unit};
use crate::mesh::Picture;
use crate::species::{Bark, TreeKind};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 1024;

/// Largeur d'écorce couverte par une image (m).
pub(crate) fn tile(kind: &TreeKind, trunk: f32) -> f32 {
    let wide = match kind.bark {
        Bark::Ridges => 0.42,
        Bark::Smooth => 0.8,
        Bark::Papery => 0.5,
        Bark::Plates => 0.5,
        Bark::Scales => 0.34,
        Bark::Rings => 0.6,
    };
    // Les dessins d'un jeune tronc sont plus fins.
    wide * smooth(0.0, 0.35, trunk).max(0.3)
}

/// Relief (0 à 1) et teinte (0 : couleur des creux, 1 : couleur du dessus), à l'âge `old`.
fn surface(bark: Bark, p: Vec2, old: f32) -> (f32, f32) {
    // `p` va de 0 à 1 sur la largeur et de 0 à 2 sur la hauteur.
    let grain = fractal(p * 32.0, [32, 64], 3, 11);
    match bark {
        Bark::Ridges => {
            let warp = fractal(p * 4.0, [4, 8], 3, 3) - 0.5;
            let q = Vec2::new(p.x * 10.0 + warp * 2.2, p.y * 2.0 + warp * 0.6);
            let (_, gap, id) = cells(q, [10, 4], 7);
            // Fibres couchées le long du tronc, et cassures en travers des crêtes.
            let fibre = fractal(Vec2::new(p.x * 48.0, p.y * 9.0), [48, 18], 3, 5);
            let crack = noise(Vec2::new(p.x * 12.0, p.y * 26.0), [12, 52], 8);
            let ridge = smooth(0.0, 0.42, gap + 0.22 * (fibre - 0.5));
            let h = ridge * (0.55 + 0.14 * id + 0.31 * fibre) - 0.16 * smooth(0.72, 0.9, crack);
            (h.max(0.0), smooth(0.05, 0.8, h) * (0.55 + 0.6 * fibre))
        }
        Bark::Smooth => {
            let slow = fractal(Vec2::new(p.x * 3.0, p.y * 5.0), [3, 10], 3, 9);
            let lines = noise(Vec2::new(p.x * 5.0, p.y * 60.0), [5, 120], 13);
            let scar = smooth(0.80, 0.93, lines) * 0.5;
            let cracks = if old > 0.7 {
                let (_, gap, _) = cells(Vec2::new(p.x * 7.0, p.y * 5.0), [7, 10], 21);
                (1.0 - smooth(0.0, 0.10, gap + 0.3 * (slow - 0.5))) * (old - 0.7) * 0.9
            } else {
                0.0
            };
            let h = 0.75 + 0.12 * slow + 0.06 * grain - 0.18 * scar - 0.4 * cracks;
            let lichen = smooth(0.55, 0.75, fractal(p * 6.0, [6, 12], 4, 31));
            (
                h,
                (0.35 + 0.5 * slow + 0.25 * lichen - 0.4 * scar - cracks).clamp(0.0, 1.0),
            )
        }
        Bark::Papery => {
            // Lenticelles : de courts traits noirs couchés.
            let row = noise(Vec2::new(p.x * 7.0, p.y * 38.0), [7, 76], 17);
            let long = noise(Vec2::new(p.x * 3.0, p.y * 90.0), [3, 180], 19);
            let line = smooth(0.80, 0.90, row).max(smooth(0.88, 0.95, long) * 0.8);
            let (near, _, id) = cells(Vec2::new(p.x * 2.0, p.y * 2.0), [2, 4], 23);
            // Cicatrices noires en chevron, sous les branches perdues et sur les vieux troncs.
            let ragged = near + 0.35 * (fractal(p * 9.0, [9, 18], 3, 29) - 0.5);
            let scar = if id < 0.25 + 0.55 * old {
                1.0 - smooth(0.10, 0.26, ragged)
            } else {
                0.0
            };
            let peel = fractal(Vec2::new(p.x * 3.0, p.y * 14.0), [3, 28], 3, 37);
            let dark = line.max(scar);
            (
                0.8 - 0.35 * line - 0.3 * scar * grain + 0.12 * peel,
                (1.0 - dark) * (0.80 + 0.30 * peel - 0.12 * grain),
            )
        }
        Bark::Plates => {
            let warp = fractal(p * 5.0, [5, 10], 3, 41) - 0.5;
            let q = Vec2::new(p.x * 5.0 + warp * 1.1, p.y * 2.5 + warp * 1.1);
            let (_, gap, id) = cells(q, [5, 5], 43);
            let plate = smooth(0.0, 0.20, gap + 0.14 * (grain - 0.5));
            let flake = fractal(Vec2::new(p.x * 12.0, p.y * 16.0), [12, 32], 3, 47);
            let step = (flake * 5.0).floor() / 5.0;
            let h = plate * (0.62 + 0.22 * step + 0.10 * id + 0.06 * grain);
            (h, plate * (0.45 + 0.55 * step + 0.2 * id))
        }
        Bark::Scales => {
            let warp = fractal(p * 6.0, [6, 12], 2, 53) - 0.5;
            let q = Vec2::new(p.x * 9.0 + warp, p.y * 7.0 + warp);
            let (near, gap, id) = cells(q, [9, 14], 59);
            let scale = smooth(0.0, 0.16, gap);
            let curl = 1.0 - near * 0.5;
            let h = scale * (0.5 + 0.28 * id + 0.16 * curl) + 0.10 * grain;
            (h, scale * (0.35 + 0.45 * id + 0.35 * grain))
        }
        Bark::Rings => {
            let wave = fractal(p * 3.0, [3, 6], 2, 61) - 0.5;
            let ring = (p.y * 8.0 + wave * 0.35).rem_euclid(1.0);
            let edge = 1.0 - smooth(0.0, 0.16, ring) * (1.0 - smooth(0.9, 1.0, ring));
            let fibre = noise(Vec2::new(p.x * 90.0, p.y * 6.0), [90, 12], 67);
            let h = 0.75 - 0.45 * edge + 0.12 * fibre + 0.08 * grain;
            (h, (1.0 - edge) * (0.55 + 0.45 * fibre))
        }
    }
}

pub(crate) fn srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let y = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * libm::powf(x, 1.0 / 2.4) - 0.055
    };
    (y * 255.0 + 0.5) as u8
}

/// Couleur, relief, puis occlusion et rugosité.
pub(crate) fn paint(kind: &TreeKind, age: f32) -> [Picture; 3] {
    let old = kind.maturity(age);
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let mut relief = vec![(0.0f32, 0.0f32); w * h];
    rows(&mut relief, w, |y, line| {
        for (x, out) in line.iter_mut().enumerate() {
            let p = Vec2::new(x as f32 / w as f32, y as f32 / w as f32);
            *out = surface(kind.bark, p, old);
        }
    });
    let at = |x: usize, y: usize| relief[(y % h) * w + x % w].0;
    // Profondeur des creux, en part de la largeur de l'image.
    let depth = match kind.bark {
        Bark::Ridges => 0.075,
        Bark::Plates => 0.05,
        Bark::Scales => 0.035,
        Bark::Rings => 0.025,
        Bark::Papery | Bark::Smooth => 0.010,
    };
    let [low, high] = kind.bark_colors;
    let pine = kind.bark == Bark::Plates;
    let mut pixels = vec![([0u8; 4], [0u8; 4], [0u8; 4]); w * h];
    rows(&mut pixels, w, |y, line| {
        for (x, out) in line.iter_mut().enumerate() {
            let (height, tone) = relief[y * w + x];
            let dx = at(x + 1, y) - at(x + w - 1, y);
            let dy = at(x, y + 1) - at(x, y + h - 1);
            let k = depth * w as f32 * 0.5;
            let n = unit(Vec3::new(-dx * k, dy * k, 1.0), Vec3::Z);
            // Creux : plus bas que ce qui l'entoure.
            let around = (at(x + 9, y) + at(x + w - 9, y) + at(x, y + 9) + at(x, y + h - 9)) / 4.0;
            let open = (1.0 - 2.2 * (around - height)).clamp(0.4, 1.0);
            let tone = tone.clamp(0.0, 1.15);
            let p = Vec2::new(x as f32 / w as f32, y as f32 / w as f32);
            let stain = fractal(p * 5.0, [5, 10], 3, 71) - 0.5;
            let moss = if pine {
                0.0
            } else {
                0.10 * smooth(0.55, 0.8, stain + 0.5)
            };
            let color: [f32; 3] = std::array::from_fn(|i| {
                let c = mix(low[i], high[i], tone) * (1.0 + 0.45 * stain);
                mix(c, [0.10, 0.13, 0.05][i], moss * (1.0 - tone * 0.5))
            });
            let unit8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            *out = (
                [srgb(color[0]), srgb(color[1]), srgb(color[2]), 255],
                [
                    unit8(n.x * 0.5 + 0.5),
                    unit8(n.y * 0.5 + 0.5),
                    unit8(n.z * 0.5 + 0.5),
                    255,
                ],
                [
                    unit8(open),
                    unit8(0.80 + 0.18 * (1.0 - tone) + 0.02 * sin(tone * 9.0)),
                    0,
                    255,
                ],
            );
        }
    });
    let pick = |f: fn(&Texel) -> [u8; 4]| Picture {
        width: WIDTH,
        height: HEIGHT,
        rgba: pixels.iter().flat_map(f).collect(),
    };
    [pick(|p| p.0), pick(|p| p.1), pick(|p| p.2)]
}

/// Couleur, relief et surface d'un point de l'écorce.
type Texel = ([u8; 4], [u8; 4], [u8; 4]);

/// Remplit les lignes d'une image, réparties entre les cœurs ; le résultat n'en dépend pas.
pub(crate) fn rows<T: Send>(data: &mut [T], width: usize, fill: impl Fn(usize, &mut [T]) + Sync) {
    let threads = if cfg!(target_arch = "wasm32") {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
    };
    let lines = data.len() / width;
    let share = lines.div_ceil(threads).max(1);
    if threads == 1 {
        for (y, line) in data.chunks_mut(width).enumerate() {
            fill(y, line);
        }
        return;
    }
    std::thread::scope(|scope| {
        for (t, block) in data.chunks_mut(share * width).enumerate() {
            let fill = &fill;
            scope.spawn(move || {
                for (y, line) in block.chunks_mut(width).enumerate() {
                    fill(t * share + y, line);
                }
            });
        }
    });
}
