//! Triangles, lancers de rayons, volume et dimensions d'un objet.

use glam::{DMat3, DVec2, DVec3, Vec3};
use rayon::prelude::*;

/// Surface triangulée, en mètres. Le repère de travail a Z vers le haut, table à `z = 0`.
#[derive(Debug, Clone, Default)]
pub struct Surface {
    /// Sommets.
    pub points: Vec<Vec3>,
    /// Triangles, tournés vers l'extérieur.
    pub faces: Vec<[u32; 3]>,
}

/// Dimensions d'un objet posé : longueur, largeur (rectangle le plus serré vu de dessus) et
/// hauteur.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Size {
    /// Plus grand côté vu de dessus (m).
    pub length: f64,
    /// Plus petit côté vu de dessus (m).
    pub width: f64,
    /// Hauteur (m).
    pub height: f64,
    /// Direction de la longueur, en radians autour de la verticale.
    pub yaw: f64,
}

impl Size {
    /// Plus grande des trois dimensions.
    #[must_use]
    pub fn largest(&self) -> f64 {
        self.length.max(self.width).max(self.height)
    }
}

impl Surface {
    /// Coins d'un triangle.
    #[must_use]
    pub fn corners(&self, face: usize) -> [Vec3; 3] {
        self.faces[face].map(|i| self.points[i as usize])
    }

    /// Boîte alignée sur les axes ; `None` sans sommet.
    #[must_use]
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = *self.points.first()?;
        Some(
            self.points
                .iter()
                .fold((first, first), |(a, b), p| (a.min(*p), b.max(*p))),
        )
    }

    /// Volume enfermé (m³), par le théorème de la divergence.
    #[must_use]
    pub fn volume(&self) -> f64 {
        let origin = self.bounds().map_or(Vec3::ZERO, |(a, b)| (a + b) * 0.5);
        (0..self.faces.len())
            .map(|f| {
                let [a, b, c] = self.corners(f).map(|p| (p - origin).as_dvec3());
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// Aire (m²).
    #[must_use]
    pub fn area(&self) -> f64 {
        (0..self.faces.len())
            .map(|f| {
                let [a, b, c] = self.corners(f).map(Vec3::as_dvec3);
                (b - a).cross(c - a).length() * 0.5
            })
            .sum()
    }

    /// Dimensions de l'objet posé (rectangle d'aire minimale vu de dessus).
    #[must_use]
    pub fn size(&self) -> Option<Size> {
        let (lo, hi) = self.bounds()?;
        let flat: Vec<DVec2> = self
            .points
            .iter()
            .map(|p| DVec2::new(f64::from(p.x), f64::from(p.y)))
            .collect();
        let hull = convex_hull(&flat);
        let mut best = (f64::INFINITY, 0.0, 0.0, 0.0);
        for i in 0..hull.len() {
            let e = hull[(i + 1) % hull.len()] - hull[i];
            if e.length_squared() < 1e-18 {
                continue;
            }
            let u = e.normalize();
            let v = u.perp();
            let span = |d: DVec2| {
                let (a, b) = hull
                    .iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
                        (a.min(p.dot(d)), b.max(p.dot(d)))
                    });
                b - a
            };
            let (l, w) = (span(u), span(v));
            if l * w < best.0 {
                let yaw = u.y.atan2(u.x);
                best = if l >= w {
                    (l * w, l, w, yaw)
                } else {
                    (l * w, w, l, yaw + std::f64::consts::FRAC_PI_2)
                };
            }
        }
        best.0.is_finite().then_some(Size {
            length: best.1,
            width: best.2,
            height: f64::from(hi.z - lo.z),
            yaw: best.3,
        })
    }

    /// Normales lissées des sommets.
    #[must_use]
    pub fn normals(&self) -> Vec<Vec3> {
        let mut out = vec![Vec3::ZERO; self.points.len()];
        for (f, t) in self.faces.iter().enumerate() {
            let [a, b, c] = self.corners(f);
            let n = (b - a).cross(c - a);
            for &i in t {
                out[i as usize] += n;
            }
        }
        out.into_iter()
            .map(|n| n.try_normalize().unwrap_or(Vec3::Z))
            .collect()
    }

    /// Ne garde que les morceaux d'aire au moins égale à `share` de l'aire du plus grand.
    pub fn drop_crumbs(&mut self, share: f64) {
        let mut root: Vec<u32> = (0..self.points.len() as u32).collect();
        fn find(root: &mut [u32], mut i: u32) -> u32 {
            while root[i as usize] != i {
                root[i as usize] = root[root[i as usize] as usize];
                i = root[i as usize];
            }
            i
        }
        for t in &self.faces {
            let a = find(&mut root, t[0]);
            for &v in &t[1..] {
                let b = find(&mut root, v);
                root[b as usize] = a;
            }
        }
        let mut area = std::collections::BTreeMap::new();
        let of: Vec<u32> = self.faces.iter().map(|t| find(&mut root, t[0])).collect();
        for (f, r) in of.iter().enumerate() {
            let [a, b, c] = self.corners(f).map(Vec3::as_dvec3);
            *area.entry(*r).or_insert(0.0) += (b - a).cross(c - a).length();
        }
        let top = area.values().copied().fold(0.0, f64::max);
        let mut keep = of.iter().map(|r| area[r] >= share * top);
        self.faces.retain(|_| keep.next().unwrap_or(false));
        self.compact();
    }

    /// Oublie les sommets qui ne servent plus.
    pub fn compact(&mut self) {
        let mut map = vec![u32::MAX; self.points.len()];
        let mut points = Vec::new();
        for t in &mut self.faces {
            for i in t {
                let m = &mut map[*i as usize];
                if *m == u32::MAX {
                    *m = points.len() as u32;
                    points.push(self.points[*i as usize]);
                }
                *i = *m;
            }
        }
        self.points = points;
    }
}

