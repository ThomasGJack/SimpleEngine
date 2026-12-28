//! Réduit une surface à un budget de triangles, au moindre écart (quadriques, M. Garland et
//! P. Heckbert 1997).

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use glam::{DMat3, DVec3, Vec3};

use crate::geom::Surface;

/// Somme de carrés de distances à des plans.
#[derive(Debug, Clone, Copy, Default)]
struct Quadric {
    m: [f64; 6],
    v: DVec3,
    c: f64,
}

impl Quadric {
    fn plane(n: DVec3, d: f64, w: f64) -> Self {
        Self {
            m: [
                n.x * n.x,
                n.x * n.y,
                n.x * n.z,
                n.y * n.y,
                n.y * n.z,
                n.z * n.z,
            ]
            .map(|v| v * w),
            v: n * d * w,
            c: d * d * w,
        }
    }

    fn plus(self, o: Self) -> Self {
        Self {
            m: std::array::from_fn(|i| self.m[i] + o.m[i]),
            v: self.v + o.v,
            c: self.c + o.c,
        }
    }

    fn matrix(&self) -> DMat3 {
        let [a, b, c, d, e, f] = self.m;
        DMat3::from_cols_array(&[a, b, c, b, d, e, c, e, f])
    }

    fn at(&self, p: DVec3) -> f64 {
        (p.dot(self.matrix() * p) + 2.0 * self.v.dot(p) + self.c).max(0.0)
    }

    /// Point de moindre coût, s'il est bien défini et proche de l'arête.
    fn best(&self, a: DVec3, b: DVec3) -> (DVec3, f64) {
        let m = self.matrix();
        let size = m.x_axis.x + m.y_axis.y + m.z_axis.z;
        let mid = (a + b) * 0.5;
        if m.determinant() > 1e-6 * (size / 3.0).powi(3) {
            let p = -(m.inverse() * self.v);
            if p.distance(mid) < 1.5 * a.distance(b) {
                return (p, self.at(p));
            }
        }
        [mid, a, b]
            .into_iter()
            .map(|p| (p, self.at(p)))
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .unwrap_or((mid, f64::MAX))
    }
}

struct Try {
    cost: f64,
    a: u32,
    b: u32,
    /// Âge des deux sommets au moment du calcul.
    age: u32,
    to: DVec3,
}

impl PartialEq for Try {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Try {}
impl PartialOrd for Try {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Try {
    fn cmp(&self, o: &Self) -> Ordering {
        // Le tas rend le plus grand : ordre inversé, puis indices pour rester déterministe.
        o.cost
            .total_cmp(&self.cost)
            .then((o.a, o.b).cmp(&(self.a, self.b)))
    }
}

/// Réduit `s` à `budget` triangles au plus.
#[must_use]
pub fn decimate(s: &Surface, budget: usize) -> Surface {
    let mut points: Vec<DVec3> = s.points.iter().map(|p| p.as_dvec3()).collect();
    let mut faces = s.faces.clone();
    let n = points.len();
    let mut q = vec![Quadric::default(); n];
    let mut of: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (f, t) in faces.iter().enumerate() {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let n = (b - a).cross(c - a);
        let area = n.length();
        for i in t {
            of[*i as usize].push(f as u32);
        }
        if area > 0.0 {
            let n = n / area;
            let k = Quadric::plane(n, -n.dot(a), area);
            for i in t {
                q[*i as usize] = q[*i as usize].plus(k);
            }
        }
    }
    let mut age = vec![0u32; n];
    let attempt = |a: u32, b: u32, points: &[DVec3], q: &[Quadric], age: &[u32]| {
        let (a, b) = (a.min(b), a.max(b));
        let (i, j) = (a as usize, b as usize);
        let (to, cost) = q[i].plus(q[j]).best(points[i], points[j]);
        // Un rien de longueur, pour que les surfaces planes fusionnent en triangles réguliers.
        let cost = cost + 1e-9 * points[i].distance_squared(points[j]).powi(2);
        Try {
            cost,
            a,
            b,
            age: age[i] + age[j],
            to,
        }
    };
    let mut heap = BinaryHeap::with_capacity(faces.len() * 2);
    for t in &faces {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a < b {
                heap.push(attempt(a, b, &points, &q, &age));
            }
        }
    }
    let mut alive = faces.len();
    let mut dead = vec![false; faces.len()];
    let around = |v: u32, of: &[Vec<u32>], faces: &[[u32; 3]]| {
        let mut all: Vec<u32> = of[v as usize]
            .iter()
            .flat_map(|f| faces[*f as usize])
            .filter(|i| *i != v)
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    while alive > budget {
        let Some(t) = heap.pop() else { break };
        let (a, b) = (t.a as usize, t.b as usize);
        if age[a] == u32::MAX || age[b] == u32::MAX || age[a] + age[b] != t.age {
            continue;
        }
        // La surface doit rester une surface : deux voisins communs, pas plus.
        let (na, nb) = (around(t.a, &of, &faces), around(t.b, &of, &faces));
        let common = na.iter().filter(|i| nb.binary_search(i).is_ok()).count();
        if common != 2 {
            continue;
        }
        let folds = [(t.a, t.b), (t.b, t.a)].into_iter().any(|(v, other)| {
            of[v as usize].iter().any(|f| {
                let t0 = faces[*f as usize];
                if t0.contains(&other) {
                    return false;
                }
                let old = t0.map(|i| points[i as usize]);
                let new = t0.map(|i| if i == v { t.to } else { points[i as usize] });
                let n = |p: [DVec3; 3]| (p[1] - p[0]).cross(p[2] - p[0]);
                let (n0, n1) = (n(old), n(new));
                n0.dot(n1) < 0.2 * n0.length() * n1.length()
            })
        });
        if folds {
            continue;
        }
        points[a] = t.to;
        q[a] = q[a].plus(q[b]);
        age[a] += age[b] + 1;
        age[b] = u32::MAX;
        for f in std::mem::take(&mut of[b]) {
            let face = &mut faces[f as usize];
            if face.contains(&t.a) {
                dead[f as usize] = true;
                alive -= 1;
                for i in *face {
                    if i != t.b {
                        of[i as usize].retain(|g| *g != f);
                    }
                }
            } else {
                for i in face.iter_mut() {
                    if *i == t.b {
                        *i = t.a;
                    }
                }
                of[a].push(f);
            }
        }
        for i in around(t.a, &of, &faces) {
            heap.push(attempt(t.a, i, &points, &q, &age));
        }
    }
    let mut out = Surface {
        points: points
            .into_iter()
            .map(|p| p.as_vec3())
            .collect::<Vec<Vec3>>(),
        faces: faces
            .into_iter()
            .zip(dead)
            .filter(|(_, d)| !d)
            .map(|(f, _)| f)
            .collect(),
    };
    out.compact();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::grid::Grid;

    #[test]
    fn a_ball_keeps_its_volume_and_stays_closed() {
        let g = Grid::fill(Vec3::splat(-1.2), Vec3::splat(1.2), 0.06, |p| {
            p.length() - 1.0
        });
        let full = g.surface();
        let small = decimate(&full, 600);
        assert!(small.faces.len() <= 600 && small.faces.len() > 500);
        assert!((small.volume() / full.volume() - 1.0).abs() < 0.01);
        let edges: std::collections::HashSet<_> = small
            .faces
            .iter()
            .flat_map(|f| (0..3).map(|i| (f[i], f[(i + 1) % 3])))
            .collect();
        assert!(edges.iter().all(|(a, b)| edges.contains(&(*b, *a))));
    }
}
