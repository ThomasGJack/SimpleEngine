//! Peau des falaises : la grille de hauteurs n'a qu'un point tous les deux mètres et étire une
//! paroi. Ici la paroi est redécoupée et chaque lit rocheux dépasse ou recule, avec ses fissures.

use glam::{Vec2, Vec3};

use super::paint::Paint;
use super::{Rock, Subsoil};
use crate::Heightmap;
use crate::mesh::TerrainMesh;
use crate::noise::hash_unit;
use crate::river::valley::smooth;

/// Pente (hauteur sur longueur) d'une case habillée.
const STEEP: f32 = 1.1;

/// Raideur d'une case et montées le long de x et de z.
fn climbs(map: &Heightmap, i: usize, j: usize) -> (f32, f32) {
    let h = |i: usize, j: usize| map.get(i as isize, j as isize);
    let x = ((h(i + 1, j) - h(i, j)).abs()).max((h(i + 1, j + 1) - h(i, j + 1)).abs());
    let z = ((h(i, j + 1) - h(i, j)).abs()).max((h(i + 1, j + 1) - h(i + 1, j)).abs());
    (x, z)
}

/// De combien (m) la roche dépasse en un point, pour ses lits et ses fissures. `step` : écart entre
/// deux points du maillage ; un lit plus fin ferait un moiré, il s'épaissit.
#[must_use]
pub fn relief(subsoil: &Subsoil, p: Vec3, noise: f32, step: f32) -> f32 {
    let up = p.y - subsoil.rise(Vec2::new(p.x, p.z));
    let bed = &subsoil.beds[subsoil.bed_at(up).0];
    // Hauteur des lits, largeur des blocs entre fissures, saillie.
    let (leaf, block, out) = match bed.rock {
        Rock::Granite => (4.5, 5.0, 0.35),
        Rock::Limestone => (1.9, 3.2, 0.55),
        Rock::Sandstone => (1.5, 4.0, 0.60),
        Rock::Chalk => (2.6, 3.0, 0.30),
        Rock::Shale => (0.8, 1.6, 0.25),
        Rock::Basalt => (3.0, 1.0, 0.25),
        Rock::Sand => return 0.0,
    };
    let (leaf, block) = (f32::max(leaf, 2.5 * step), f32::max(block, 2.5 * step));
    let v = (up + noise * leaf * 0.35) / leaf;
    let row = v.floor() as i32;
    let inside = v - v.floor();
    let shift = hash_unit(row, 7, 0x1edb) * block;
    let column = |c: f32| ((c + shift + noise * block * 0.5) / block).floor() as i32;
    let own = hash_unit(row, column(p.x).wrapping_mul(8191) ^ column(p.z), 0xb10c);
    // Un lit entier dépasse, chaque bloc s'en écarte, le joint est creux.
    let joint = smooth(0.0, 0.22, inside) * smooth(0.0, 0.22, 1.0 - inside);
    let ledge = 0.55 * hash_unit(row, 3, 0x5e1f) + 0.45 * own;
    out * (ledge * (0.35 + 0.65 * joint) + 0.25 * (noise + 0.5).clamp(0.0, 1.0))
}

struct Skin<'a> {
    map: &'a Heightmap,
    paint: &'a Paint<'a>,
    /// Écart (m) entre deux points.
    step: f32,
}

/// La case (i, j) est une paroi à habiller.
fn wall(map: &Heightmap, paint: &Paint<'_>, i: usize, j: usize) -> bool {
    if i + 1 >= map.cols() || j + 1 >= map.rows() {
        return false;
    }
    let (x, z) = climbs(map, i, j);
    let cell = map.spacing();
    if x.max(z) < STEEP * cell {
        return false;
    }
    let p = map.sample_pos(i, j);
    let rock = (paint.subsoil).rock_at(Vec3::new(p.x, map.get(i as isize, j as isize), p.y));
    // Le basalte raide montre ses colonnes, le sable coule.
    rock != Rock::Sand && !(rock == Rock::Basalt && x.max(z) > super::columns::STEEP * cell)
}

