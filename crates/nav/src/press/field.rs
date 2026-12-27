//! Distance de marche jusqu'à une sortie, en tout point de la carte, étages compris.
//!
//! Une onde part de la sortie et avance de case en case à la vitesse d'un marcheur (équation
//! eikonale résolue par marche rapide, Sethian, 1996) : la distance est celle du vrai plus
//! court chemin, sans les escaliers d'un calcul de case en case, et la direction à prendre est
//! sa pente. L'onde avance de quelques milliers de cases par tick : une grande salle ne fige
//! pas le jeu quand l'alarme se déclenche.

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;

use glam::{Vec2, Vec3};

use crate::NavMesh;
use crate::mesh::CLIMB_COST;

/// Aucun voisin.
const NONE: u32 = u32::MAX;
/// Prix d'un mètre près d'un feu, en mètres.
const FIRE_COST: f32 = 20.0;
/// Voisins d'une case : −X, +X, −Z, +Z.
const SIDES: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// Sols marchables, cases reliées à leurs quatre voisines du même étage.
#[derive(Debug, Default)]
pub(crate) struct Surface {
    origin: Vec2,
    cell: f32,
    width: usize,
    depth: usize,
    /// Cases empilées en `(x, z)` : `first[c]..first[c + 1]`.
    first: Vec<u32>,
    heights: Vec<f32>,
    centers: Vec<Vec2>,
    links: Vec<[u32; 4]>,
}

impl Surface {
    pub(crate) fn new(mesh: &NavMesh) -> Self {
        let (width, depth) = mesh.grid_size();
        let config = mesh.config();
        let (origin, cell) = (mesh.origin(), config.cell_size);
        let levels = mesh.has_levels();
        let (mut first, mut heights, mut centers) = (
            Vec::with_capacity(width * depth + 1),
            Vec::new(),
            Vec::new(),
        );
        first.push(0);
        for z in 0..depth {
            for x in 0..width {
                let p = origin + (Vec2::new(x as f32, z as f32) + 0.5) * cell;
                if levels {
                    heights.extend(mesh.floors(p));
                } else if mesh.cell_walkable(x, z) {
                    heights.push(mesh.height(p));
                }
                centers.resize(heights.len(), p);
                first.push(heights.len() as u32);
            }
        }
        let mut s = Self {
            origin,
            cell,
            width,
            depth,
            first,
            heights,
            centers,
            links: Vec::new(),
        };
        // Même règle que la marche : une marche au plus d'une case à l'autre.
        let step = config
            .max_step
            .max(cell * config.max_slope_degrees.to_radians().tan())
            + 0.02;
        s.links = (0..depth * width)
            .flat_map(|c| (s.first[c]..s.first[c + 1]).map(move |i| (c, i)))
            .map(|(c, i)| {
                let (x, z) = ((c % width) as i32, (c / width) as i32);
                SIDES.map(|(dx, dz)| {
                    s.at(x + dx, z + dz, s.heights[i as usize], step)
                        .unwrap_or(NONE)
                })
            })
            .collect();
        s
    }

    pub(crate) fn len(&self) -> usize {
        self.heights.len()
    }