/// Enveloppe convexe dans le plan, sens direct.
#[must_use]
pub fn convex_hull(points: &[DVec2]) -> Vec<DVec2> {
    let mut p = points.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let half = |points: &mut dyn Iterator<Item = &DVec2>| {
        let mut h: Vec<DVec2> = Vec::new();
        for &q in points {
            while h.len() >= 2
                && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(q - h[h.len() - 1]) <= 0.0
            {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
        h
    };
    let mut out = half(&mut p.iter());
    out.extend(half(&mut p.iter().rev()));
    out
}

/// Appareil photo : le monde vers l'image, distorsion radiale comprise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Rotation monde → appareil (X à droite, Y vers le bas, Z devant).
    pub rot: DMat3,
    /// Translation monde → appareil.
    pub t: DVec3,
    /// Focale, en pixels.
    pub focal: f64,
    /// Distorsion radiale (r², r⁴).
    pub k: [f64; 2],
    /// Largeur et hauteur de l'image, en pixels.
    pub size: [u32; 2],
}

impl Camera {
    /// Appareil placé en `eye`, qui regarde `target`, Z vers le haut.
    #[must_use]
    pub fn look_at(eye: DVec3, target: DVec3, focal: f64, size: [u32; 2]) -> Self {
        let z = (target - eye).normalize_or(DVec3::NEG_Z);
        let x = z.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
        let y = z.cross(x);
        let rot = DMat3::from_cols(x, y, z).transpose();
        Self {
            rot,
            t: -(rot * eye),
            focal,
            k: [0.0; 2],
            size,
        }
    }

    /// Position dans le monde.
    #[must_use]
    pub fn center(&self) -> DVec3 {
        -(self.rot.transpose() * self.t)
    }

    /// Point du monde → repère de l'appareil.
    #[must_use]
    pub fn to_view(&self, p: DVec3) -> DVec3 {
        self.rot * p + self.t
    }

    /// Point du monde → pixel (`None` derrière l'appareil).
    #[must_use]
    pub fn project(&self, p: DVec3) -> Option<DVec2> {
        let v = self.to_view(p);
        (v.z > 1e-9).then(|| self.distort(v.truncate() / v.z))
    }

    /// Direction normalisée (z = 1) → pixel.
    #[must_use]
    pub fn distort(&self, q: DVec2) -> DVec2 {
        let r2 = q.length_squared();
        q * (1.0 + r2 * (self.k[0] + r2 * self.k[1])) * self.focal + self.middle()
    }

    /// Centre de l'image.
    #[must_use]
    pub fn middle(&self) -> DVec2 {
        DVec2::new(f64::from(self.size[0]), f64::from(self.size[1])) * 0.5
    }

    /// Pixel → direction dans le repère de l'appareil, `z = 1`.
    #[must_use]
    pub fn undistort(&self, px: DVec2) -> DVec2 {
        let d = (px - self.middle()) / self.focal;
        let mut q = d;
        for _ in 0..8 {
            let r2 = q.length_squared();
            q = d / (1.0 + r2 * (self.k[0] + r2 * self.k[1]));
        }
        q
    }

    /// Pixel → direction unitaire dans le monde.
    #[must_use]
    pub fn ray(&self, px: DVec2) -> DVec3 {
        (self.rot.transpose() * self.undistort(px).extend(1.0)).normalize_or(DVec3::Z)
    }
}

/// Point touché par un rayon.
#[derive(Debug, Clone, Copy)]
pub struct Hit {
    /// Distance.
    pub t: f32,
    /// Triangle.
    pub face: u32,
    /// Coordonnées dans le triangle (deuxième et troisième sommets).
    pub uv: [f32; 2],
}

#[derive(Debug, Clone, Copy)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    /// Feuille : premier triangle ; sinon : enfant de droite.
    at: u32,
    /// Triangles de la feuille, 0 pour un nœud.
    count: u32,
}

