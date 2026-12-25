//! Fissures et verre trempé à l'écran (phase 204).
//!
//! Une fissure est un ruban posé sur la surface : l'objet garde son modèle, et une scène sans
//! fissure ne coûte rien. Les dés d'un verre trempé ne sont pas des morceaux un par un : une
//! image qui se répète les dessine sur le paquet qui vole, et quelques tas tout faits servent à
//! tous les paquets tombés.

use glam::{Quat, Vec2, Vec3};
use se_destruction::geometry::{Convex, OUTER};
use se_destruction::{CrackLook, Pattern, Stroke};
use se_ecs::Material3d;
use se_render::{
    AlphaMode, ImageData, MaterialData, MaterialMaps, RenderError, TextureMap, UvPlace, Vertex3d,
};

/// Hauteur (m) du ruban au-dessus de la surface.
const LIFT: f32 = 4e-4;
/// Côté de l'image des dés (pixels), et dés sur ce côté.
const TILE: (u32, usize) = (512, 14);
/// Tas de dés différents par vitre.
pub(crate) const PILES: usize = 5;

type Geometry<'a> = (&'a mut Vec<Vertex3d>, &'a mut Vec<u32>);

/// Matière d'une fissure : un creux noir, ou du verre qui blanchit.
pub(crate) fn crack_material(look: CrackLook) -> Material3d {
    let (base_color, roughness) = match look {
        CrackLook::Rough => ([0.012, 0.011, 0.01, 1.0], 1.0),
        CrackLook::Clean => ([0.82, 0.9, 0.88, 1.0], 0.35),
        CrackLook::Fibrous => ([0.03, 0.014, 0.006, 1.0], 1.0),
    };
    Material3d {
        base_color,
        roughness,
        ..Material3d::default()
    }
}

