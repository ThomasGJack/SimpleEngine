//! Champ de distance sur une grille, et la surface qu'il dessine.

use glam::Vec3;
use rayon::prelude::*;

use crate::geom::Surface;

/// Grille régulière de valeurs aux nœuds : négatif dedans, positif dehors.
#[derive(Debug, Clone)]
pub struct Grid {
    /// Premier nœud.
    pub low: Vec3,
    /// Pas.
    pub step: f32,
    /// Nombre de nœuds par axe.
    pub n: [usize; 3],
    /// Valeurs, `x` le plus rapide.
    pub v: Vec<f32>,
}

impl Grid {
    /// Grille qui couvre `[low, high]`, remplie par `f`.
    pub fn fill(low: Vec3, high: Vec3, step: f32, f: impl Fn(Vec3) -> f32 + Sync) -> Self {
        let n = ((high - low) / step)
            .to_array()
            .map(|v| v.ceil().max(1.0) as usize + 1);
        let mut out = Self {
            low,
            step,
            n,
            v: Vec::new(),
        };
        out.v = (0..n[0] * n[1] * n[2])
            .into_par_iter()
            .with_min_len(1024)
            .map(|i| f(out.at(i)))
            .collect();
        out
    }

    /// Position d'un nœud.
    #[must_use]
    pub fn at(&self, i: usize) -> Vec3 {
        let [x, y, _] = self.n;
        self.low + Vec3::new((i % x) as f32, (i / x % y) as f32, (i / (x * y)) as f32) * self.step
    }

    /// Valeur en un point, `outside` hors de la grille.
    #[must_use]
    pub fn sample(&self, p: Vec3, outside: f32) -> f32 {
        let q = (p - self.low) / self.step;
        let f = q.floor();
        let t = q - f;
        let [nx, ny, nz] = self.n;
        if f.min_element() < 0.0
            || f.x as usize + 1 >= nx
            || f.y as usize + 1 >= ny
            || f.z as usize + 1 >= nz
        {
            return outside;
        }
        let i = f.z as usize * nx * ny + f.y as usize * nx + f.x as usize;
        let line = |i: usize| self.v[i] + (self.v[i + 1] - self.v[i]) * t.x;
        let face = |i: usize| line(i) + (line(i + nx) - line(i)) * t.y;
        face(i) + (face(i + nx * ny) - face(i)) * t.z
    }

    /// Boîte des nœuds négatifs.
    #[must_use]
    pub fn inside(&self) -> Option<(Vec3, Vec3)> {
        let mut b: Option<(Vec3, Vec3)> = None;
        for (i, v) in self.v.iter().enumerate() {
            if *v < 0.0 {
                let p = self.at(i);
                b = Some(b.map_or((p, p), |(l, h)| (l.min(p), h.max(p))));
            }
        }
        b
    }