/// Arbre de boîtes, pour lancer des rayons.
#[derive(Debug)]
pub struct Bvh {
    nodes: Vec<Node>,
    order: Vec<u32>,
    corners: Vec<[Vec3; 3]>,
}

impl Bvh {
    /// Construit l'arbre d'une surface.
    #[must_use]
    pub fn new(surface: &Surface) -> Self {
        let all: Vec<[Vec3; 3]> = (0..surface.faces.len())
            .map(|f| surface.corners(f))
            .collect();
        let mid: Vec<Vec3> = all.iter().map(|c| (c[0] + c[1] + c[2]) / 3.0).collect();
        let mut order: Vec<u32> = (0..all.len() as u32).collect();
        let mut nodes = Vec::with_capacity(all.len());
        if !all.is_empty() {
            build(&mut nodes, &mut order, 0, &all, &mid);
        }
        let corners = order.iter().map(|&f| all[f as usize]).collect();
        Self {
            nodes,
            order,
            corners,
        }
    }

    /// Premier triangle touché avant `max`.
    #[must_use]
    pub fn cast(&self, from: Vec3, dir: Vec3, max: f32) -> Option<Hit> {
        self.walk(from, dir, max, false)
    }

    /// Y a-t-il quelque chose avant `max` ?
    #[must_use]
    pub fn blocked(&self, from: Vec3, dir: Vec3, max: f32) -> bool {
        self.walk(from, dir, max, true).is_some()
    }

    /// Nombre de surfaces traversées (parité : dedans ou dehors).
    #[must_use]
    pub fn crossings(&self, from: Vec3, dir: Vec3) -> usize {
        let (mut n, mut at) = (0, from);
        while let Some(h) = self.cast(at, dir, f32::INFINITY) {
            n += 1;
            at += dir * (h.t + 1e-6);
            if n > 10_000 {
                break;
            }
        }
        n
    }

    fn walk(&self, from: Vec3, dir: Vec3, max: f32, any: bool) -> Option<Hit> {
        let inv = dir.recip();
        let mut best: Option<Hit> = None;
        let mut limit = max;
        let mut stack = [0u32; 64];
        let mut top = usize::from(!self.nodes.is_empty());
        while top > 0 {
            top -= 1;
            let i = stack[top];
            let n = &self.nodes[i as usize];
            let (a, b) = ((n.lo - from) * inv, (n.hi - from) * inv);
            let near = a.min(b).max_element().max(0.0);
            let far = a.max(b).min_element().min(limit);
            // `!(near <= far)` : un NaN (rayon dans le plan d'une boîte plate) reste accepté.
            if near > far {
                continue;
            }
            if n.count == 0 {
                if top + 2 > stack.len() {
                    continue;
                }
                // L'enfant le plus proche en dernier : il est visité d'abord.
                let (l, r) = (i + 1, n.at);
                let gap = |k: u32| {
                    let n = &self.nodes[k as usize];
                    ((n.lo + n.hi) * 0.5 - from).dot(dir)
                };
                let (first, second) = if gap(l) <= gap(r) { (l, r) } else { (r, l) };
                stack[top] = second;
                stack[top + 1] = first;
                top += 2;
                continue;
            }
            for k in n.at..n.at + n.count {
                let [a, b, c] = self.corners[k as usize];
                let (e1, e2) = (b - a, c - a);
                let p = dir.cross(e2);
                let det = e1.dot(p);
                if det.abs() < 1e-20 {
                    continue;
                }
                let s = from - a;
                let u = s.dot(p) / det;
                let q = s.cross(e1);
                let v = dir.dot(q) / det;
                let t = e2.dot(q) / det;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-7 && t < limit {
                    limit = t;
                    best = Some(Hit {
                        t,
                        face: self.order[k as usize],
                        uv: [u, v],
                    });
                    if any {
                        return best;
                    }
                }
            }
        }
        best
    }
}

