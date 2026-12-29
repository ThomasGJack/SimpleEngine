//! Polyèdres convexes : découpe par un plan, volume, triangles.
//!
//! Le serveur et chaque client recalculent les mêmes morceaux à partir de quelques nombres :
//! seules les quatre opérations et la racine carrée sont utilisées, dont le résultat est
//! identique sur toutes les machines (pas de sinus ni de puissance).

use glam::{Quat, Vec3};
use se_physics::ColliderShape3d;

/// Étiquette des faces extérieures : `OUTER + numéro de la face d'origine`. En dessous, c'est
/// le numéro du morceau voisin.
pub const OUTER: u32 = 1 << 24;

/// Face plane d'un polyèdre, sommets dans le sens direct vus de l'extérieur.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    /// Sommets.
    pub points: Vec<Vec3>,
    /// Voisin ou face extérieure (voir [`OUTER`]).
    pub tag: u32,
}

impl Face {
    /// Normale sortante, de longueur double de l'aire.
    #[must_use]
    pub fn normal(&self) -> Vec3 {
        let Some(&a) = self.points.first() else {
            return Vec3::ZERO;
        };
        self.points
            .windows(2)
            .map(|w| (w[0] - a).cross(w[1] - a))
            .sum()
    }
}

/// Polyèdre convexe fermé.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Convex {
    /// Faces.
    pub faces: Vec<Face>,
}