    /// Surface au niveau zéro : un sommet par cellule traversée (« surface nets », S. Gibson
    /// 1998), fermée au bord de la grille.
    #[must_use]
    pub fn surface(&self) -> Surface {
        let [nx, ny, nz] = self.n;
        // Une couche de dehors tout autour, pour une surface toujours fermée.
        let (mx, my, mz) = (nx + 2, ny + 2, nz + 2);
        let value = |x: usize, y: usize, z: usize| {
            if x == 0 || y == 0 || z == 0 || x > nx || y > ny || z > nz {
                // Si grand que la surface passe exactement par le dernier nœud.
                1e12
            } else {
                self.v[((z - 1) * ny + y - 1) * nx + x - 1]
            }
        };
        let cells = [mx - 1, my - 1, mz - 1];
        let layers: Vec<Vec<(usize, Vec3)>> = (0..cells[2])
            .into_par_iter()
            .map(|z| {
                let mut out = Vec::new();
                for y in 0..cells[1] {
                    for x in 0..cells[0] {
                        let c: [f32; 8] = std::array::from_fn(|i| {
                            value(x + (i & 1), y + (i >> 1 & 1), z + (i >> 2))
                        });
                        let inside = c.iter().filter(|v| **v < 0.0).count();
                        if inside == 0 || inside == 8 {
                            continue;
                        }
                        let (mut sum, mut n) = (Vec3::ZERO, 0f32);
                        for a in 0..8usize {
                            for axis in 0..3 {
                                let b = a | 1 << axis;
                                if a == b || (c[a] < 0.0) == (c[b] < 0.0) {
                                    continue;
                                }
                                let mut p =
                                    Vec3::new((a & 1) as f32, (a >> 1 & 1) as f32, (a >> 2) as f32);
                                p[axis] = (c[a] / (c[a] - c[b])).clamp(0.0, 1.0);
                                sum += p;
                                n += 1.0;
                            }
                        }
                        let p = sum / n + Vec3::new(x as f32, y as f32, z as f32) - Vec3::ONE;
                        out.push(((z * cells[1] + y) * cells[0] + x, self.low + p * self.step));
                    }
                }
                out
            })
            .collect();
        let mut index = vec![u32::MAX; cells[0] * cells[1] * cells[2]];
        let mut points = Vec::new();
        for (cell, p) in layers.into_iter().flatten() {
            index[cell] = points.len() as u32;
            points.push(p);
        }
        let faces = (0..mz - 1)
            .into_par_iter()
            .flat_map_iter(|z| {
                let mut out = Vec::new();
                for y in 0..my - 1 {
                    for x in 0..mx - 1 {
                        let a = value(x, y, z) < 0.0;
                        for (d, u, v) in [
                            ([1, 0, 0], [0, 1, 0], [0, 0, 1]),
                            ([0, 1, 0], [0, 0, 1], [1, 0, 0]),
                            ([0, 0, 1], [1, 0, 0], [0, 1, 0]),
                        ] {
                            // Le bord est dehors : aucune arête n'y change de côté.
                            if [x, y, z]
                                .into_iter()
                                .zip(u)
                                .zip(v)
                                .any(|((p, u), v)| p < u + v)
                            {
                                continue;
                            }
                            let b = value(x + d[0], y + d[1], z + d[2]) < 0.0;
                            if a == b {
                                continue;
                            }
                            let cell = |i: usize, j: usize| {
                                let (x, y, z) = (
                                    x - u[0] * i - v[0] * j,
                                    y - u[1] * i - v[1] * j,
                                    z - u[2] * i - v[2] * j,
                                );
                                index[(z * cells[1] + y) * cells[0] + x]
                            };
                            let q = [cell(1, 1), cell(0, 1), cell(0, 0), cell(1, 0)];
                            let q = if a { q } else { [q[3], q[2], q[1], q[0]] };
                            // La plus courte diagonale.
                            let p = q.map(|i| points[i as usize]);
                            if p[0].distance_squared(p[2]) <= p[1].distance_squared(p[3]) {
                                out.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
                            } else {
                                out.extend([[q[1], q[2], q[3]], [q[1], q[3], q[0]]]);
                            }
                        }
                    }
                }
                out
            })
            .collect();
        Surface { points, faces }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_is_closed_and_has_the_right_volume() {
        // La seconde boule est coupée par le bas de la grille.
        for (z, want) in [(0.0, 4.0 / 3.0), (-1.0, 2.0 / 3.0)] {
            let low = Vec3::new(-1.3, -1.3, if z == 0.0 { -1.3 } else { 0.0 });
            let g = Grid::fill(low, Vec3::splat(1.3), 0.05, |p| p.length() - 1.0);
            let s = g.surface();
            let mut edges = std::collections::HashMap::new();
            for f in &s.faces {
                for i in 0..3 {
                    *edges.entry((f[i], f[(i + 1) % 3])).or_insert(0) += 1;
                }
            }
            assert!(
                edges
                    .iter()
                    .all(|((a, b), n)| edges.get(&(*b, *a)) == Some(n))
            );
            let want = want * std::f64::consts::PI;
            assert!(
                (s.volume() - want).abs() < 0.02 * want,
                "{} {want}",
                s.volume()
            );
        }
    }
}
