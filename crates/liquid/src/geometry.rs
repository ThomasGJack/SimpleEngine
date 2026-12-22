//! Partie d'un solide convexe sous un plan horizontal : volume et centre, sans approximation
//! pour une boîte et une sphère. Les autres formes (cylindre, enveloppe convexe, morceaux) sont
//! coupées triangle par triangle.

use glam::{Quat, Vec3};
use se_physics::{ColliderShape3d, Polyhedron};

/// Méridiens et parallèles du maillage d'une capsule.
const AROUND: usize = 24;
const CAP_RINGS: usize = 6;

/// Volume immergé.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cut {
    /// Volume (m³).
    pub volume: f32,
    /// Centre de ce volume, mesuré depuis le centre du solide, axes du monde : loin du centre
    /// du monde, le bras de levier reste exact (phase 113).
    pub center: Vec3,
}

impl Cut {
    /// Tranche entre deux plans : ce qui est sous le plan haut moins ce qui est sous le bas.
    #[must_use]
    pub fn minus(self, lower: Self) -> Self {
        let volume = (self.volume - lower.volume).max(0.0);
        if volume <= f32::EPSILON * self.volume {
            return Self {
                volume: 0.0,
                center: self.center,
            };
        }
        Self {
            volume,
            center: (self.center * self.volume - lower.center * lower.volume) / volume,
        }
    }
}

/// Solide posé dans le monde.
#[derive(Debug, Clone, PartialEq)]
pub struct Solid {
    /// Volume total (m³).
    pub volume: f32,
    /// Moments d'inertie principaux pour une masse de 1 kg (repère du solide).
    pub unit_inertia: Vec3,
    /// Centre (monde).
    pub center: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Demi-tailles de la boîte englobante, dans le repère du solide.
    pub half: Vec3,
    /// `false` pour une boîte : ses arêtes décrochent l'écoulement.
    pub round: bool,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Sphere(f32),
    /// Faces convexes orientées vers l'extérieur, mesurées depuis le centre du solide, et rapport volume exact / volume du maillage.
    Faces(Vec<Vec<Vec3>>, f32),
}