impl Convex {
    /// Boîte centrée. Faces : −X, +X, −Y, +Y, −Z, +Z.
    #[must_use]
    pub fn cuboid(h: Vec3) -> Self {
        let mut faces = Vec::with_capacity(6);
        for axis in 0..3 {
            for side in [-1.0_f32, 1.0] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let mut points: Vec<Vec3> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                    .into_iter()
                    .map(|(a, b): (f32, f32)| {
                        let mut p = Vec3::ZERO;
                        p[axis] = side * h[axis];
                        p[u] = a * h[u];
                        p[v] = b * h[v];
                        p
                    })
                    .collect();
                if side < 0.0 {
                    points.reverse();
                }
                faces.push(Face {
                    points,
                    tag: OUTER + faces.len() as u32,
                });
            }
        }
        Self { faces }
    }

    /// Boule ou capsule verticale : cube quadrillé projeté sur la sphère, puis étiré.
    fn rounded(radius: f32, half_height: f32) -> Self {
        const CELLS: i32 = 4;
        let mut faces = Vec::new();
        let corner = |axis: usize, side: f32, i: i32, j: i32| {
            let mut p = Vec3::ZERO;
            p[axis] = side;
            p[(axis + 1) % 3] = 2.0 * i as f32 / CELLS as f32 - 1.0;
            p[(axis + 2) % 3] = 2.0 * j as f32 / CELLS as f32 - 1.0;
            let p = sphere_point(p) * radius;
            // Un quadrillage pair a des sommets sur l'équateur : ils font la partie droite.
            (p, p.y)
        };
        let lift = |p: Vec3, up: bool| p + Vec3::Y * if up { half_height } else { -half_height };
        let mut push = |points: Vec<Vec3>| {
            // Les quads courbes ne sont pas plans : deux triangles.
            for k in 1..points.len() - 1 {
                let tri = vec![points[0], points[k], points[k + 1]];
                let face = Face {
                    points: tri,
                    tag: OUTER + faces.len() as u32,
                };
                if face.normal().length_squared() > 0.0 {
                    faces.push(face);
                }
            }
        };
        for axis in 0..3 {
            for side in [-1.0_f32, 1.0] {
                for i in 0..CELLS {
                    for j in 0..CELLS {
                        let mut quad = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                        if side < 0.0 {
                            quad.reverse();
                        }
                        let ring = quad.map(|(a, b)| corner(axis, side, a, b));
                        let up = ring.iter().map(|r| r.1).sum::<f32>() > 0.0;
                        push(ring.iter().map(|r| lift(r.0, up)).collect());
                        // Côté du cylindre sous une arête posée sur l'équateur.
                        if half_height > 0.0 && up {
                            for k in 0..4 {
                                let (a, b) = (ring[k], ring[(k + 1) % 4]);
                                if a.1.abs() < 1e-6 * radius && b.1.abs() < 1e-6 * radius {
                                    push(vec![
                                        lift(a.0, true),
                                        lift(a.0, false),
                                        lift(b.0, false),
                                        lift(b.0, true),
                                    ]);
                                }
                            }
                        }
                    }
                }
            }
        }
        Self { faces }
    }

    /// Polyèdre d'une forme de collision déjà mise à l'échelle.
    #[must_use]
    pub fn of_shape(shape: &ColliderShape3d) -> Self {
        match shape {
            ColliderShape3d::Box { half_extents } => Self::cuboid(*half_extents),
            ColliderShape3d::Sphere { radius } => Self::rounded(*radius, 0.0),
            ColliderShape3d::Capsule {
                half_height,
                radius,
            } => Self::rounded(*radius, *half_height),
            ColliderShape3d::Cylinder { .. }
            | ColliderShape3d::Convex { .. }
            | ColliderShape3d::Compound { .. }
            | ColliderShape3d::Mesh { .. } => Self {
                faces: shape
                    .polyhedron(Vec3::ONE)
                    .map(|p| p.faces)
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(i, tri)| Face {
                        points: tri.to_vec(),
                        tag: OUTER + i as u32,
                    })
                    .collect(),
            },
        }
    }

    /// Solides convexes qui composent une forme : un seul, sauf pour une forme composée.
    #[must_use]
    pub fn parts_of(shape: &ColliderShape3d) -> Vec<Self> {
        let ColliderShape3d::Compound { parts } = shape else {
            return vec![Self::of_shape(shape)];
        };
        parts
            .iter()
            .map(|part| {
                let mut solid = Self::of_shape(&part.shape);
                let turn = part.quat();
                for p in solid.faces.iter_mut().flat_map(|f| &mut f.points) {
                    *p = part.offset + turn * *p;
                }
                solid
            })
            .collect()
    }

    /// Copie prête à être taillée : ses listes ont la place des sommets et des faces à venir, au
    /// lieu de redemander de la mémoire à chaque coupe.
    pub(crate) fn to_carve(&self) -> Self {
        let mut faces = Vec::with_capacity(self.faces.len() + CARVED);
        faces.extend(self.faces.iter().map(|f| {
            let mut points = Vec::with_capacity(f.points.len() + CARVED);
            points.extend_from_slice(&f.points);
            Face { points, tag: f.tag }
        }));
        Self { faces }
    }

    /// Garde la partie où `normal · p ≤ offset`. La coupe reçoit l'étiquette `tag`. Renvoie
    /// `false` si le plan ne touche pas le polyèdre, laissé tel quel.
    pub fn clip(&mut self, normal: Vec3, offset: f32, tag: u32) -> bool {
        self.clip_with(normal, offset, tag, &mut Scratch::default())
    }

    /// Comme [`Convex::clip`], avec les tampons des coupes précédentes.
    pub(crate) fn clip_with(
        &mut self,
        normal: Vec3,
        offset: f32,
        tag: u32,
        scratch: &mut Scratch,
    ) -> bool {
        let height = |p: Vec3| normal.dot(p) - offset;
        let inside = |f: &Face| f.points.iter().all(|p| height(*p) < 0.0);
        // Le cas le plus courant d'une découpe : rien à refaire, rien à allouer.
        let Some(first) = self.faces.iter().position(|f| !inside(f)) else {
            return false;
        };
        let Scratch {
            rim,
            points,
            sorted,
            spare,
        } = scratch;
        rim.clear();
        spare.truncate(SPARE);
        let mut at = 0;
        self.faces.retain_mut(|face| {
            at += 1;
            // Les faces d'avant viennent d'être vérifiées.
            if at <= first || (at > first + 1 && inside(face)) {
                return true;
            }
            points.clear();
            if let Some(&start) = face.points.first() {
                let (mut a, mut da) = (start, height(start));
                for i in 1..=face.points.len() {
                    let b = face.points.get(i).copied().unwrap_or(start);
                    let db = height(b);
                    if da <= 0.0 {
                        points.push(a);
                    }
                    if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                        let p = a + (b - a) * (da / (da - db));
                        points.push(p);
                        rim.push(p);
                    } else if da == 0.0 {
                        rim.push(a);
                    }
                    (a, da) = (b, db);
                }
            }
            if points.len() >= 3 {
                face.points.clear();
                face.points.extend_from_slice(points);
                return true;
            }
            spare.push(std::mem::take(&mut face.points));
            false
        });
        let mut points = spare.pop().unwrap_or_default();
        if ordered_rim(rim, normal, sorted, &mut points) {
            self.faces.push(Face { points, tag });
        } else {
            spare.push(points);
        }
        true
    }

    /// Volume et centre de masse.
    #[must_use]
    pub fn volume(&self) -> (f32, Vec3) {
        let Some(apex) = self.faces.first().and_then(|f| f.points.first()).copied() else {
            return (0.0, Vec3::ZERO);
        };
        let (mut volume, mut moment) = (0.0, Vec3::ZERO);
        for t in self.triangles() {
            let (a, b, c) = (t[0] - apex, t[1] - apex, t[2] - apex);
            let v = a.dot(b.cross(c)) / 6.0;
            volume += v;
            moment += (a + b + c) * (0.25 * v);
        }
        if volume <= 0.0 {
            (0.0, apex)
        } else {
            (volume, apex + moment / volume)
        }
    }

    /// Triangles des faces, en éventail.
    pub fn triangles(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        self.faces.iter().flat_map(|f| {
            (1..f.points.len().saturating_sub(1))
                .map(|i| [f.points[0], f.points[i], f.points[i + 1]])
        })
    }

    /// Sommets distincts.
    #[must_use]
    pub fn points(&self) -> Vec<Vec3> {
        self.welded(|_| {})
    }

    /// Sommets distincts ; `seen` reçoit le numéro de chaque sommet des faces, dans l'ordre.
    fn welded(&self, mut seen: impl FnMut(u32)) -> Vec<Vec3> {
        let (lo, hi) = self.bounds();
        let same = (1e-5 * (hi - lo).length()).max(1e-7);
        let mut out: Vec<Vec3> = Vec::with_capacity(16);
        for p in self.faces.iter().flat_map(|f| &f.points) {
            let known = out
                .iter()
                .position(|q| q.distance_squared(*p) <= same * same);
            let index = known.unwrap_or_else(|| {
                out.push(*p);
                out.len() - 1
            });
            seen(index as u32);
        }
        out
    }

    /// Sommets distincts et triangles qui ferment exactement le polyèdre. `None` si l'arrondi a
    /// laissé un trou ou un pli : il faut alors chercher l'enveloppe de ses sommets.
    #[must_use]
    pub fn closed_mesh(&self) -> Option<(Vec<Vec3>, Vec<[u32; 3]>)> {
        let mut corners = Vec::with_capacity(64);
        let points = self.welded(|i| corners.push(i));
        let mut triangles = Vec::with_capacity(2 * points.len());
        let mut ring: Vec<u32> = Vec::with_capacity(16);
        let mut rest = corners.as_slice();
        for face in &self.faces {
            let (own, after) = rest.split_at_checked(face.points.len())?;
            rest = after;
            // Une arête plus courte que l'écart entre deux sommets distincts disparaît.
            ring.clear();
            for &i in own {
                if ring.last() != Some(&i) {
                    ring.push(i);
                }
            }
            if ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            for k in 1..ring.len().saturating_sub(1) {
                triangles.push([ring[0], ring[k], ring[k + 1]]);
            }
        }
        // Un triangle sans surface n'a pas de sens : sommets alignés.
        let flat = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| points[i as usize].as_dvec3());
            let (ab, ac) = (b - a, c - a);
            ab.cross(ac).length_squared() <= 1e-10 * ab.length_squared() * ac.length_squared()
        };
        if triangles.iter().any(flat) {
            return None;
        }
        // Fermé : chaque arête est parcourue une fois dans chaque sens.
        let edges = || {
            triangles
                .iter()
                .flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])])
        };
        let paired = if points.len() <= 64 {
            // `after[a]` : les sommets où mène une arête partie de `a`, un bit chacun.
            let mut after = [0u64; 64];
            let once = edges().all(|(a, b)| {
                let (row, bit) = (&mut after[a as usize], 1 << b);
                let new = a != b && *row & bit == 0;
                *row |= bit;
                new
            });
            once && edges().all(|(a, b)| after[b as usize] >> a & 1 == 1)
        } else {
            let mut sorted: Vec<(u32, u32)> = edges().collect();
            sorted.sort_unstable();
            sorted.windows(2).all(|w| w[0] != w[1])
                && sorted
                    .iter()
                    .all(|&(a, b)| a != b && sorted.binary_search(&(b, a)).is_ok())
        };
        let ball = points.len() + triangles.len() == 3 * triangles.len() / 2 + 2;
        (paired && ball).then_some((points, triangles))
    }

    /// Boîte englobante.
    #[must_use]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.faces
            .iter()
            .flat_map(|f| &f.points)
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |b, p| {
                (b.0.min(*p), b.1.max(*p))
            })
    }

    /// Distance maximale d'un sommet à `center`.
    #[must_use]
    pub fn radius_from(&self, center: Vec3) -> f32 {
        self.faces
            .iter()
            .flat_map(|f| &f.points)
            .map(|p| p.distance_squared(center))
            .fold(0.0, f32::max)
            .sqrt()
    }

    /// Le même polyèdre, déplacé de `-center`.
    pub fn recenter(&mut self, center: Vec3) {
        for p in self.faces.iter_mut().flat_map(|f| &mut f.points) {
            *p -= center;
        }
    }

    /// Faces placées dans le monde (flottaison).
    #[must_use]
    pub fn placed(&self, at: Vec3, rotation: Quat) -> Vec<Vec<Vec3>> {
        self.faces
            .iter()
            .map(|f| f.points.iter().map(|p| at + rotation * *p).collect())
            .collect()
    }

    /// Parois d'un objet creux : un morceau convexe par face, épais de `thickness`. Leur
    /// union est exactement la matière entre l'extérieur et le vide intérieur.
    #[must_use]
    pub fn walls(&self, thickness: f32) -> Vec<Self> {
        let (_, center) = self.volume();
        // Un seul rapport pour toutes les faces : les parois se rejoignent sans trou.
        let inner = self
            .faces
            .iter()
            .map(|f| (f.points[0] - center).dot(f.normal().normalize_or_zero()))
            .fold(f32::MAX, f32::min);
        let planar = self.faces.len() == 6;
        let shrink = |p: Vec3| {
            if planar {
                // Boîte : même épaisseur partout.
                let d = p - center;
                let (_, hi) = self.bounds();
                let h = hi - center;
                center + d - Vec3::splat(thickness.min(0.95 * h.min_element())) * d.signum()
            } else {
                center + (p - center) * (1.0 - (thickness / inner).min(0.95))
            }
        };
        self.faces
            .iter()
            .map(|f| {
                let inside: Vec<Vec3> = f.points.iter().map(|p| shrink(*p)).collect();
                let n = f.points.len();
                let mut faces = vec![
                    f.clone(),
                    Face {
                        points: inside.iter().rev().copied().collect(),
                        tag: OUTER | INNER_SIDE,
                    },
                ];
                for i in 0..n {
                    let j = (i + 1) % n;
                    faces.push(Face {
                        points: vec![f.points[j], f.points[i], inside[i], inside[j]],
                        tag: OUTER | SEAM,
                    });
                }
                Self { faces }
            })
            .collect()
    }
}

