//! Viscosité : le liquide résiste à toute déformation, colle aux parois et ne subit rien de
//! l'air. Les trois composantes sont liées : c'est ce couplage qui fait plier et s'enrouler un
//! filet de miel (Batty et Bridson, 2008).

use super::Liquid;
use super::grid::{AXES, Grid};
use super::pressure::solve;

const CHUNK: usize = 1024;
const NONE: u32 = u32::MAX;
const ROUNDS: usize = 200;
const ERROR: f64 = 1e-2;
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
    mass: f32,
    diagonal: f32,
}

impl Grid {
    fn part(&self, depth: f32) -> f32 {
        (0.5 - depth / self.cell).clamp(0.0, 1.0)
    }

    /// Vitesse de déformation au centre de chaque cellule liquide (1/s).
    fn shear(&self, i: usize) -> f32 {
        let mut sum = 0.0;
        for a in AXES {
            let v = &self.velocity[a];
            let along = (v[self.up(a, i)] - v[i]) / self.cell;
            sum += 2.0 * along * along;
            let b = (a + 1) % 3;
            let slope = |v: &[f32], own: usize, other: usize| {
                let (over, under) = (self.up(other, i), self.down(other, i));
                (v[over] + v[self.up(own, over)] - v[under] - v[self.up(own, under)])
                    / (4.0 * self.cell)
            };
            let cross = slope(v, a, b) + slope(&self.velocity[b], b, a);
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
        let mut thick = vec![0.0_f32; grid.depth.len()];
        let varies = liquid.yield_stress > 0.0 || liquid.cooling.is_some();
        se_core::par_for_each_mut(&mut thick, 4096, |i, out| {
            if !varies {
                *out = usual;
            } else if i >= 64 && grid.full[i] > 0.0 || grid.wall_at_center(i) <= 0.0 {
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
            let mut parts = vec![0.0_f32; grid.depth.len()];
            se_core::par_for_each_mut(&mut parts, 4096, |i, out| {
                if grid.weight[a][i] > 0.0 && i >= 64 {
                    *out = grid.part((grid.depth[i] + grid.depth[grid.down(a, i)]) / 2.0);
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
        // Une face de plus, toujours immobile, remplace les absentes.
        let still = faces.len() as u32;
        // Efforts : trois étirements au centre de chaque cellule, trois cisaillements par arête.
        // Celui d'une arête est rangé sous l'axe qu'elle suit.
        let around = |a: usize, i: usize| {
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            [
                (i, a),
                (grid.down(a, i), a),
                (i, 3 + c),
                (grid.up(b, i), 3 + c),
                (i, 3 + b),
                (grid.up(c, i), 3 + b),
            ]
        };
        let mut slots = vec![[0_u32; 6]; grid.depth.len()];
        for (a, i, _) in &faces {
            for (j, kind) in around(*a, *i as usize) {
                slots[j][kind] = 1;
            }
        }
        // Le premier effort est nul : il remplace les absents.
        let mut wanted: Vec<(u8, u32)> = vec![(0, 0)];
        for (i, slots) in (0_u32..).zip(&mut slots) {
            for (kind, slot) in (0_u8..).zip(slots) {
                if *slot != 0 {
                    *slot = wanted.len() as u32;
                    wanted.push((kind, i));
                }
            }
        }
        let cell = grid.cell;
        let scale = dt / (cell * cell);
        let strains: Vec<Strain> = se_core::par_map(&wanted, CHUNK, |_, (kind, i)| {
            let mut s = grid.strain(*kind as usize, *i as usize, &names, &thick, scale);
            for f in &mut s.faces {
                if *f == NONE || s.stiff <= 0.0 {
                    *f = still;
                }
            }
            s
        });
        let found = se_core::par_map(&faces, CHUNK, |n, (a, i, part)| {
            let mass = part * liquid.density;
            let mut row = Face {
                strains: [0; 6],
                parts: [0.0; 6],
                mass,
                diagonal: mass,
            };
            let mut goal = mass * grid.velocity[*a][*i as usize];
            for (k, (j, kind)) in around(*a, *i as usize).into_iter().enumerate() {
                let slot = slots[j][kind];
                let strain = &strains[slot as usize];
                if let Some(own) = strain.faces.iter().position(|f| *f as usize == n) {
                    let part = strain.parts[own];
                    row.strains[k] = slot;
                    row.parts[k] = part;
                    row.diagonal += strain.stiff * part * part;
                    goal -= strain.stiff * part * strain.wall;
                }
            }
            (row, goal)
        });
        let (mut rows, mut goal): (Vec<Face>, Vec<f32>) = found.into_iter().unzip();
        rows.push(Face {
            strains: [0; 6],
            parts: [0.0; 6],
            mass: 1.0,
            diagonal: 1.0,
        });
        goal.push(0.0);
        let mut x: Vec<f32> = faces
            .iter()
            .map(|(a, i, _)| grid.velocity[*a][*i as usize])
            .chain([0.0])
            .collect();
        let stress = std::cell::RefCell::new(vec![0.0_f32; strains.len()]);
        let rounds = solve(
            &mut x,
            &goal,
            |i| 1.0 / rows[i].diagonal,
            |v, out| {
                let mut stress = stress.borrow_mut();
                se_core::par_fill(&strains, &mut stress, CHUNK, |_, s| {
                    let [a, b, c, d] = s.faces;
                    s.stiff
                        * (s.parts[0] * v[a as usize]
                            + s.parts[1] * v[b as usize]
                            + s.parts[2] * v[c as usize]
                            + s.parts[3] * v[d as usize])
                });
                let stress = &*stress;
                se_core::par_fill(&rows, out, CHUNK, |i, row| {
                    let mut sum = row.mass * v[i];
                    for (n, part) in row.strains.iter().zip(&row.parts) {
                        sum += part * stress[*n as usize];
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
            let whole = add(0, kind, self.up(kind, i), 1.0) && add(1, kind, i, -1.0);
            if whole {
                out.stiff = 2.0 * thick[i] * part * scale;
            }
            return out;
        }
        let axis = kind - 3;
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let (under_a, under_b) = (self.down(a, i), self.down(b, i));
        let around = [i, under_a, under_b, self.down(a, under_b)];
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
        let (one, two) = (near(a, i, under_b), near(b, i, under_a));
        let whole = add(0, a, i, one)
            && add(1, a, under_b, -one)
            && add(2, b, i, two)
            && add(3, b, under_a, -two);
        if whole {
            let mean = around.iter().map(|c| thick[*c]).sum::<f32>() / 4.0;
            out.stiff = mean * part * scale;
        }
        out
    }
}