impl Solid {
    /// Solide d'une forme de collision, mise à l'échelle comme dans la physique. `None` pour une
    /// forme sans formule directe : voir [`Solid::from_polyhedron`].
    #[must_use]
    pub fn new(shape: &ColliderShape3d, center: Vec3, rotation: Quat, scale: Vec3) -> Option<Self> {
        let scale = scale.abs();
        Some(match *shape {
            ColliderShape3d::Box { half_extents } => {
                let h = half_extents * scale;
                let squares = h * h;
                Self {
                    volume: 8.0 * h.x * h.y * h.z,
                    unit_inertia: Vec3::new(
                        squares.y + squares.z,
                        squares.x + squares.z,
                        squares.x + squares.y,
                    ) / 3.0,
                    center,
                    rotation,
                    half: h,
                    round: false,
                    kind: Kind::Faces(turned(box_faces(h), Vec3::ZERO, rotation), 1.0),
                }
            }
            ColliderShape3d::Sphere { radius } => {
                let r = radius * scale.max_element();
                Self {
                    volume: 4.0 / 3.0 * std::f32::consts::PI * r.powi(3),
                    unit_inertia: Vec3::splat(0.4 * r * r),
                    center,
                    rotation,
                    half: Vec3::splat(r),
                    round: true,
                    kind: Kind::Sphere(r),
                }
            }
            ColliderShape3d::Capsule {
                half_height,
                radius,
            } => {
                let (h, r) = (half_height * scale.y, radius * scale.x.max(scale.z));
                let faces = turned(capsule_faces(h, r), Vec3::ZERO, rotation);
                let volume = std::f32::consts::PI * r * r * (2.0 * h + 4.0 / 3.0 * r);
                let meshed = below(&faces, f32::MAX).volume;
                // Inertie d'une capsule, à quelques pour cent près celle de l'ellipsoïde englobant.
                let half = Vec3::new(r, h + r, r);
                let s = half * half;
                Self {
                    volume,
                    unit_inertia: Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y) / 5.0,
                    center,
                    rotation,
                    half,
                    round: true,
                    kind: Kind::Faces(faces, volume / meshed.max(f32::MIN_POSITIVE)),
                }
            }
            ColliderShape3d::Cylinder { .. }
            | ColliderShape3d::Convex { .. }
            | ColliderShape3d::Mesh { .. }
            | ColliderShape3d::Compound { .. } => return None,
        })
    }

    /// Solide fermé quelconque, dont l'entité est en `origin`.
    #[must_use]
    pub fn from_polyhedron(
        body: &Polyhedron,
        origin: Vec3,
        rotation: Quat,
        round: bool,
    ) -> Option<Self> {
        let half = body
            .faces
            .iter()
            .flatten()
            .fold(Vec3::ZERO, |h, p| h.max((*p - body.center).abs()));
        let faces: Vec<Vec<Vec3>> = body.faces.iter().map(|f| f.to_vec()).collect();
        let faces = turned(faces, body.center, rotation);
        let meshed = below(&faces, f32::MAX).volume;
        (meshed > 0.0).then(|| Self {
            volume: body.volume,
            unit_inertia: body.unit_inertia,
            center: origin + rotation * body.center,
            rotation,
            half,
            round,
            kind: Kind::Faces(faces, body.volume / meshed),
        })
    }

    /// Polyèdre convexe quelconque : `faces` déjà tournées, mesurées depuis `center` ; `half` et
    /// `unit_inertia` dans son repère.
    #[must_use]
    pub fn convex(
        faces: Vec<Vec<Vec3>>,
        center: Vec3,
        rotation: Quat,
        half: Vec3,
        volume: f32,
    ) -> Self {
        let s = half * half;
        Self {
            volume,
            unit_inertia: Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y) / 5.0,
            center,
            rotation,
            half,
            round: false,
            kind: Kind::Faces(faces, 1.0),
        }
    }

    /// Partie sous l'altitude `level` (monde).
    #[must_use]
    pub fn below(&self, level: f32) -> Cut {
        let level = level - self.center.y;
        match &self.kind {
            Kind::Sphere(r) => {
                // Calotte de hauteur h.
                let h = (level + r).clamp(0.0, 2.0 * r);
                let volume = std::f32::consts::PI * h * h * (3.0 * r - h) / 3.0;
                let offset = if h > 0.0 {
                    // Distance du centre de la sphère au centre de la calotte.
                    0.75 * (2.0 * r - h).powi(2) / (3.0 * r - h)
                } else {
                    *r
                };
                Cut {
                    volume,
                    center: Vec3::NEG_Y * offset,
                }
            }
            Kind::Faces(faces, correction) => {
                let mut cut = below(faces, level);
                cut.volume *= correction;
                cut
            }
        }
    }

    /// Demi-tailles, le long des axes du monde, de sa boîte englobante tournée.
    #[must_use]
    pub fn reach(&self) -> Vec3 {
        let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| (self.rotation * a).abs());
        axes[0] * self.half.x + axes[1] * self.half.y + axes[2] * self.half.z
    }

    /// Demi-hauteur verticale dans l'orientation actuelle.
    #[must_use]
    pub fn vertical_half_extent(&self) -> f32 {
        match &self.kind {
            Kind::Sphere(r) => *r,
            Kind::Faces(faces, _) => faces
                .iter()
                .flatten()
                .map(|p| p.y.abs())
                .fold(0.0, f32::max),
        }
    }

    /// Surface vue dans la direction `dir` (monde, normée).
    #[must_use]
    pub fn projected_area(&self, dir: Vec3) -> f32 {
        let d = (self.rotation.inverse() * dir).abs();
        let h = self.half;
        let sides = Vec3::new(h.y * h.z, h.x * h.z, h.x * h.y);
        if self.round {
            // Ellipsoïde englobant.
            std::f32::consts::PI * (sides * d).length()
        } else {
            4.0 * sides.dot(d)
        }
    }
}

