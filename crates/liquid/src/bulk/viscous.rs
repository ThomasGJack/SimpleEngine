//! Viscosité : le liquide résiste à toute déformation, colle aux parois et ne subit rien de
//! l'air. Les trois composantes sont liées : c'est ce couplage qui fait plier et s'enrouler un
//! filet de miel (Batty et Bridson, 2008).

use super::Liquid;
use super::grid::{AXES, Grid};
use super::pressure::solve;

const CHUNK: usize = 1024;
const NONE: u32 = u32::MAX;
const ROUNDS: usize = 200;
const ERROR: f64 = 1e-3;
/// Part de liquide sous laquelle une face ne compte pas.
const LEAST: f32 = 0.02;
/// Cisaillement (1/s) sous lequel une boue compte comme arrêtée.
const FROZEN: f32 = 0.05;
/// Plus petite distance d'une face à la paroi, en cellules.
const NEAREST: f32 = 0.15;

/// Effort en un point : combinaison de quatre vitesses au plus.
#[derive(Clone, Copy)]
struct Strain {
    faces: [u32; 4],
    parts: [f32; 4],
    /// Ce qu'y ajoutent les parois.
    wall: f32,
    /// Raideur.
    stiff: f32,
}

/// Efforts qui agissent sur une face, au plus six.
#[derive(Clone, Copy)]
struct Face {
    strains: [u32; 6],
    parts: [f32; 6],
    count: u8,
    mass: f32,
    diagonal: f32,
}

impl Grid {
    fn part(&self, depth: f32) -> f32 {
        (0.5 - depth / self.cell).clamp(0.0, 1.0)
    }

    /// Vitesse de déformation au centre de chaque cellule liquide (1/s).
    fn shear(&self, i: usize) -> f32 {
        let s = self.strides();
        let mut sum = 0.0;
        for a in AXES {
            let along = (self.velocity[a][i + s[a]] - self.velocity[a][i]) / self.cell;
            sum += 2.0 * along * along;
            let b = (a + 1) % 3;
            let slope = |v: &[f32], own: usize, other: usize| {
                (v[i + other] + v[i + other + own] - v[i - other] - v[i - other + own])
                    / (4.0 * self.cell)
            };
            let cross = slope(&self.velocity[a], s[a], s[b]) + slope(&self.velocity[b], s[b], s[a]);
            sum += cross * cross;
        }
        sum.sqrt()
    }

