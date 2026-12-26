//! Neige en épaisseur : un bourrelet sur le bois, un coussin sur chaque rameau.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use crate::foliage::Card;
use crate::grow::Growth;
use crate::math::{fractal, smooth, unit};
use crate::mesh::{Detail, Part, Picture, Vertex, chains};

/// Épaisseur au plus sur une branche (m) : au-delà, elle glisse.
const THICKEST: f32 = 0.16;

/// Neige posée sur l'arbre.
pub(crate) fn parts(
    growth: &Growth,
    detail: Detail,
    joints: &[u32],
    (cards, mask): (&[Card], Option<&Picture>),
) -> Vec<Part> {
    let depth = (growth.recipe.snow / 100.0).min(0.6);
    // Ce qui est dessous en reçoit moins.
    const COLUMN: f32 = 0.7;
    let column = |p: Vec3| ((p.x / COLUMN).floor() as i32, (p.z / COLUMN).floor() as i32);
    let mut tops: HashMap<(i32, i32), f32> = HashMap::new();
    for node in &growth.nodes {
        let top = tops.entry(column(node.at)).or_insert(0.0);
        *top = top.max(node.at.y);
    }
    let open = |p: Vec3| {
        let top = tops.get(&column(p)).copied().unwrap_or(p.y);
        1.0 - 0.72 * smooth(0.3, 4.0, top - p.y)
    };
    let mut wood = Part::new("neige", [0.86, 0.89, 0.93], 0.72);
    wood.thin = 0.0;
    let near = !detail.seeded();
    let thinnest = if near {
        [0.006, 0.02, 0.05, 0.1][usize::from(detail.step())]
    } else {
        0.05
    };
    for chain in chains(&growth.nodes) {
        let mut before: Option<u32> = None;
        for pair in chain.windows(2) {
            let (a, b) = (
                growth.nodes[pair[0] as usize],
                growth.nodes[pair[1] as usize],
            );
            let along = b.at - a.at;
            let way = unit(along, Vec3::Y);
            let flat = 1.0 - way.y.abs();
            let r = b.radius;
            let hidden = !growth.cut.shows(pair[0]) || !growth.cut.shows(pair[1]);
            if r < thinnest || flat < 0.12 || hidden {
                before = None;
                continue;
            }
            let side = unit(way.cross(Vec3::Y), Vec3::X);
            let up = side.cross(way);
            // La neige tient sur une branche fine en un bourrelet à peine plus large qu'elle.
            let wide = r * 0.95 + 0.004;
            let thick =
                depth.min(THICKEST).min(wide * 2.6 + 0.015) * open(b.at) * smooth(0.1, 0.5, flat);
            let start = wood.vertices.len() as u32;
            for (s, h, out) in [
                (-1.0, r * 0.25, -0.9),
                (-0.62, r * 0.8 + thick * 0.75, -0.5),
                (0.0, r + thick, 0.0),
                (0.62, r * 0.8 + thick * 0.75, 0.5),
                (1.0, r * 0.25, 0.9),
            ] {
                wood.vertices.push(Vertex {
                    at: b.at + side * (s * wide) + up * h,
                    normal: unit(up + side * out, up),
                    tangent: way,
                    uv: Vec2::ZERO,
                    tint: [1.0; 3],
                    joint: joints[pair[1] as usize],
                });
            }
            if let Some(last) = before {
                wood.band(last, start, 5);
            }
            before = Some(start);
        }
    }
    let mut out = vec![wood];
    match (near, mask) {
        (true, _) if !cards.is_empty() => {
            out.push(cushions(cards, mask, (depth, detail), &open));
        }
        (true, _) => {}
        (false, _) => {
            let most = if detail == Detail::Mass { 420 } else { 110 };
            out.push(flakes(growth, cards, most, &open));
        }
    }
    out
}