/// Faces tournées, mesurées depuis `center`.
fn turned(faces: Vec<Vec<Vec3>>, center: Vec3, rotation: Quat) -> Vec<Vec<Vec3>> {
    let mut faces = faces;
    for p in faces.iter_mut().flatten() {
        *p = rotation * (*p - center);
    }
    faces
}

fn box_faces(h: Vec3) -> Vec<Vec<Vec3>> {
    let mut faces = Vec::with_capacity(6);
    for axis in 0..3 {
        for side in [-1.0_f32, 1.0] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut face: Vec<Vec3> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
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
                face.reverse();
            }
            faces.push(face);
        }
    }
    faces
}

fn capsule_faces(half_height: f32, radius: f32) -> Vec<Vec<Vec3>> {
    use std::f32::consts::{FRAC_PI_2, TAU};
    // Anneaux du pôle bas au pôle haut : (hauteur, rayon).
    let mut rings = Vec::new();
    for i in 0..=CAP_RINGS {
        let a = FRAC_PI_2 * (1.0 - i as f32 / CAP_RINGS as f32);
        rings.push((-half_height - radius * a.sin(), radius * a.cos()));
    }
    for i in 0..=CAP_RINGS {
        let a = FRAC_PI_2 * i as f32 / CAP_RINGS as f32;
        rings.push((half_height + radius * a.sin(), radius * a.cos()));
    }
    let point = |(y, r): (f32, f32), k: usize| {
        let a = TAU * (k % AROUND) as f32 / AROUND as f32;
        Vec3::new(r * a.cos(), y, r * a.sin())
    };
    let mut faces = Vec::new();
    for pair in rings.windows(2) {
        for k in 0..AROUND {
            faces.push(vec![
                point(pair[0], k),
                point(pair[1], k),
                point(pair[1], k + 1),
                point(pair[0], k + 1),
            ]);
        }
    }
    faces
}