    /// Applique la viscosité. Rend le nombre de tours du calcul.
    pub fn thicken(&mut self, liquid: &Liquid, dt: f32) -> usize {
        let usual = liquid.thickness.at(liquid.kelvin);
        let numbers = usual * dt / (liquid.density * self.cell * self.cell);
        if numbers < 1e-3 && liquid.yield_stress <= 0.0 && liquid.cooling.is_none() {
            return 0;
        }
        let grid = &*self;
        let strides = grid.strides();
        let mut thick = vec![0.0_f32; grid.depth.len()];
        let varies = liquid.yield_stress > 0.0 || liquid.cooling.is_some();
        se_core::par_for_each_mut(&mut thick, 4096, |i, out| {
            if !varies {
                *out = usual;
            } else if grid.depth[i] < 1.5 * grid.cell && grid.is_inner(grid.coords(i)) {
                *out = liquid.thickness.at(grid.kelvin[i]);
                if liquid.yield_stress > 0.0 {
                    *out += liquid.yield_stress / (grid.shear(i) + FROZEN);
                }
            }
        });
        // Faces à trouver : celles d'une part de liquide, hors des parois.
        let mut names = [Vec::new(), Vec::new(), Vec::new()];
        let mut faces: Vec<(usize, u32, f32)> = Vec::new();
        for a in AXES {
            let s = strides[a];
            let mut parts = vec![0.0_f32; grid.depth.len()];
            se_core::par_for_each_mut(&mut parts, 4096, |i, out| {
                if i >= s && grid.weight[a][i] > 0.0 && grid.is_inner(grid.coords(i)) {
                    *out = grid.part((grid.depth[i] + grid.depth[i - s]) / 2.0);
                }
            });
            let mut name = vec![NONE; parts.len()];
            for (i, part) in parts.iter().enumerate() {
                if *part > LEAST {
                    name[i] = faces.len() as u32;
                    faces.push((a, i as u32, *part));
                }
            }
            names[a] = name;
        }
        if faces.is_empty() {
            return 0;
        }
        // Efforts : trois étirements au centre de chaque cellule, trois cisaillements par arête.
        let mut wanted: Vec<(u8, u32)> = Vec::new();
        {
            let mut seen = vec![0_u8; grid.depth.len()];
            for (a, i, _) in &faces {
                let i = *i as usize;
                let (b, c) = ((a + 1) % 3, (a + 2) % 3);
                seen[i] |= 1 << a;
                seen[i - strides[*a]] |= 1 << a;
                // Arête du plan (a, b) : rangée sous le troisième axe.
                seen[i] |= 1 << (3 + c) | 1 << (3 + b);
                seen[i + strides[b]] |= 1 << (3 + c);
                seen[i + strides[c]] |= 1 << (3 + b);
            }
            for (i, bits) in (0_u32..).zip(&seen) {
                for kind in 0..6 {
                    if bits >> kind & 1 == 1 {
                        wanted.push((kind, i));
                    }
                }
            }
        }
        let cell = grid.cell;
        let strains: Vec<Strain> = se_core::par_map(&wanted, CHUNK, |_, (kind, i)| {
            grid.strain(
                *kind as usize,
                *i as usize,
                &names,
                &thick,
                dt / (cell * cell),
            )
        });
        let mut rows: Vec<Face> = faces
            .iter()
            .map(|(_, _, part)| Face {
                strains: [0; 6],
                parts: [0.0; 6],
                count: 0,
                mass: part * liquid.density,
                diagonal: part * liquid.density,
            })
            .collect();
        let mut goal: Vec<f32> = faces
            .iter()
            .map(|(a, i, part)| part * liquid.density * grid.velocity[*a][*i as usize])
            .collect();
        for (n, strain) in (0_u32..).zip(&strains) {
            if strain.stiff <= 0.0 {
                continue;
            }
            for (face, part) in strain.faces.iter().zip(&strain.parts) {
                if *face == NONE {
                    continue;
                }
                let row = &mut rows[*face as usize];
                let k = usize::from(row.count);
                if k < 6 {
                    row.strains[k] = n;
                    row.parts[k] = *part;
                    row.count += 1;
                }
                row.diagonal += strain.stiff * part * part;
                goal[*face as usize] -= strain.stiff * part * strain.wall;
            }
        }
        let mut x: Vec<f32> = faces
            .iter()
            .map(|(a, i, _)| grid.velocity[*a][*i as usize])
            .collect();
        let stress = std::cell::RefCell::new(vec![0.0_f32; strains.len()]);
        let rounds = solve(
            &mut x,
            &goal,
            |i| 1.0 / rows[i].diagonal,
            |v, out| {
                let mut stress = stress.borrow_mut();
                se_core::par_fill(&strains, &mut stress, CHUNK, |_, s| {
                    let mut sum = 0.0;
                    for (face, part) in s.faces.iter().zip(&s.parts) {
                        if *face != NONE {
                            sum += part * v[*face as usize];
                        }
                    }
                    sum * s.stiff
                });
                let stress = &*stress;
                se_core::par_fill(&rows, out, CHUNK, |i, row| {
                    let mut sum = row.mass * v[i];
                    for k in 0..usize::from(row.count) {
                        sum += row.parts[k] * stress[row.strains[k] as usize];
                    }
                    sum
                });
            },
            (ROUNDS, ERROR),
        );
        for ((a, i, _), v) in faces.iter().zip(&x) {
            if v.is_finite() {
                self.velocity[*a][*i as usize] = *v;
            }
        }
        rounds
    }

    /// Déformation `kind` (0 à 2 : étirement ; 3 à 5 : cisaillement autour de cet axe) en `i`.
    fn strain(
        &self,
        kind: usize,
        i: usize,
        names: &[Vec<u32>; 3],
        thick: &[f32],
        scale: f32,
    ) -> Strain {
        let s = self.strides();
        let mut out = Strain {
            faces: [NONE; 4],
            parts: [0.0; 4],
            wall: 0.0,
            stiff: 0.0,
        };
        // Une vitesse connue (paroi) passe du côté du but ; une face d'air annule l'effort.
        let mut add = |n: usize, a: usize, face: usize, part: f32| -> bool {
            let name = names[a][face];
            if name != NONE {
                out.faces[n] = name;
                out.parts[n] = part;
                return true;
            }
            if self.weight[a][face] < 0.0 {
                out.wall += part * self.velocity[a][face];
                return true;
            }
            false
        };
        if kind < 3 {
            let part = self.part(self.depth[i]);
            let whole = add(0, kind, i + s[kind], 1.0) && add(1, kind, i, -1.0);
            if whole {
                out.stiff = 2.0 * thick[i] * part * scale;
            }
            return out;
        }
        let axis = kind - 3;
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let around = [i, i - s[a], i - s[b], i - s[a] - s[b]];
        let part = self.part(around.iter().map(|c| self.depth[*c]).sum::<f32>() / 4.0);
        // Près d'une paroi, la vraie distance compte : la paroi passe entre deux faces.
        let near = |axis: usize, one: usize, two: usize| {
            let held = |f: usize| self.weight[axis][f] < 0.0;
            if held(one) == held(two) {
                return 1.0;
            }
            let (free, wall) = if held(one) { (two, one) } else { (one, two) };
            let (d, e) = (self.wall_at_face(axis, free), self.wall_at_face(axis, wall));
            (d / (d - e)).clamp(NEAREST, 1.0).sqrt().recip()
        };
        let (one, two) = (near(a, i, i - s[b]), near(b, i, i - s[a]));
        let whole = add(0, a, i, one)
            && add(1, a, i - s[b], -one)
            && add(2, b, i, two)
            && add(3, b, i - s[a], -two);
        if whole {
            let mean = around.iter().map(|c| thick[*c]).sum::<f32>() / 4.0;
            out.stiff = mean * part * scale;
        }
        out
    }
}
