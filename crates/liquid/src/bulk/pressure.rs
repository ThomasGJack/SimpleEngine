//! Pression : le liquide ne se comprime pas, et l'air ne le retient pas.

use super::Liquid;
use super::grid::{AXES, Grid};

const CHUNK: usize = 2048;
const NONE: u32 = u32::MAX;
const ROUNDS: usize = 300;
/// Erreur acceptée, rapportée au départ.
const ERROR: f64 = 1e-3;
/// Part d'un tassement rattrapée à chaque pas, et tassement compté au plus.
const CATCH_UP: f32 = 0.2;
const CROWDED: f32 = 0.3;
/// Plus petite distance à la surface, en cellules.
const NEAREST: f32 = 0.1;

#[derive(Clone, Copy)]
struct Row {
    near: [u32; 6],
    link: [f32; 6],
    inverse: f32,
    diagonal: f32,
}

pub(super) fn dot(a: &[f32], b: &[f32]) -> f64 {
    let blocks: Vec<usize> = (0..a.len().div_ceil(CHUNK)).collect();
    se_core::par_map(&blocks, 1, |_, n| {
        let range = n * CHUNK..((n + 1) * CHUNK).min(a.len());
        a[range.clone()]
            .iter()
            .zip(&b[range])
            .map(|(a, b)| f64::from(a * b))
            .sum::<f64>()
    })
    .into_iter()
    .sum()
}

/// Gradient conjugué : cherche `x` tel que `apply(x) = goal`. Rend le nombre de tours.
pub(super) fn solve(
    x: &mut [f32],
    goal: &[f32],
    inverse: impl Fn(usize) -> f32 + Sync,
    apply: impl Fn(&[f32], &mut [f32]),
    (rounds, error): (usize, f64),
) -> usize {
    let n = x.len();
    let mut rest = vec![0.0; n];
    apply(x, &mut rest);
    se_core::par_for_each_mut(&mut rest, CHUNK, |i, r| *r = goal[i] - *r);
    let mut eased = vec![0.0; n];
    se_core::par_fill(&rest, &mut eased, CHUNK, |i, r| r * inverse(i));
    let mut way = eased.clone();
    let mut pushed = vec![0.0; n];
    let mut size = dot(&rest, &eased);
    let mut scaled = vec![0.0; n];
    se_core::par_fill(goal, &mut scaled, CHUNK, |i, g| g * inverse(i));
    let goal = dot(goal, &scaled) * error * error;
    for round in 0..rounds {
        if size <= goal || size <= 1e-30 {
            return round;
        }
        apply(&way, &mut pushed);
        let along = dot(&way, &pushed);
        if along <= 0.0 {
            return round;
        }
        let far = (size / along) as f32;
        se_core::par_join(
            || se_core::par_for_each_mut(x, CHUNK, |i, x| *x += way[i] * far),
            || {
                se_core::par_for_each_mut(&mut rest, CHUNK, |i, r| *r -= pushed[i] * far);
                se_core::par_fill(&rest, &mut eased, CHUNK, |i, r| r * inverse(i));
            },
        );
        let next = dot(&rest, &eased);
        let keep = (next / size) as f32;
        size = next;
        se_core::par_for_each_mut(&mut way, CHUNK, |i, w| *w = eased[i] + *w * keep);
    }
    rounds
}

impl Grid {
    /// Part ouverte de la face `i` de l'axe `axis`, hors des parois.
    fn open(&self, axis: usize, i: usize) -> f32 {
        let part = (self.wall_at_face(axis, i) / self.cell + 0.5).clamp(0.0, 1.0);
        if part < 0.05 { 0.0 } else { part }
    }

    /// Part du chemin d'une cellule pleine à sa voisine vide où passe la surface.
    fn surface_between(&self, full: usize, empty: usize) -> f32 {
        let (a, b) = (self.depth[full], self.depth[empty]);
        (a / (a - b)).clamp(NEAREST, 1.0)
    }