/// Volume sous `level` d'un solide fermé, fait de faces convexes.
///
/// Chaque face est coupée par le plan, puis reliée à un point du plan : la face créée par la
/// coupe contient ce point, son volume est nul, et il n'y a pas à la construire.
fn below(faces: &[Vec<Vec3>], level: f32) -> Cut {
    let Some(first) = faces.iter().flatten().next() else {
        return Cut::default();
    };
    let top = faces.iter().flatten().map(|p| p.y).fold(f32::MIN, f32::max);
    let apex = Vec3::new(first.x, level.min(top), first.z);
    let mut volume = 0.0;
    let mut moment = Vec3::ZERO;
    let mut kept: Vec<Vec3> = Vec::with_capacity(8);
    for face in faces {
        kept.clear();
        for (i, &a) in face.iter().enumerate() {
            let b = face[(i + 1) % face.len()];
            let (da, db) = (a.y - level, b.y - level);
            if da <= 0.0 {
                kept.push(a);
            }
            if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                kept.push(a + (b - a) * (da / (da - db)));
            }
        }
        for i in 1..kept.len().saturating_sub(1) {
            let (a, b, c) = (kept[0] - apex, kept[i] - apex, kept[i + 1] - apex);
            let v = a.dot(b.cross(c)) / 6.0;
            volume += v;
            moment += (a + b + c) / 4.0 * v;
        }
    }
    if volume <= 0.0 {
        return Cut {
            volume: 0.0,
            center: apex,
        };
    }
    Cut {
        volume,
        center: apex + moment / volume,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(rotation: Quat) -> Solid {
        let shape = ColliderShape3d::Box {
            half_extents: Vec3::splat(0.5),
        };
        Solid::new(&shape, Vec3::new(3.0, 1.0, -2.0), rotation, Vec3::ONE).unwrap()
    }

    #[test]
    fn a_box_is_cut_exactly() {
        let cut = cube(Quat::IDENTITY).below(1.2);
        assert!((cut.volume - 0.7).abs() < 1e-5);
        assert!((cut.center - Vec3::new(0.0, -0.15, 0.0)).length() < 1e-5);
        // Coupée en son centre, une boîte tournée garde la moitié de son volume.
        let tilted = cube(Quat::from_euler(glam::EulerRot::YXZ, 0.7, 0.4, 1.1));
        assert!((tilted.below(1.0).volume - 0.5).abs() < 1e-5);
        let whole = tilted.below(10.0);
        assert!((whole.volume - 1.0).abs() < 1e-5);
        assert!(whole.center.length() < 1e-5);
        assert_eq!(tilted.below(-5.0).volume, 0.0);
    }

    #[test]
    fn spheres_and_capsules_too() {
        let at = |shape| Solid::new(&shape, Vec3::ZERO, Quat::IDENTITY, Vec3::ONE).unwrap();
        let ball = at(ColliderShape3d::Sphere { radius: 1.0 });
        assert!((ball.below(0.0).volume - ball.volume / 2.0).abs() < 1e-5);
        assert!((ball.below(0.0).center.y + 0.375).abs() < 1e-5);
        assert!((ball.below(5.0).center.y).abs() < 1e-5);
        let capsule = at(ColliderShape3d::Capsule {
            half_height: 0.5,
            radius: 0.3,
        });
        assert!((capsule.below(9.0).volume / capsule.volume - 1.0).abs() < 1e-5);
        assert!((capsule.below(0.0).volume / capsule.volume - 0.5).abs() < 1e-4);
    }

    /// Une boîte décrite par ses coins, ou coupée en deux morceaux, flotte comme une boîte.
    #[test]
    fn other_shapes_match_the_exact_box() {
        let tilt = Quat::from_euler(glam::EulerRot::YXZ, 0.7, 0.4, 1.1);
        let at = Vec3::new(3.0, 1.0, -2.0);
        let exact = cube(tilt);
        let corners = (0..8)
            .map(|i| {
                Vec3::new(
                    (i & 1) as f32 - 0.5,
                    (i >> 1 & 1) as f32 - 0.5,
                    (i >> 2) as f32 - 0.5,
                )
            })
            .collect();
        let half = |x: f32| se_physics::ShapePart3d {
            shape: ColliderShape3d::Box {
                half_extents: Vec3::new(0.25, 0.5, 0.5),
            },
            offset: Vec3::X * x,
            rotation: Vec3::ZERO,
        };
        for shape in [
            ColliderShape3d::Convex { points: corners },
            ColliderShape3d::Compound {
                parts: [half(-0.25), half(0.25)].into_iter().collect(),
            },
        ] {
            let body = shape.polyhedron(Vec3::ONE).unwrap();
            let solid = Solid::from_polyhedron(&body, at, tilt, false).unwrap();
            assert!((solid.unit_inertia - exact.unit_inertia).length() < 1e-3);
            for level in [0.6, 1.0, 1.3, 9.0] {
                let (a, b) = (solid.below(level), exact.below(level));
                assert!((a.volume - b.volume).abs() < 1e-4, "{level} : {a:?} {b:?}");
                assert!(
                    (a.center - b.center).length() < 1e-3,
                    "{level} : {a:?} {b:?}"
                );
            }
        }
        let cylinder = ColliderShape3d::Cylinder {
            half_height: 0.5,
            radius: 0.3,
        };
        let body = cylinder.polyhedron(Vec3::ONE).unwrap();
        let solid = Solid::from_polyhedron(&body, Vec3::ZERO, Quat::IDENTITY, true).unwrap();
        let expected = std::f32::consts::PI * 0.09 * 0.7;
        assert!((solid.below(0.2).volume / expected - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_slice_is_the_difference_of_two_cuts() {
        let c = cube(Quat::IDENTITY);
        let slice = c.below(1.25).minus(c.below(0.75));
        assert!((slice.volume - 0.5).abs() < 1e-5);
        assert!(slice.center.y.abs() < 1e-5);
    }
}