/// Ajoute le ruban d'un trait. `both` : vu aussi de derrière, à travers du verre.
pub(crate) fn push_stroke(
    (vertices, indices): Geometry<'_>,
    stroke: &Stroke,
    offset: Vec3,
    both: bool,
) {
    let n = stroke.points.len();
    if n < 2 {
        return;
    }
    let first = vertices.len() as u32;
    let mut length = 0.0;
    for (i, p) in stroke.points.iter().enumerate() {
        let before = stroke.points[i.saturating_sub(1)];
        let after = stroke.points[(i + 1).min(n - 1)];
        let way = (after - before).normalize_or(stroke.normal.any_orthonormal_vector());
        let side = stroke.normal.cross(way).normalize_or_zero();
        length += p.distance(before);
        // La fissure se ferme vers sa pointe.
        let half = 0.5 * stroke.width * (1.0 - 0.7 * i as f32 / (n - 1) as f32);
        for (s, u) in [(-1.0, 0.0), (1.0, 1.0)] {
            vertices.push(Vertex3d {
                position: (*p + offset + stroke.normal * LIFT + side * (s * half)).to_array(),
                normal: stroke.normal.to_array(),
                uv: [u, length],
            });
        }
    }
    for i in 0..n as u32 - 1 {
        let a = first + 2 * i;
        indices.extend([a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        if both {
            indices.extend([a, a + 2, a + 1, a + 1, a + 2, a + 3]);
        }
    }
}

/// Joints visibles des morceaux encore en place : là où une cassure sort à la surface. Dans le
/// verre, partout ; ailleurs, seulement au bord de ce qui est parti.
pub(crate) fn seams(pattern: &Pattern, held: &[bool], clean: bool) -> Vec<Stroke> {
    let mut out = Vec::new();
    let width = if clean { 1.8e-3 } else { 2e-3 };
    for (i, shard) in pattern.shards.iter().enumerate() {
        let near = |j: &u16| !held.get(usize::from(*j)).copied().unwrap_or(true);
        if !held[i] || !clean && !shard.neighbors.iter().any(near) {
            continue;
        }
        for outer in shard.shape.faces.iter().filter(|f| f.tag >= OUTER) {
            let normal = outer.normal().normalize_or_zero();
            let n = outer.points.len();
            for k in 0..n {
                let (a, b) = (outer.points[k], outer.points[(k + 1) % n]);
                // L'arête est partagée avec une cassure dont le voisin tient encore ; un seul des
                // deux la dessine.
                let shared = shard.shape.faces.iter().find(|f| {
                    f.tag < OUTER && [a, b].iter().all(|p| f.points.iter().any(|q| q == p))
                });
                let Some(j) = shared.map(|f| f.tag as usize) else {
                    continue;
                };
                if held.get(j) == Some(&true) && (j > i || !clean) {
                    out.push(Stroke {
                        points: vec![a + shard.center, b + shard.center],
                        normal,
                        width,
                    });
                }
            }
        }
    }
    out
}

struct Random(u32);

impl Random {
    /// Entre 0 et 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }
    fn around(&mut self) -> f32 {
        2.0 * self.next() - 1.0
    }
}

/// Images d'un pavage de dés qui se répète sans raccord : couleur (alpha : verre clair, arêtes
/// blanches) et relief, chaque dé un peu penché pour qu'il brille à son tour.
pub(crate) fn dice_images() -> Result<[ImageData; 2], RenderError> {
    let (size, cells) = TILE;
    let mut random = Random(0x2545_f491);
    let sites: Vec<(Vec2, Vec2, f32)> = (0..cells * cells)
        .map(|i| {
            let corner = Vec2::new((i % cells) as f32, (i / cells) as f32);
            let jitter = Vec2::new(random.next(), random.next()) * 0.8 + 0.1;
            let tilt = Vec2::new(random.around(), random.around()) * 0.22;
            (corner + jitter, tilt, random.next())
        })
        .collect();
    let n = cells as i32;
    let (mut color, mut relief) = (Vec::new(), Vec::new());
    for y in 0..size {
        for x in 0..size {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * cells as f32 / size as f32;
            let (cx, cy) = (p.x as i32, p.y as i32);
            // Les deux dés les plus proches : l'arête est à mi-distance.
            let (mut best, mut second, mut own) = (f32::MAX, f32::MAX, 0);
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let (gx, gy) = (cx + dx, cy + dy);
                    let i = (gy.rem_euclid(n) * n + gx.rem_euclid(n)) as usize;
                    let shift = Vec2::new(
                        (gx - gx.rem_euclid(n)) as f32,
                        (gy - gy.rem_euclid(n)) as f32,
                    );
                    let d = (sites[i].0 + shift).distance(p);
                    if d < best {
                        (second, best, own) = (best, d, i);
                    } else if d < second {
                        second = d;
                    }
                }
            }
            let edge = (1.0 - (second - best) / 0.13).clamp(0.0, 1.0);
            let (_, tilt, tone) = sites[own];
            let mix = |a: f32, b: f32| (a + (b - a) * edge).clamp(0.0, 255.0) as u8;
            let clear = 185.0 + 45.0 * tone;
            color.extend([
                mix(0.86 * clear, 242.0),
                mix(clear, 250.0),
                mix(0.93 * clear, 247.0),
                mix(110.0 + 60.0 * tone, 240.0),
            ]);
            let normal = Vec3::new(tilt.x, tilt.y, 1.0).normalize() * 0.5 + 0.5;
            let bytes = normal.to_array().map(|c| (c * 255.0) as u8);
            relief.extend([bytes[0], bytes[1], bytes[2], 255]);
        }
    }
    Ok([
        ImageData::from_rgba(size, size, color)?,
        ImageData::from_rgba(size, size, relief)?,
    ])
}

/// Longueur (m) que couvre l'image quand il y a `count` dés par carré de 5 cm.
pub(crate) fn tile_length(count: u16) -> f32 {
    0.05 * TILE.1 as f32 / f32::from(count.max(1)).sqrt()
}