    /// Rend les vitesses incompressibles. Rend le nombre de tours du calcul.
    pub fn press(&mut self, liquid: &Liquid, dt: f32) -> usize {
        let mut place = vec![NONE; self.depth.len()];
        for (n, i) in (0..).zip(&self.liquid) {
            place[*i as usize] = n;
        }
        let grid = &*self;
        let scale = dt / (liquid.density * grid.cell * grid.cell);
        let rows: Vec<(Row, f32)> = se_core::par_map(&grid.liquid, 512, |_, i| {
            let i = *i as usize;
            let mut row = Row {
                near: [NONE; 6],
                link: [0.0; 6],
                inverse: 0.0,
                diagonal: 0.0,
            };
            let mut goal = 0.0;
            let mut inside = true;
            for a in AXES {
                for side in 0..2 {
                    let other = if side == 1 {
                        grid.up(a, i)
                    } else {
                        grid.down(a, i)
                    };
                    let face = if side == 1 { other } else { i };
                    let sign = if side == 1 { 1.0 } else { -1.0 };
                    let open = grid.open(a, face);
                    let free = grid.velocity[a][face];
                    let wall = grid.wall_velocity[face][a];
                    goal -= sign * (open * free + (1.0 - open) * wall) / grid.cell;
                    if open <= 0.0 {
                        continue;
                    }
                    let n = place[other];
                    let mut link = scale * open;
                    if n == NONE {
                        if grid.full[other] <= 0.0 && grid.wall_at_center(other) <= 0.0 {
                            // Presque toute dans la paroi : personne à pousser.
                            continue;
                        }
                        let part = grid.surface_between(i, other);
                        link /= part;
                        let jump = grid.jump[i] * (1.0 - part) + grid.jump[other] * part;
                        goal += link * jump;
                        inside = false;
                    } else {
                        row.near[a * 2 + side] = n;
                        row.link[a * 2 + side] = link;
                    }
                    row.diagonal += link;
                }
            }
            // Des particules trop serrées ou trop espacées reprennent peu à peu leur place.
            let crowd = (grid.full[i] - 1.0).clamp(-CROWDED, CROWDED);
            if inside || crowd > 0.0 {
                goal += CATCH_UP * crowd / dt;
            }
            row.inverse = if row.diagonal > 0.0 {
                1.0 / row.diagonal
            } else {
                0.0
            };
            (row, goal)
        });
        let (rows, goal): (Vec<Row>, Vec<f32>) = rows.into_iter().unzip();
        let mut x: Vec<f32> = grid
            .liquid
            .iter()
            .map(|i| grid.pressure[*i as usize])
            .collect();
        let rounds = solve(
            &mut x,
            &goal,
            |i| rows[i].inverse,
            |v, out| {
                se_core::par_fill(&rows, out, CHUNK, |i, row| {
                    let mut sum = row.diagonal * v[i];
                    for (n, link) in row.near.iter().zip(&row.link) {
                        if *n != NONE {
                            sum -= link * v[*n as usize];
                        }
                    }
                    sum
                });
            },
            (ROUNDS, ERROR),
        );
        self.pressure.fill(0.0);
        for (i, p) in self.liquid.iter().zip(&x) {
            self.pressure[*i as usize] = if p.is_finite() { *p } else { 0.0 };
        }
        let push = dt / (liquid.density * self.cell);
        for a in AXES {
            let mut velocity = std::mem::take(&mut self.velocity[a]);
            let grid = &*self;
            let place = &place;
            se_core::par_for_each_mut(&mut velocity, 4096, |i, v| {
                let under = grid.down(a, i);
                if (place[i] == NONE && place[under] == NONE) || grid.open(a, i) <= 0.0 {
                    return;
                }
                let (front, back) = (place[i] != NONE, place[under] != NONE);
                let change = if front && back {
                    grid.pressure[i] - grid.pressure[under]
                } else {
                    let (full, empty) = if front { (i, under) } else { (under, i) };
                    if grid.full[empty] <= 0.0 && grid.wall_at_center(empty) <= 0.0 {
                        return;
                    }
                    let part = grid.surface_between(full, empty);
                    let jump = grid.jump[full] * (1.0 - part) + grid.jump[empty] * part;
                    let change = (jump - grid.pressure[full]) / part;
                    if front { -change } else { change }
                };
                *v -= change * push;
            });
            self.velocity[a] = velocity;
        }
        rounds
    }
}