/// Face tournée vers le vide d'un objet creux.
pub const INNER_SIDE: u32 = 1 << 23;
/// Jonction entre deux parois d'un objet creux.
pub const SEAM: u32 = 1 << 22;

/// Point du cube [-1, 1]³ envoyé sur la boule de rayon 1, réparti régulièrement (sans
/// trigonométrie).
#[must_use]
pub fn sphere_point(p: Vec3) -> Vec3 {
    let q = p * p;
    Vec3::new(
        p.x * (1.0 - q.y / 2.0 - q.z / 2.0 + q.y * q.z / 3.0)
            .max(0.0)
            .sqrt(),
        p.y * (1.0 - q.z / 2.0 - q.x / 2.0 + q.z * q.x / 3.0)
            .max(0.0)
            .sqrt(),
        p.z * (1.0 - q.x / 2.0 - q.y / 2.0 + q.x * q.y / 3.0)
            .max(0.0)
            .sqrt(),
    )
}

/// Place gardée dans un morceau que l'on taille : il gagne rarement plus de faces, et ses faces
/// plus de sommets.
const CARVED: usize = 6;

/// Listes de sommets gardées pour les faces suivantes, au plus.
const SPARE: usize = 16;

/// Tampons gardés d'une coupe à l'autre : une découpe en fait des centaines.
#[derive(Default)]
pub(crate) struct Scratch {
    rim: Vec<Vec3>,
    points: Vec<Vec3>,
    sorted: Vec<(f32, Vec3)>,
    /// Listes de sommets des faces disparues, pour les suivantes.
    spare: Vec<Vec<Vec3>>,
}