/// Matière d'un paquet de dés encore serrés, les coordonnées étant en mètres.
pub(crate) fn dice_material(count: u16) -> MaterialData {
    let scale = 1.0 / tile_length(count);
    let place = UvPlace {
        set: 0,
        row_u: [scale, 0.0, 0.0],
        row_v: [0.0, scale, 0.0],
    };
    MaterialData {
        name: "verre trempé".to_owned(),
        base_color: [1.0; 4],
        base_color_texture: Some(0),
        roughness: 0.35,
        maps: MaterialMaps {
            color_place: place,
            normal: Some(TextureMap { image: 1, place }),
            alpha: AlphaMode::Blend,
            ..MaterialMaps::default()
        },
        ..MaterialData::default()
    }
}

/// Matière des dés séparés : du verre vert d'eau, blanchi par ses arêtes.
pub(crate) fn crumb_material() -> MaterialData {
    MaterialData {
        name: "dés de verre".to_owned(),
        base_color: [0.5, 0.7, 0.63, 0.55],
        roughness: 0.12,
        maps: MaterialMaps {
            alpha: AlphaMode::Blend,
            ..MaterialMaps::default()
        },
        ..MaterialData::default()
    }
}

/// Tas de `count` dés de `side` mètres et d'épaisseur `thick`, étalé sur un rond, posé sur le
/// plan y = 0.
pub(crate) fn pile(
    (vertices, indices): Geometry<'_>,
    (count, side, thick): (usize, f32, f32),
    variant: u32,
) {
    let mut random = Random(0x9e37_79b9_u32.wrapping_mul(variant + 1) | 1);
    // Étalés, les dés couvrent une fois et demie leur aire.
    let reach = side * (1.6 * count as f32 / std::f32::consts::PI).sqrt();
    for i in 0..count {
        // Spirale de Vogel : répartis sans se superposer, un peu brouillés.
        let r = reach * ((i as f32 + 0.5) / count as f32).sqrt() * (1.0 + 0.25 * random.around());
        let a = i as f32 * 2.399_963 + 0.5 * random.around();
        let heap = 0.8 * side * random.next() * random.next() * (1.0 - r / (1.4 * reach)).max(0.0);
        let half = Vec3::new(
            0.42 * side * (1.0 + 0.35 * random.around()),
            0.5 * thick,
            0.42 * side * (1.0 + 0.35 * random.around()),
        );
        // La plupart sont à plat, quelques-uns sur la tranche.
        let lean = if random.next() < 0.25 { 1.2 } else { 0.15 };
        let turn = Quat::from_rotation_y(random.next() * std::f32::consts::TAU)
            * Quat::from_rotation_x(lean * random.around());
        let foot = [Vec3::X, Vec3::Y, Vec3::Z]
            .iter()
            .zip(half.to_array())
            .map(|(axis, h)| (turn * *axis).y.abs() * h)
            .sum::<f32>();
        let center = Vec3::new(r * a.cos(), foot + heap, r * a.sin());
        push_die((vertices, indices), center, half, turn);
    }
}

/// Pavé vu de dessus : le dessous, posé, n'est pas dessiné.
fn push_die((vertices, indices): Geometry<'_>, center: Vec3, half: Vec3, turn: Quat) {
    for (n, u, v) in [
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::NEG_X, Vec3::Z, Vec3::Y),
        (Vec3::Z, Vec3::X, Vec3::Y),
        (Vec3::NEG_Z, Vec3::Y, Vec3::X),
    ] {
        let first = vertices.len() as u32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            vertices.push(Vertex3d {
                position: (center + turn * ((n + u * a + v * b) * half)).to_array(),
                normal: (turn * n).to_array(),
                uv: [a, b],
            });
        }
        indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
}

/// Hauteur (m) du bas d'un morceau sous son centre, une fois tourné de `turn`.
pub(crate) fn foot(shape: &Convex, turn: Quat) -> f32 {
    let points = shape.faces.iter().flat_map(|f| &f.points);
    -points.map(|p| (turn * *p).y).fold(0.0, f32::min)
}