fn build(nodes: &mut Vec<Node>, order: &mut [u32], start: u32, all: &[[Vec3; 3]], mid: &[Vec3]) {
    let inf = Vec3::splat(f32::INFINITY);
    let (mut lo, mut hi, mut clo, mut chi) = (inf, -inf, inf, -inf);
    for &f in order.iter() {
        for p in all[f as usize] {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        clo = clo.min(mid[f as usize]);
        chi = chi.max(mid[f as usize]);
    }
    let me = nodes.len();
    nodes.push(Node {
        lo,
        hi,
        at: start,
        count: order.len() as u32,
    });
    if order.len() <= 4 {
        return;
    }
    let axis = (chi - clo).max_position();
    let half = order.len() / 2;
    order.select_nth_unstable_by(half, |a, b| {
        mid[*a as usize][axis].total_cmp(&mid[*b as usize][axis])
    });
    let (left, right) = order.split_at_mut(half);
    build(nodes, left, start, all, mid);
    nodes[me].at = nodes.len() as u32;
    nodes[me].count = 0;
    build(nodes, right, start + half as u32, all, mid);
}

/// Profondeur (z de l'appareil) de la surface en chaque pixel, `INFINITY` à côté.
#[must_use]
pub fn depth_map(bvh: &Bvh, camera: &Camera) -> Vec<f32> {
    let [w, h] = camera.size.map(|v| v as usize);
    let eye = camera.center();
    let axis = camera.rot.row(2);
    (0..w * h)
        .into_par_iter()
        .with_min_len(256)
        .map(|i| {
            let px = DVec2::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
            let dir = camera.ray(px);
            bvh.cast(eye.as_vec3(), dir.as_vec3(), f32::INFINITY)
                .map_or(f32::INFINITY, |hit| hit.t * dir.dot(axis) as f32)
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Pavé posé sur la table, tourné de `yaw`.
    pub(crate) fn block(size: Vec3, yaw: f32) -> Surface {
        let (s, c) = yaw.sin_cos();
        let points = (0..8)
            .map(|i| {
                let p = Vec3::new(
                    ((i & 1) as f32 - 0.5) * size.x,
                    ((i >> 1 & 1) as f32 - 0.5) * size.y,
                    (i >> 2) as f32 * size.z,
                );
                Vec3::new(c * p.x - s * p.y, s * p.x + c * p.y, p.z)
            })
            .collect();
        let faces = [
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ];
        Surface {
            points,
            faces: faces.to_vec(),
        }
    }

    #[test]
    fn a_block_is_measured_whatever_its_direction() {
        for yaw in [0.0, 0.4, 1.3, 2.9] {
            let s = block(Vec3::new(0.3, 0.1, 0.2), yaw);
            assert!((s.volume() - 0.006).abs() < 1e-8, "{}", s.volume());
            assert!((s.area() - 0.22).abs() < 1e-6);
            let z = s.size().unwrap();
            for (got, want) in [(z.length, 0.3), (z.width, 0.1), (z.height, 0.2)] {
                assert!((got - want).abs() < 1e-6, "{z:?}");
            }
        }
    }

    #[test]
    fn rays_hit_the_near_face() {
        let s = block(Vec3::new(1.0, 1.0, 1.0), 0.0);
        let b = Bvh::new(&s);
        let h = b.cast(Vec3::new(-3.0, 0.1, 0.5), Vec3::X, 10.0).unwrap();
        assert!((h.t - 2.5).abs() < 1e-5);
        assert!(!b.blocked(Vec3::new(-3.0, 2.0, 0.5), Vec3::X, 10.0));
        assert_eq!(
            b.crossings(Vec3::new(0.01, 0.02, 0.5), Vec3::new(0.3, 0.2, 0.9)),
            1
        );
    }

    #[test]
    fn the_camera_projects_and_comes_back() {
        let mut c = Camera::look_at(
            DVec3::new(1.0, -2.0, 1.5),
            DVec3::new(0.1, 0.0, 0.2),
            900.0,
            [1200, 900],
        );
        c.k = [-0.08, 0.02];
        let p = DVec3::new(0.3, 0.2, 0.1);
        let px = c.project(p).unwrap();
        let back = c.center() + c.ray(px) * (p - c.center()).length();
        assert!((back - p).length() < 1e-6, "{back}");
        // Ce qui est plus haut dans le monde est plus haut dans l'image.
        assert!(c.project(p + DVec3::Z * 0.1).unwrap().y < px.y);
    }
}