    fn at(&self, x: i32, z: i32, y: f32, step: f32) -> Option<u32> {
        if x < 0 || z < 0 || x as usize >= self.width || z as usize >= self.depth {
            return None;
        }
        let c = z as usize * self.width + x as usize;
        (self.first[c]..self.first[c + 1])
            .map(|i| (i, (self.heights[i as usize] - y).abs()))
            .filter(|(_, d)| *d <= step)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Case sous `p`, à la hauteur `y` ; contre un mur, la plus proche dans `rings` cases.
    pub(crate) fn locate(&self, p: Vec2, y: f32, rings: i32) -> Option<u32> {
        let f = ((p - self.origin) / self.cell).floor();
        let (x, z) = (f.x as i32, f.y as i32);
        if let Some(i) = self.at(x, z, y, 0.6) {
            return Some(i);
        }
        let mut best: Option<(f32, u32)> = None;
        for dz in -rings..=rings {
            for dx in -rings..=rings {
                if let Some(i) = self.at(x + dx, z + dz, y, 0.6) {
                    let d = self.centers[i as usize].distance_squared(p);
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, i));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    pub(crate) fn point(&self, i: u32) -> Vec3 {
        let c = self.centers[i as usize];
        Vec3::new(c.x, self.heights[i as usize], c.y)
    }

    /// Cases à moins de `radius` de `p`, à la hauteur `y`.
    pub(crate) fn around(&self, p: Vec2, y: f32, radius: f32, mut f: impl FnMut(u32)) {
        let low = ((p - radius - self.origin) / self.cell).floor();
        let high = ((p + radius - self.origin) / self.cell).floor();
        for z in low.y as i32..=high.y as i32 {
            for x in low.x as i32..=high.x as i32 {
                if let Some(i) = self.at(x, z, y, 1.0)
                    && self.centers[i as usize].distance(p) <= radius
                {
                    f(i);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Front(f32, u32);
impl Eq for Front {}
impl PartialOrd for Front {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Front {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0).then(self.1.cmp(&other.1))
    }
}

/// Distance de marche jusqu'à une sortie (m), en cours ou finie.
#[derive(Debug, Default)]
pub(crate) struct Field {
    distance: Vec<f32>,
    done: Vec<bool>,
    front: BinaryHeap<Reverse<Front>>,
    avoid: Vec<bool>,
}

impl Field {
    /// Départ de l'onde : les cases `seeds`. Les cases `avoid` (abords d'un feu) coûtent
    /// [`FIRE_COST`] fois plus : on n'y passe que pour en sortir.
    pub(crate) fn new(surface: &Surface, seeds: &[u32], avoid: &[bool]) -> Self {
        let mut field = Self {
            distance: vec![f32::INFINITY; surface.len()],
            done: vec![false; surface.len()],
            front: BinaryHeap::new(),
            avoid: avoid.to_vec(),
        };
        for &i in seeds {
            field.distance[i as usize] = 0.0;
            field.front.push(Reverse(Front(0.0, i)));
        }
        field
    }

    pub(crate) fn ready(&self) -> bool {
        self.front.is_empty()
    }

    /// Avance l'onde de `budget` cases au plus ; renvoie ce qui reste du budget.
    pub(crate) fn grow(&mut self, surface: &Surface, mut budget: usize) -> usize {
        while budget > 0 {
            let Some(Reverse(Front(d, i))) = self.front.pop() else {
                self.done = Vec::new();
                self.avoid = Vec::new();
                break;
            };
            let at = i as usize;
            if self.done[at] || d > self.distance[at] {
                continue;
            }
            self.done[at] = true;
            budget -= 1;
            for n in surface.links[at] {
                if n == NONE || self.done[n as usize] {
                    continue;
                }
                let new = self.arrival(surface, n);
                if new < self.distance[n as usize] {
                    self.distance[n as usize] = new;
                    self.front.push(Reverse(Front(new, n)));
                }
            }
        }
        budget
    }

    /// Distance d'une case d'après ses voisines déjà atteintes.
    fn arrival(&self, surface: &Surface, i: u32) -> f32 {
        let links = &surface.links[i as usize];
        let y = surface.heights[i as usize];
        let price = if self.avoid.get(i as usize) == Some(&true) {
            FIRE_COST
        } else {
            1.0
        };
        // Par axe : la voisine la plus proche, et le prix du pas (monter ou descendre coûte).
        let axis = |a: u32, b: u32| {
            [a, b]
                .into_iter()
                .filter(|n| *n != NONE && self.done[*n as usize])
                .map(|n| {
                    let climb = (surface.heights[n as usize] - y).abs();
                    (
                        self.distance[n as usize],
                        (surface.cell + climb * CLIMB_COST) * price,
                    )
                })
                .min_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)))
        };
        match (axis(links[0], links[1]), axis(links[2], links[3])) {
            (Some((a, ha)), Some((b, hb))) => {
                // ((t − a) / ha)² + ((t − b) / hb)² = 1
                let (pa, pb) = (1.0 / (ha * ha), 1.0 / (hb * hb));
                let mean = (a * pa + b * pb) / (pa + pb);
                let rest = (1.0 - pa * pb / (pa + pb) * (a - b) * (a - b)) / (pa + pb);
                if rest > 0.0 {
                    let t = mean + rest.sqrt();
                    if t >= a.max(b) {
                        return t;
                    }
                }
                (a + ha).min(b + hb)
            }
            (Some((a, h)), None) | (None, Some((a, h))) => a + h,
            (None, None) => f32::INFINITY,
        }
    }

    /// Distance (m) depuis la case `i` ; `None` : pas encore atteinte, ou injoignable.
    pub(crate) fn distance(&self, i: u32) -> Option<f32> {
        let d = self.distance[i as usize];
        d.is_finite().then_some(d)
    }

    /// Pente de la distance dans une case.
    fn slope(&self, surface: &Surface, i: u32) -> Vec2 {
        let d = self.distance[i as usize];
        let links = &surface.links[i as usize];
        let axis = |low: u32, high: u32| {
            let get = |n: u32| {
                (n != NONE)
                    .then(|| self.distance[n as usize])
                    .filter(|v| v.is_finite())
            };
            // Vers la voisine la plus proche de la sortie : pas de moyenne à travers une arête.
            let (a, b) = (get(low).unwrap_or(d), get(high).unwrap_or(d));
            if a < d && a <= b {
                -(d - a)
            } else if b < d {
                d - b
            } else {
                0.0
            }
        };
        Vec2::new(axis(links[0], links[1]), axis(links[2], links[3]))
    }

    /// Direction à prendre en `p`, depuis la case `i` où il se tient.
    pub(crate) fn direction(&self, surface: &Surface, i: u32, p: Vec2) -> Option<Vec2> {
        self.distance(i)?;
        let off = (p - surface.centers[i as usize]) / surface.cell;
        if off.abs().max_element() > 0.75 {
            // Hors des cases (serré contre un mur) : comme la case la plus proche.
            return self.slope(surface, i).try_normalize();
        }
        // Mélange des quatre cases autour du point : la direction ne saute pas d'une case à
        // l'autre.
        let links = &surface.links[i as usize];
        let x = links[usize::from(off.x > 0.0)];
        let z = links[2 + usize::from(off.y > 0.0)];
        let corner = if x == NONE {
            NONE
        } else {
            surface.links[x as usize][2 + usize::from(off.y > 0.0)]
        };
        let (tx, tz) = (off.x.abs(), off.y.abs());
        let mut sum = self.slope(surface, i) * ((1.0 - tx) * (1.0 - tz));
        for (n, w) in [
            (x, tx * (1.0 - tz)),
            (z, (1.0 - tx) * tz),
            (corner, tx * tz),
        ] {
            if n != NONE && self.distance(n).is_some() {
                sum += self.slope(surface, n) * w;
            }
        }
        sum.try_normalize()
            .or_else(|| self.slope(surface, i).try_normalize())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::Arc;

    use super::*;
    use crate::{FlatGround, Footprint, NavConfig};

    #[test]
    fn distance_goes_around_a_wall() {
        let config = NavConfig {
            min: [-10.0, -10.0],
            max: [10.0, 10.0],
            cell_size: 0.2,
            agent_radius: 0.06,
            ..NavConfig::default()
        };
        // Mur le long de X, percé d'une porte de 0,8 m en x = 5.
        let walls = [
            (
                1,
                Footprint::rect(Vec2::new(-2.7, 0.0), Vec2::new(7.3, 0.2)),
            ),
            (2, Footprint::rect(Vec2::new(7.7, 0.0), Vec2::new(2.3, 0.2))),
        ];
        let mesh = NavMesh::build(config, Arc::new(FlatGround::new(0.0)), walls).unwrap();
        let s = Surface::new(&mesh);
        let goal = s.locate(Vec2::new(-5.0, 8.0), 0.0, 1).unwrap();
        let mut f = Field::new(&s, &[goal], &[]);
        let mut rounds = 0;
        while !f.ready() {
            f.grow(&s, 500);
            rounds += 1;
        }
        assert!(rounds > 5, "réparti sur {rounds} ticks");
        let from = Vec2::new(-5.0, -8.0);
        let i = s.locate(from, 0.0, 1).unwrap();
        let real = from.distance(Vec2::new(4.9, -0.3))
            + Vec2::new(4.9, 0.3).distance(Vec2::new(-5.0, 8.0))
            + 0.6;
        let found = f.distance(i).unwrap();
        assert!((found - real).abs() < real * 0.04, "{found} pour {real}");
        // En suivant la pente, on arrive.
        let mut p = from;
        for _ in 0..600 {
            let i = s.locate(p, 0.0, 2).unwrap();
            p += f.direction(&s, i, p).unwrap_or_default() * 0.05;
        }
        assert!(p.distance(Vec2::new(-5.0, 8.0)) < 1.0, "{p}");
    }
}
