//! Peau du liquide : une surface lisse tirée de la grille, et les gouttes qui s'en sont séparées.

use glam::{IVec3, Vec3};

use super::grid::{AXES, Grid};
use super::{Bulk, Parcel};
use crate::Droplet;

/// Sommet de la peau.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinPoint {
    pub at: Vec3,
    /// Vers l'air.
    pub normal: Vec3,
    pub velocity: Vec3,
    /// Liquide à traverser derrière ce point (m).
    pub thick: f32,
    /// Temps passé à l'air (s).
    pub age: f32,
    /// `true` sur un filet en l'air : on voit au travers des deux côtés.
    pub thread: bool,
}

/// Surface fermée : trois sommets par triangle.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Skin {
    pub points: Vec<SkinPoint>,
    pub triangles: Vec<u32>,
    /// Gouttes trop petites pour la grille.
    pub loose: Vec<Droplet>,
}

/// Cellules traversées au plus pour mesurer l'épaisseur.
const DEEP: usize = 48;
/// Épaisseur d'un filet, en cellules, au plus.
const THREAD: f32 = 9.0;
const NONE: u32 = u32::MAX;
const BLOCK: usize = 64;

impl Bulk {
    /// Peau du liquide au dernier calcul.
    #[must_use]
    pub fn skin(&self) -> Skin {
        let grid = &self.grid;
        let cell = self.cell;
        if grid.depth.len() <= BLOCK || self.parcels.is_empty() {
            return Skin {
                loose: self.parcels.iter().map(|p| self.droplet(p)).collect(),
                ..Skin::default()
            };
        }
        let soft = smooth(grid);
        let ages = if self.liquid.cooling.is_some() {
            self.ages()
        } else {
            Vec::new()
        };
        // Cases traversées : chacune entre huit centres de cellules, rangée sous son premier.
        let corners = |i: usize| -> [usize; 8] {
            let x = grid.up(0, i);
            let (y, xy) = (grid.up(1, i), grid.up(1, x));
            [
                i,
                x,
                y,
                xy,
                grid.up(2, i),
                grid.up(2, x),
                grid.up(2, y),
                grid.up(2, xy),
            ]
        };
        let cells: Vec<u32> = (BLOCK as u32..soft.len() as u32).collect();
        let found: Vec<Option<SkinPoint>> = se_core::par_map(&cells, 1024, |_, i| {
            let i = *i as usize;
            let around = corners(i);
            let values = around.map(|c| soft[c]);
            let wet = values.iter().filter(|v| **v < 0.0).count();
            if wet == 0 || wet == 8 {
                return None;
            }
            let bit = |k: usize| Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32);
            let (mut sum, mut count) = (Vec3::ZERO, 0.0);
            let mut normal = Vec3::ZERO;
            for (k, value) in values.iter().enumerate() {
                normal += (bit(k) * 2.0 - 1.0) * *value;
                for axis in [1, 2, 4] {
                    let j = k | axis;
                    if j != k && (*value < 0.0) != (values[j] < 0.0) {
                        sum += bit(k).lerp(bit(j), value / (value - values[j]));
                        count += 1.0;
                    }
                }
            }
            let normal = normal.normalize_or(Vec3::Y);
            let place = grid.place(i) + 0.5 + sum / count;
            let mut velocity = Vec3::ZERO;
            for a in AXES {
                let (mut total, mut weight) = (0.0, 0.0);
                for c in around {
                    for f in [c, grid.up(a, c)] {
                        if grid.weight[a][f] > 0.0 {
                            total += grid.velocity[a][f];
                            weight += 1.0;
                        }
                    }
                }
                if weight > 0.0 {
                    velocity[a] = total / weight;
                }
            }
            // En ligne droite dans le liquide, jusqu'à ressortir ou toucher le fond.
            let (mut thick, mut through) = (0.0, false);
            for n in 1..DEEP {
                let at = place - normal * (n as f32 * 0.8);
                let c = grid.index_of(at.floor().as_ivec3());
                thick = n as f32 * 0.8;
                if c < BLOCK || soft[c] >= 0.0 {
                    through = c < BLOCK || grid.wall_at_center(c) > 0.0;
                    break;
                }
            }
            let free = grid.wall_at_center(i) > 1.5 * cell;
            let (mut old, mut count) = (0.0, 0.0);
            for c in around {
                if let Some((age, n)) = ages.get(c) {
                    old += age;
                    count += n;
                }
            }
            Some(SkinPoint {
                // La grille a été relevée avant que les particules n'avancent.
                at: place * cell + velocity * self.last,
                normal,
                velocity,
                thick: (thick - 0.4).max(0.3) * cell,
                age: if count > 0.0 { old / count } else { 0.0 },
                thread: free && through && thick < THREAD,
            })
        });
        let mut names = vec![NONE; soft.len()];
        let mut points = Vec::new();
        for (i, point) in cells.iter().zip(found) {
            if let Some(point) = point {
                names[*i as usize] = points.len() as u32;
                points.push(point);
            }
        }
        let mut triangles = Vec::new();
        for i in BLOCK..soft.len() {
            let here = soft[i] < 0.0;
            for a in AXES {
                let next = grid.up(a, i);
                if here == (soft[next] < 0.0) {
                    continue;
                }
                // Les quatre cases autour de cette arête forment un carré.
                let (u, v) = ((a + 1) % 3, (a + 2) % 3);
                let quad = [
                    grid.down(v, grid.down(u, i)),
                    grid.down(v, i),
                    i,
                    grid.down(u, i),
                ]
                .map(|c| names[c]);
                if quad.contains(&NONE) {
                    continue;
                }
                let [a, b, c, d] = quad;
                triangles.extend(if here {
                    [a, b, c, a, c, d]
                } else {
                    [a, c, b, a, d, c]
                });
            }
        }
        // Une goutte seule ne remplit aucune cellule.
        let loose = self
            .parcels
            .iter()
            .filter(|p| {
                let c = grid.index_of((p.at / cell).floor().as_ivec3());
                c < BLOCK || soft[c] > 0.35 * cell
            })
            .map(|p| self.droplet(p))
            .collect();
        Skin {
            points,
            triangles,
            loose,
        }
    }

    fn droplet(&self, p: &Parcel) -> Droplet {
        Droplet {
            at: p.at,
            velocity: p.velocity,
            volume: self.parcel_volume(),
            age: p.bared,
            rests: self.grid.rests(p.at),
            ..Droplet::default()
        }
    }

    /// Temps passé à l'air dans chaque cellule : somme, et nombre de particules.
    fn ages(&self) -> Vec<(f32, f32)> {
        let mut out = vec![(0.0, 0.0); self.grid.depth.len()];
        for p in &self.parcels {
            let c = self.grid.index_of((p.at / self.cell).floor().as_ivec3());
            if c >= BLOCK {
                out[c].0 += p.bared;
                out[c].1 += 1.0;
            }
        }
        out
    }
}

/// Distance à la surface, lissée : les particules y laissent un grain que l'œil verrait.
fn smooth(grid: &Grid) -> Vec<f32> {
    let mut soft = grid.depth.clone();
    let mut next = vec![0.0; soft.len()];
    for a in AXES {
        let from = &soft;
        se_core::par_for_each_mut(&mut next, 2048, |i, out| {
            *out = 0.5 * from[i] + 0.25 * (from[grid.down(a, i)] + from[grid.up(a, i)]);
        });
        std::mem::swap(&mut soft, &mut next);
    }
    soft
}

impl Grid {
    /// Premier coin de la cellule `i`, en cellules du monde.
    fn place(&self, i: usize) -> Vec3 {
        let l = (i % BLOCK) as i32;
        (self.corner(i / BLOCK) + IVec3::new(l % 4, l / 4 % 4, l / 16)).as_vec3()
    }
}