/// Un coussin bombé au-dessus de chaque rameau tourné vers le ciel.
fn cushions(
    cards: &[Card],
    mask: Option<&Picture>,
    (depth, detail): (f32, Detail),
    open: &dyn Fn(Vec3) -> f32,
) -> Part {
    // Points de chaque côté : le bombé ne se voit que de près.
    let near = detail == Detail::Near;
    let (rows, sides) = if near { (4, 4) } else { (2, 3) };
    // Sans bombé, la neige reste juste au-dessus des feuilles.
    let (droop, flat) = if near { (0.13, 0.0) } else { (0.05, 0.5) };
    // De loin, les coussins se touchent : sinon chaque joint laisse un point sombre.
    let spread = if near { 1.0 } else { 1.22 };
    let mut part = Part::new("neige", [1.0; 3], 0.72);
    part.cut = true;
    part.thin = 0.25;
    part.pictures = [mask.map(blanket), None, None];
    for card in cards {
        let up = if card.up.y < 0.0 { -card.up } else { card.up };
        let level = smooth(0.35, 0.8, up.y);
        let thick = depth.min(THICKEST) * open(card.base) * level;
        if thick < 0.008 {
            continue;
        }
        let side = card.along.cross(card.up);
        let corner = Vec2::new((card.cell % 2) as f32, (card.cell / 2) as f32) * 0.5;
        let start = part.vertices.len() as u32;
        for row in 0..rows {
            let t = row as f32 / (rows - 1) as f32;
            let at = card.base + card.along * (card.length * ((t - 0.5) * spread + 0.5))
                - card.up * (card.length * droop * t * t);
            for k in 0..sides {
                let s = k as f32 / (sides - 1) as f32 - 0.5;
                // Bombé au milieu, mince au bord.
                let edge = |x: f32| (1.0 - (2.0 * x - 1.0) * (2.0 * x - 1.0)).max(0.0);
                let bump = (edge(t).max(if row == 0 { 0.5 } else { 0.0 }) * edge(s + 0.5)).sqrt();
                let lean = side * (s * 0.8) + card.along * (t - 0.5) * 0.6;
                part.vertices.push(Vertex {
                    at: at
                        + side * (card.length * s * spread)
                        + Vec3::Y * (0.006 + thick * bump.max(flat)),
                    normal: unit(Vec3::Y + lean * (1.0 - bump * 0.5), Vec3::Y),
                    tangent: side,
                    uv: corner + Vec2::new(s + 0.5, 1.0 - t) * 0.5,
                    tint: [1.0; 3],
                    joint: card.joint,
                });
            }
        }
        for row in 0..rows - 1 {
            part.band(start + row * sides, start + (row + 1) * sides, sides);
        }
    }
    part
}

/// Dessin de la neige sur un rameau : la forme des feuilles, épaissie et adoucie.
fn blanket(mask: &Picture) -> Picture {
    let (w, h) = (mask.width as usize, mask.height as usize);
    let half = w / 2;
    let small = 4;
    let (sw, sh) = (w / small, h / small);
    let mut cover = vec![0.0f32; sw * sh];
    for y in 0..sh {
        for x in 0..sw {
            let mut sum = 0.0;
            for dy in 0..small {
                for dx in 0..small {
                    sum += f32::from(mask.rgba[((y * small + dy) * w + x * small + dx) * 4 + 3]);
                }
            }
            cover[y * sw + x] = sum / (255.0 * (small * small) as f32);
        }
    }
    let cell = half / small;
    // Flou limité à la case de chaque rameau.
    for _ in 0..3 {
        let old = cover.clone();
        for y in 0..sh {
            for x in 0..sw {
                let (mut sum, mut n) = (0.0, 0.0);
                for (dx, dy) in [(0i32, 0i32), (2, 0), (-2, 0), (0, 2), (0, -2)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    let inside = nx >= 0 && ny >= 0 && nx < sw as i32 && ny < sh as i32;
                    if inside && nx as usize / cell == x / cell && ny as usize / cell == y / cell {
                        sum += old[ny as usize * sw + nx as usize];
                    }
                    n += 1.0;
                }
                cover[y * sw + x] = sum / n;
            }
        }
    }
    let at = |x: usize, y: usize| cover[y.min(sh - 1) * sw + x.min(sw - 1)];
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / small as f32, y as f32 / small as f32);
            let (ix, iy) = (fx as usize, fy as usize);
            let (u, v) = (fx - ix as f32, fy - iy as f32);
            let c = (at(ix, iy) * (1.0 - u) + at(ix + 1, iy) * u) * (1.0 - v)
                + (at(ix, iy + 1) * (1.0 - u) + at(ix + 1, iy + 1) * u) * v;
            let grain = fractal(
                Vec2::new(x as f32 / 18.0, y as f32 / 18.0),
                [4096, 4096],
                3,
                83,
            );
            let alpha = smooth(0.26, 0.42, c + (grain - 0.5) * 0.35);
            let tone = 232 + (grain * 20.0) as u8;
            rgba.extend([tone, tone + 1, 254, (alpha * 255.0 + 0.5) as u8]);
        }
    }
    Picture {
        width: mask.width,
        height: mask.height,
        rgba,
    }
}

/// Version légère : une tache blanche au-dessus d'une touffe sur deux.
fn flakes(growth: &Growth, cards: &[Card], most: usize, open: &dyn Fn(Vec3) -> f32) -> Part {
    let mut part = Part::new("neige", [0.86, 0.89, 0.93], 0.8);
    let step = cards.len().div_ceil(most).max(1);
    let amount = smooth(0.0, 12.0, growth.recipe.snow);
    let size = growth.height * 0.045 * amount * (420.0 / most as f32).sqrt();
    for card in cards.iter().step_by(step) {
        let s = size * open(card.base);
        let start = part.vertices.len() as u32;
        let side = unit(card.along.cross(Vec3::Y), Vec3::X);
        for (a, b) in [(-0.9, 0.0), (0.0, 0.8), (1.1, 0.0), (0.0, -0.8)] {
            part.vertices.push(Vertex {
                at: card.base + (card.along * a + side * b) * s + Vec3::Y * (0.10 + 0.05 * s),
                normal: Vec3::Y,
                tangent: side,
                uv: Vec2::ZERO,
                tint: [1.0; 3],
                joint: card.joint,
            });
        }
        part.indices
            .extend([start, start + 1, start + 2, start, start + 2, start + 3]);
    }
    part
}