/// Contour de la coupe dans `out`, dans le sens direct autour de `normal`, sans points confondus.
/// `false` s'il ne fait pas une face.
fn ordered_rim(
    rim: &[Vec3],
    normal: Vec3,
    sorted: &mut Vec<(f32, Vec3)>,
    out: &mut Vec<Vec3>,
) -> bool {
    out.clear();
    if rim.len() < 3 {
        return false;
    }
    let center = rim.iter().sum::<Vec3>() / rim.len() as f32;
    let size = rim
        .iter()
        .map(|p| p.distance_squared(center))
        .fold(0.0, f32::max)
        .sqrt();
    if size <= 0.0 {
        return false;
    }
    let u = normal.any_orthogonal_vector().normalize_or_zero();
    let v = normal.normalize_or_zero().cross(u);
    // Pseudo-angle : croît avec l'angle, sans arc tangente.
    let angle = |p: Vec3| {
        let (x, y) = ((p - center).dot(u), (p - center).dot(v));
        let s = x.abs() + y.abs();
        let r = if s > 0.0 { x / s } else { 0.0 };
        if y >= 0.0 { 1.0 - r } else { 3.0 + r }
    };
    sorted.clear();
    sorted.extend(rim.iter().map(|p| (angle(*p), *p)));
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let same = 1e-4 * size;
    out.reserve(sorted.len().max(CARVED));
    for &(_, p) in &*sorted {
        if out.iter().all(|q| q.distance_squared(p) > same * same) {
            out.push(p);
        }
    }
    out.len() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_box_keeps_its_volume() {
        let whole = Convex::cuboid(Vec3::new(1.0, 2.0, 0.5));
        assert!((whole.volume().0 - 8.0).abs() < 1e-5);
        let n = Vec3::new(0.3, 0.8, -0.2).normalize();
        let (mut low, mut high) = (whole.clone(), whole.clone());
        low.clip(n, 0.4, 7);
        high.clip(-n, -0.4, 7);
        assert!((low.volume().0 + high.volume().0 - 8.0).abs() < 1e-4);
        assert!(low.faces.iter().any(|f| f.tag == 7));
        // Chaque face regarde dehors.
        let (_, c) = low.volume();
        assert!(
            low.faces
                .iter()
                .all(|f| f.normal().dot(f.points[0] - c) > 0.0)
        );
    }

    #[test]
    fn round_shapes_are_closed() {
        for (shape, exact) in [
            (ColliderShape3d::Sphere { radius: 1.0 }, 4.18879),
            (
                ColliderShape3d::Capsule {
                    half_height: 1.0,
                    radius: 0.5,
                },
                std::f32::consts::PI * (1.0 / 6.0 + 0.5),
            ),
        ] {
            let c = Convex::of_shape(&shape);
            let area: Vec3 = c.faces.iter().map(Face::normal).sum();
            assert!(area.length() < 1e-4, "{shape:?} ouverte : {area}");
            let v = c.volume().0;
            assert!(
                v < exact && v > 0.88 * exact,
                "{shape:?} : {v} contre {exact}"
            );
        }
    }

    #[test]
    fn walls_of_a_crate_weigh_the_right_volume() {
        let walls = Convex::cuboid(Vec3::splat(0.5)).walls(0.05);
        let total: f32 = walls.iter().map(|w| w.volume().0).sum();
        assert_eq!(walls.len(), 6);
        assert!((total - (1.0 - 0.9_f32.powi(3))).abs() < 1e-5, "{total}");
    }
}
