//! Viscosité : le liquide résiste à toute déformation, colle aux parois et ne subit rien de
//! l'air. Les trois composantes sont liées : c'est ce couplage qui fait plier et s'enrouler un
//! filet de miel (Batty et Bridson, 2008).

use glam::Vec3;

use super::Liquid;
use super::grid::{AXES, BLOCK, CELLS, Grid};
use super::pressure::{by_diagonal, solve};

const CHUNK: usize = 8192;
const NONE: u32 = u32::MAX;
const ROUNDS: usize = 200;
/// Erreur acceptée, rapportée au but.
const ERROR: f64 = 1e-2;
/// Diffusion par pas (en cellules carrées) sous laquelle chaque face se calcule seule, sans tenir
/// compte du mouvement que ses voisines auront à la fin du pas.
const FLUID: f32 = 1e-2;
/// Part de liquide sous laquelle une face ne compte pas.
const LEAST: f32 = 0.02;
/// Cisaillement (1/s) sous lequel une boue compte comme arrêtée.
const FROZEN: f32 = 0.05;
/// Rangées de faces prolongées autour du liquide.
const RINGS: usize = 2;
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

    /// Relève la viscosité de chaque cellule. À faire avant de pousser le liquide : l'élan d'un
    /// pas de chute, qu'une paroi va retenir, passerait pour un cisaillement et liquéfierait une
    /// boue arrêtée.
    pub fn stiffen(&mut self, liquid: &Liquid) {
        let usual = liquid.thickness.at(liquid.kelvin);
        let varies = liquid.yield_stress > 0.0 || liquid.cooling.is_some();
        let mut thick = std::mem::take(&mut self.thick);
        thick.clear();
        thick.resize(self.depth.len(), if varies { 0.0 } else { usual });
        if varies {
            let grid = &*self;
            se_core::par_for_each_mut(&mut thick, CELLS, |i, out| {
                if i >= BLOCK && grid.full[i] > 0.0 || grid.wall_at_center(i) <= 0.0 {
                    *out = liquid.thickness.at(grid.kelvin[i]);
                    if liquid.yield_stress > 0.0 {
                        *out += liquid.yield_stress / (grid.shear(i) + FROZEN);
                    }
                }
            });
        }
        self.thick = thick;
    }

    /// Viscosité d'un liquide très fluide, `numbers` cellules carrées par pas : presque rien à chaque
    /// pas, mais c'est elle qui calme une fine couche d'eau, retenue par le fond.
    fn rub(&mut self, numbers: f32) {
        for a in AXES {
            let from = std::mem::take(&mut self.velocity[a]);
            let mut next = from.clone();
            let grid = &*self;
            let weight = &grid.weight[a];
            se_core::par_for_each_mut(&mut next, CELLS, |i, out| {
                if weight[i] <= 0.0 || i < BLOCK {
                    return;
                }
                let own = from[i];
                let mut sum = 0.0;
                for b in AXES {
                    for near in [grid.down(b, i), grid.up(b, i)] {
                        let change = from[near] - own;
                        // La paroi passe à mi-chemin d'une face qui la longe. L'air, lui, ne retient rien.
                        sum += if weight[near] > 0.0 || (weight[near] < 0.0 && a == b) {
                            change
                        } else if weight[near] < 0.0 {
                            2.0 * change
                        } else {
                            0.0
                        };
                    }
                }
                *out += numbers * sum;
            });
            self.velocity[a] = next;
        }
    }

    /// Applique la viscosité, après une poussée de `push` (m/s). Rend le nombre de tours du calcul.
    pub fn thicken(&mut self, liquid: &Liquid, dt: f32, push: Vec3) -> usize {
        let usual = liquid.thickness.at(liquid.kelvin);
        let numbers = usual * dt / (liquid.density * self.cell * self.cell);
        self.held = Default::default();
        if numbers < FLUID && liquid.yield_stress <= 0.0 && liquid.cooling.is_none() {
            self.rub(numbers);
            return 0;
        }
        let grid = &*self;
        let thick = &self.thick;
        // Faces à trouver : celles d'une part de liquide, hors des parois.
        let mut names = [Vec::new(), Vec::new(), Vec::new()];
        let mut faces: Vec<(usize, u32, f32)> = Vec::new();
        for a in AXES {
            let mut parts = vec![0.0_f32; grid.depth.len()];
            se_core::par_for_each_mut(&mut parts, CELLS, |i, out| {
                if grid.weight[a][i] > 0.0 && i >= BLOCK {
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
            let mut s = grid.strain(*kind as usize, *i as usize, &names, thick, scale);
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
        // Un liquide épais tombe à vitesse presque constante : la viscosité reprend à chaque pas à peu
        // près l'élan que donne la pesanteur. Une face nouvelle part de la moitié de cet élan.
        let guess = if numbers > 1.0 {
            push * 0.5
        } else {
            Vec3::ZERO
        };
        let mut x: Vec<f32> = faces
            .iter()
            .map(|(a, i, _)| {
                let i = *i as usize;
                let known = grid.drag[*a].get(i).copied().unwrap_or(0.0);
                let change = if known == 0.0 { -guess[*a] } else { known * dt };
                grid.velocity[*a][i] + change
            })
            .chain([0.0])
            .collect();
        let mut stress = vec![0.0_f32; strains.len()];
        let rounds = solve(
            &mut x,
            &goal,
            &mut stress,
            |stress, v| {
                se_core::par_fill(&strains, stress, CHUNK, |_, s| {
                    let [a, b, c, d] = s.faces;
                    s.stiff
                        * (s.parts[0] * v[a as usize]
                            + s.parts[1] * v[b as usize]
                            + s.parts[2] * v[c as usize]
                            + s.parts[3] * v[d as usize])
                });
            },
            |stress, v, i| {
                let row = &rows[i];
                let mut sum = row.mass * v[i];
                for (n, part) in row.strains.iter().zip(&row.parts) {
                    sum += part * stress[*n as usize];
                }
                sum
            },
            by_diagonal(|i| 1.0 / rows[i].diagonal),
            (ROUNDS, ERROR),
        );
        for drag in &mut self.drag {
            drag.clear();
            drag.resize(self.depth.len(), 0.0);
        }
        for ((a, i, _), v) in faces.iter().zip(&x) {
            let i = *i as usize;
            if v.is_finite() {
                self.drag[*a][i] = (*v - self.velocity[*a][i]) / dt;
                self.velocity[*a][i] = *v;
            }
        }
        self.held = names.map(|names| names.iter().map(|n| *n != NONE).collect());
        rounds
    }

    /// Prolonge autour du liquide la vitesse des faces où la viscosité a été appliquée : le bord
    /// d'un liquide épais suit son voisin, il ne tombe pas tout seul.
    pub fn spread(&mut self) {
        for (axis, known) in std::mem::take(&mut self.held).into_iter().enumerate() {
            if !known.is_empty() {
                self.spread_axis(axis, known);
            }
        }
    }

    fn spread_axis(&mut self, axis: usize, mut known: Vec<bool>) {
        for (known, weight) in known.iter_mut().zip(&self.weight[axis]) {
            *known |= *weight < 0.0;
        }
        for _ in 0..RINGS {
            let grid = &*self;
            let mut found = vec![None; known.len()];
            se_core::par_for_each_mut(&mut found, CELLS, |i, out| {
                if i < BLOCK || known[i] || grid.weight[axis][i] < 0.0 {
                    return;
                }
                let (mut sum, mut count) = (0.0, 0.0);
                for a in AXES {
                    for j in [grid.down(a, i), grid.up(a, i)] {
                        if known[j] {
                            sum += grid.velocity[axis][j];
                            count += 1.0;
                        }
                    }
                }
                *out = (count > 0.0).then(|| sum / count);
            });
            for (i, v) in found.into_iter().enumerate() {
                if let Some(v) = v {
                    self.velocity[axis][i] = v;
                    self.weight[axis][i] = self.weight[axis][i].max(f32::MIN_POSITIVE);
                    known[i] = true;
                }
            }
        }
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