impl Skin<'_> {
    /// Point de la peau au-dessus de (x, z).
    ///
    /// `held` : 1 sur la paroi, 0 au bord extérieur de l'ourlet, qui passe sous le sol.
    fn point(&self, at: Vec2, held: f32) -> Vec3 {
        let y = self.ground(at);
        let n = self.map.normal_at(at.x, at.y);
        let p = Vec3::new(at.x, y, at.y);
        let out = Vec3::new(n.x, 0.0, n.z).normalize_or_zero();
        let wall = 1.0 - smooth(0.45, 0.7, n.y);
        let noise = (self.paint.grain).sample(at * 2.2 + Vec2::splat(y * 0.31));
        // Toujours un peu devant la grille, qui reste dessous.
        p + n * (0.5 * held - 0.4)
            + out * (relief(self.paint.subsoil, p, noise, self.step) * wall * held)
    }

    /// Hauteur du sol affiché : les deux triangles de la case, pas une surface courbe qui
    /// passerait derrière eux.
    fn ground(&self, at: Vec2) -> f32 {
        let g = self.map.grid_coords(at.x, at.y);
        let (i, j) = (g.x.floor() as isize, g.y.floor() as isize);
        let (u, v) = (g.x - g.x.floor(), g.y - g.y.floor());
        let h = |a: isize, b: isize| self.map.get(i + a, j + b);
        if u + v <= 1.0 {
            h(0, 0) + (h(1, 0) - h(0, 0)) * u + (h(0, 1) - h(0, 0)) * v
        } else {
            h(1, 1) + (h(0, 1) - h(1, 1)) * (1.0 - u) + (h(1, 0) - h(1, 1)) * (1.0 - v)
        }
    }
}

/// En combien de parts couper un côté de longueur `long` : une puissance de deux pour que deux
/// voisines s'accordent, la plus proche de `step` et pas toujours la plus fine.
fn cuts(long: f32, step: f32) -> usize {
    ((long / step * std::f32::consts::FRAC_1_SQRT_2)
        .ceil()
        .max(1.0) as usize)
        .next_power_of_two()
        .min(32)
}

/// La découpe la plus fine (m, 0,8 au moins) qui tient toutes les parois en `most` triangles.
/// Plus large qu'une case, elle ne gagnerait plus rien : elle s'arrête là.
#[must_use]
pub fn step_within(map: &Heightmap, paint: &Paint<'_>, most: usize) -> f32 {
    let cell = map.spacing();
    let sides: Vec<[f32; 2]> = (0..map.rows().saturating_sub(1))
        .flat_map(|j| (0..map.cols().saturating_sub(1)).map(move |i| (i, j)))
        .filter(|(i, j)| {
            // La paroi et son ourlet.
            (j.saturating_sub(1)..j + 2)
                .any(|b| (i.saturating_sub(1)..i + 2).any(|a| wall(map, paint, a, b)))
        })
        .map(|(i, j)| climbs(map, i, j))
        .map(|(x, z)| [cell.hypot(x), cell.hypot(z)])
        .collect();
    let mut step = 0.8;
    let count = |step: f32| -> usize {
        (sides.iter())
            .map(|[x, z]| 2 * cuts(*x, step) * cuts(*z, step))
            .sum()
    };
    while step < cell * 4.0 && count(step) > most {
        step *= 1.1;
    }
    step
}

/// Cases (`cols - 1` par ligne) entièrement derrière la peau : leur sol ne se voit de nulle part,
/// et le dessiner ferait passer deux fois chaque rayon.
#[must_use]
pub fn hidden_ground(map: &Heightmap, paint: &Paint<'_>, holes: &[bool]) -> Vec<bool> {
    let (wide, high) = (map.cols() - 1, map.rows() - 1);
    let lines: Vec<usize> = (0..high).collect();
    let walls = se_core::par_map(&lines, 16, |_, &j| {
        (0..wide)
            .map(|i| wall(map, paint, i, j))
            .collect::<Vec<_>>()
    })
    .concat();
    let held = |i: usize, j: usize| {
        (j.saturating_sub(1)..=j.min(high - 1))
            .any(|b| (i.saturating_sub(1)..=i.min(wide - 1)).any(|a| walls[b * wide + a]))
    };
    let open = |i: usize, j: usize| holes.get(j * map.cols() + i).is_some_and(|h| *h);
    (0..high)
        .flat_map(|j| (0..wide).map(move |i| (i, j)))
        .map(|(i, j)| {
            [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)]
                .iter()
                .all(|(a, b)| held(*a, *b) && !open(*a, *b))
        })
        .collect()
}

/// Maillage de la peau d'un rectangle de la grille, un sommet tous les `step` mètres environ.
/// `holes` : points de la grille ouverts par une grotte.
#[must_use]
pub fn mesh(
    map: &Heightmap,
    paint: &Paint<'_>,
    (from, to): ([usize; 2], [usize; 2]),
    (step, holes): (f32, &[bool]),
) -> TerrainMesh {
    let skin = Skin { map, paint, step };
    let cell = map.spacing();
    let mut out = TerrainMesh::default();
    // Un sommet de la grille tient à la paroi si l'une de ses quatre cases en est une.
    let (left, top) = (from[0].saturating_sub(1), from[1].saturating_sub(1));
    let (right, low) = ((to[0] + 1).min(map.cols()), (to[1] + 1).min(map.rows()));
    let wide = right - left;
    let walls: Vec<bool> = (top..low)
        .flat_map(|j| (left..right).map(move |i| (i, j)))
        .map(|(i, j)| wall(map, paint, i, j))
        .collect();
    let (cols, rows) = (map.cols() as isize, map.rows() as isize);
    let cuts = |i: usize, j: usize| {
        let (x, z) = climbs(map, i, j);
        [cell.hypot(x), cell.hypot(z)].map(|long| cuts(long, step))
    };
    let held = |i: usize, j: usize| {
        let near = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().any(|(a, b)| {
            i >= left + a && j >= top + b && {
                let (i, j) = (i - a, j - b);
                i < right && j < low && walls[(j - top) * wide + i - left]
            }
        });
        f32::from(near)
    };
    let cells = (from[1]..to[1].min(map.rows() - 1))
        .flat_map(|j| (from[0]..to[0].min(map.cols() - 1)).map(move |i| (i, j)));
    for (i, j) in cells {
        let hold = [
            held(i, j),
            held(i + 1, j),
            held(i, j + 1),
            held(i + 1, j + 1),
        ];
        let mouth = [0, 1, map.cols(), map.cols() + 1]
            .iter()
            .any(|k| holes.get(j * map.cols() + i + k).is_some_and(|h| *h));
        if mouth || hold.iter().all(|h| *h == 0.0) {
            continue;
        }
        let (x, z) = climbs(map, i, j);
        let long = [cell.hypot(x), cell.hypot(z)];
        let cut = cuts(i, j);
        // Une voisine moins découpée : le bord commun prend ses points, sans fente.
        let beside = |di: isize, dj: isize, axis: usize| {
            let (a, b) = (i as isize + di, j as isize + dj);
            let inside = a >= 0 && b >= 0 && a + 1 < cols && b + 1 < rows;
            if inside {
                cuts(a as usize, b as usize)[axis].min(cut[axis])
            } else {
                cut[axis]
            }
        };
        let rims = [
            beside(0, -1, 0),
            beside(0, 1, 0),
            beside(-1, 0, 1),
            beside(1, 0, 1),
        ];
        let held = |at: Vec2| {
            let g = (map.grid_coords(at.x, at.y) - Vec2::new(i as f32, j as f32))
                .clamp(Vec2::ZERO, Vec2::ONE);
            let along = |a: f32, b: f32| a + (b - a) * g.x;
            let (a, b) = (along(hold[0], hold[1]), along(hold[2], hold[3]));
            a + (b - a) * g.y
        };
        let point = |at: Vec2| skin.point(at, held(at));
        let corner = map.sample_pos(i, j);
        let place = |a: usize, b: usize| {
            let on = |a: f32, b: f32| {
                point(corner + Vec2::new(a / cut[0] as f32, b / cut[1] as f32) * cell)
            };
            let (x, z) = (a as f32, b as f32);
            // Le long d'un bord commun : entre deux points de la voisine.
            let along = |k: usize, axis: usize| {
                let wide = cut[axis] / rims[k];
                let t = if axis == 0 { a } else { b };
                let low = t / wide * wide;
                let share = (t - low) as f32 / wide as f32;
                (low as f32, ((low + wide).min(cut[axis])) as f32, share)
            };
            if b == 0 || b == cut[1] {
                let (l, h, s) = along(usize::from(b != 0), 0);
                on(l, z).lerp(on(h, z), s)
            } else if a == 0 || a == cut[0] {
                let (l, h, s) = along(2 + usize::from(a != 0), 1);
                on(x, l).lerp(on(x, h), s)
            } else {
                on(x, z)
            }
        };
        let first = out.positions.len() as u32;
        for b in 0..=cut[1] {
            for a in 0..=cut[0] {
                let at =
                    corner + Vec2::new(a as f32 / cut[0] as f32, b as f32 / cut[1] as f32) * cell;
                let p = place(a, b);
                // Écart pris le long de la paroi : la même distance sur la roche partout.
                let e = [0, 1].map(|k| (0.5 * step * cell / long[k]).min(cell * 0.4));
                let dx = point(at + Vec2::X * e[0]) - point(at - Vec2::X * e[0]);
                let dz = point(at + Vec2::Y * e[1]) - point(at - Vec2::Y * e[1]);
                let mut n = dz.cross(dx).normalize_or(Vec3::Y);
                if n.dot(map.normal_at(at.x, at.y)) < 0.0 {
                    n = -n;
                }
                out.positions.push(p.to_array());
                out.normals.push(n.to_array());
                out.uvs.push(paint.subsoil.grain_at(p));
                out.colors.push(super::linear(paint.color(p, n)));
            }
        }
        let wide = cut[0] as u32 + 1;
        for b in 0..cut[1] as u32 {
            for a in 0..cut[0] as u32 {
                let k = first + b * wide + a;
                out.indices
                    .extend([k, k + wide, k + 1, k + 1, k + wide, k + wide + 1]);
            }
        }
    }
    out
}
