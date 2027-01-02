//! Contacts entre deux boîtes (phase 117), le cas de loin le plus courant d'un jeu : caisses,
//! meubles, murs, gravats.
//!
//! `parry3d` cherche l'axe qui sépare deux boîtes en tournant chaque axe et chaque sommet
//! par un quaternion. Ici, tout se lit dans la matrice de rotation relative, et une face se
//! découpe dans le plan de l'autre. Même test que `parry3d` (15 axes, plus le coin), mêmes
//! points, mêmes numéros, même ordre : seule la durée change.
//!
//! Uniquement des additions, produits et racines par composante : même résultat au bit près
//! sur toutes les machines.

use glam::DVec3;
use rapier3d::parry::query::details::NormalConstraints;
use rapier3d::parry::query::{
    ClosestPoints, Contact, ContactManifold, ContactManifoldsWorkspace, DefaultQueryDispatcher,
    NonlinearRigidMotion, PersistentQueryDispatcher, QueryDispatcher, ShapeCastHit,
    ShapeCastOptions, ShapeDistance, ShapeIntersection, TrackedContact, Unsupported,
};
use rapier3d::parry::shape::{Cuboid, PackedFeatureId, Shape};
use rapier3d::prelude as rp;

/// En dessous de ce sinus, deux arêtes sont parallèles : leur produit vectoriel n'est que du
/// bruit, et les axes des faces suffisent à les séparer.
const PARALLEL: f64 = 1.0e-3;

/// Meilleur axe séparateur : distance le long de l'axe (négative : enfoncement) et direction,
/// de la première boîte vers la seconde, dans le repère de la première.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Axis {
    distance: f64,
    direction: DVec3,
}

/// Position relative de deux boîtes, prête pour tous les axes.
struct Gap {
    /// Demi-côtés.
    half: [DVec3; 2],
    /// Centre de la seconde dans le repère de la première, et l'inverse.
    center: [DVec3; 2],
    /// Axes de la seconde dans le repère de la première, et l'inverse.
    axes: [[DVec3; 3]; 2],
}

fn yzx(v: DVec3) -> DVec3 {
    glam::Vec3Swizzles::yzx(v)
}

fn zxy(v: DVec3) -> DVec3 {
    glam::Vec3Swizzles::zxy(v)
}

/// Produit scalaire, sommé toujours dans le même ordre (celui de `glam` dépend du processeur).
fn dot(a: DVec3, b: DVec3) -> f64 {
    let p = a * b;
    p.x + p.y + p.z
}

/// Produit vectoriel.
fn cross(a: DVec3, b: DVec3) -> DVec3 {
    yzx(a) * zxy(b) - zxy(a) * yzx(b)
}

/// `m` appliquée à `v`, colonne par colonne.
fn turn(m: &[DVec3; 3], v: DVec3) -> DVec3 {
    m[0] * v.x + m[1] * v.y + m[2] * v.z
}

/// 1 du signe de chaque composante.
fn signs(v: DVec3) -> DVec3 {
    DVec3::ONE.copysign(v)
}

fn lanes(v: rp::Vector) -> DVec3 {
    DVec3::new(v.x, v.y, v.z)
}

fn widen(v: DVec3) -> rp::Vector {
    rp::Vector::new(v.x, v.y, v.z)
}

impl Gap {
    fn new(pos12: &rp::Pose, one: &Cuboid, two: &Cuboid) -> Self {
        let columns =
            [rp::Vector::X, rp::Vector::Y, rp::Vector::Z].map(|axis| lanes(pos12.rotation * axis));
        let [x, y, z] = columns;
        let rows = [
            DVec3::new(x.x, y.x, z.x),
            DVec3::new(x.y, y.y, z.y),
            DVec3::new(x.z, y.z, z.z),
        ];
        let center = lanes(pos12.translation);
        Self {
            half: [lanes(one.half_extents), lanes(two.half_extents)],
            center: [center, -turn(&rows, center)],
            axes: [columns, rows],
        }
    }

    /// Meilleure face de la boîte `of` (0 ou 1), dans son propre repère. Écartées selon deux
    /// axes ou plus, les boîtes se font face par un coin : l'axe va de l'un à l'autre.
    fn face(&self, of: usize) -> Axis {
        let (own, other) = (self.half[of], self.half[1 - of]);
        let (center, axes) = (self.center[of], &self.axes[of]);
        let reach = axes[0].abs() * other.x + axes[1].abs() * other.y + axes[2].abs() * other.z;
        let sign = signs(center);
        let gaps = center.abs() - own - reach;
        let apart = gaps.cmpge(DVec3::ZERO);
        if apart.bitmask().count_ones() > 1 {
            let toward = DVec3::select(
                apart,
                sign * gaps.max(DVec3::splat(f64::from(f32::EPSILON))),
                DVec3::ZERO,
            );
            let direction = toward / dot(toward, toward).sqrt();
            // Projection de chaque boîte sur l'axe.
            let along = |half: DVec3, d: DVec3| {
                let p = half * d.abs();
                p.x + p.y + p.z
            };
            let seen = turn(&self.axes[1 - of], direction);
            return Axis {
                distance: dot(center, direction) - along(own, direction) - along(other, seen),
                direction,
            };
        }
        let mut best = 0;
        for i in 1..3 {
            if gaps[i] > gaps[best] {
                best = i;
            }
        }
        let mut direction = DVec3::ZERO;
        direction[best] = sign[best];
        Axis {
            distance: gaps[best],
            direction,
        }
    }

    /// Meilleur axe perpendiculaire à une arête de chaque boîte.
    fn edges(&self) -> Option<Axis> {
        let ([a, b], t) = (self.half, self.center[0]);
        let columns = &self.axes[0];
        let mut best: Option<Axis> = None;
        for j in 0..3 {
            // Les trois axes `e_i × c` à la fois, un par composante.
            let (c, k, l) = (columns[j], (j + 1) % 3, (j + 2) % 3);
            let (next, last) = (yzx(c), zxy(c));
            let norm = (next * next + last * last).map(f64::sqrt);
            let side = cross(c, t);
            let one = yzx(a) * last.abs() + zxy(a) * next.abs();
            let two = columns[l].abs() * b[k] + columns[k].abs() * b[l];
            let gaps = (side.abs() - one - two) / norm;
            for i in 0..3 {
                if norm[i] > PARALLEL && best.is_none_or(|b| gaps[i] > b.distance) {
                    let mut direction = DVec3::ZERO;
                    direction[(i + 1) % 3] = -last[i];
                    direction[(i + 2) % 3] = next[i];
                    let sign = 1.0_f64.copysign(side[i]);
                    best = Some(Axis {
                        distance: gaps[i],
                        direction: direction * (sign / norm[i]),
                    });
                }
            }
        }
        best
    }

    /// Axe du contact, ou `None` si les boîtes sont à plus de `reach` mètres.
    fn axis(&self, reach: f64) -> Option<Axis> {
        let one = self.face(0);
        if one.distance > reach {
            return None;
        }
        let two = self.face(1);
        if two.distance > reach {
            return None;
        }
        let edges = self.edges();
        let edge = edges.map_or(f64::MIN, |e| e.distance);
        if edge > reach {
            return None;
        }
        // À égalité, la face de la première boîte : le contact ne saute pas d'un axe à l'autre.
        if two.distance > one.distance && two.distance > edge {
            return Some(Axis {
                distance: two.distance,
                direction: turn(&self.axes[0], -two.direction),
            });
        }
        Some(edges.filter(|e| e.distance > one.distance).unwrap_or(one))
    }
}

/// Coins d'une face, selon ses deux axes : `parry3d` les numérote dans cet ordre.
const CORNERS: [[f64; 2]; 4] = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];

/// Face d'une boîte : son axe, les deux axes de son plan, et son côté (1 ou -1).
#[derive(Clone, Copy)]
struct Face {
    axis: usize,
    u: usize,
    v: usize,
    side: f64,
    ids: FaceIds,
}

/// Numéros des coins, des arêtes et de la face, pour suivre un contact d'un pas à l'autre.
#[derive(Clone, Copy)]
struct FaceIds {
    corners: [PackedFeatureId; 4],
    edges: [PackedFeatureId; 4],
    face: PackedFeatureId,
}

/// Les six faces d'une boîte, numérotées par `parry3d` : négative puis positive de chaque axe.
static FACES: std::sync::LazyLock<[Face; 6]> = std::sync::LazyLock::new(|| {
    let unit = Cuboid::new(rp::Vector::ONE);
    std::array::from_fn(|i| {
        let (axis, side) = (i / 2, if i % 2 == 0 { -1.0 } else { 1.0 });
        let mut normal = DVec3::ZERO;
        normal[axis] = side;
        let feature = unit.support_feature(widen(normal));
        let (u, v) = [(1, 2), (0, 2), (1, 0)][axis];
        Face {
            axis,
            u,
            v,
            side,
            ids: FaceIds {
                corners: std::array::from_fn(|i| feature.vids[i]),
                edges: std::array::from_fn(|i| feature.eids[i]),
                face: feature.fid,
            },
        }
    })
});

impl Face {
    /// Face la plus tournée vers `direction`.
    fn toward(direction: DVec3) -> &'static Self {
        let direction = direction.to_array();
        let d = DVec3::from_array(direction.map(f64::abs));
        let axis = if d.x >= d.y && d.x >= d.z {
            0
        } else if d.y >= d.z {
            1
        } else {
            2
        };
        &FACES[2 * axis + usize::from(direction[axis].is_sign_positive())]
    }

    /// Point de la face, dans le repère de sa boîte.
    fn at(&self, half: [f64; 3], u: f64, v: f64) -> [f64; 3] {
        let mut p = [0.0; 3];
        p[self.axis] = self.side * half[self.axis];
        p[self.u] = u;
        p[self.v] = v;
        p
    }
}

/// Quatre coins de chaque face et seize croisements d'arêtes.
const MOST_POINTS: usize = 24;

/// Point de contact : sa place sur chaque boîte, dans son repère, l'écart entre les deux et
/// les numéros qui le suivent d'un pas à l'autre.
#[derive(Clone, Copy)]
struct Point {
    one: [f64; 3],
    two: [f64; 3],
    distance: f64,
    ids: (PackedFeatureId, PackedFeatureId),
}

impl Point {
    const EMPTY: Self = Self {
        one: [0.0; 3],
        two: [0.0; 3],
        distance: 0.0,
        ids: (PackedFeatureId::UNKNOWN, PackedFeatureId::UNKNOWN),
    };
}

/// Points de contact entre les deux faces en regard, projetées l'une sur l'autre le long de
/// `normal` : coins de l'une dans l'autre, puis croisements d'arêtes.
fn clip(gap: &Gap, normal: DVec3, mut emit: impl FnMut(Point)) {
    let one = Face::toward(normal);
    let two = Face::toward(turn(&gap.axes[1], -normal));
    // Lectures composante par composante : des tableaux, moins chers que des vecteurs.
    let [half1, half2] = gap.half.map(|h| h.to_array());
    let columns = gap.axes[0].map(|c| c.to_array());
    let (normal, center) = (normal.to_array(), gap.center[0].to_array());
    let (a, b) = (half1[one.u], half1[one.v]);
    let (c, d) = (half2[two.u], half2[two.v]);

    // Seconde face, vue de la première : centre et demi-axes.
    let lift = two.side * half2[two.axis];
    let middle = [0, 1, 2].map(|i| center[i] + columns[two.axis][i] * lift);
    let (side_u, side_v) = (columns[two.u].map(|x| x * c), columns[two.v].map(|x| x * d));
    // Hauteur au-dessus de la première face le long de la normale, et position à plat.
    let per_height = 1.0 / normal[one.axis];
    let plane = one.side * half1[one.axis];
    let flatten = |p: [f64; 3], base: f64| {
        let height = (p[one.axis] - base) * per_height;
        let foot = |i: usize| p[i] - normal[i] * height;
        [foot(one.u), foot(one.v), height]
    };
    let center = flatten(middle, plane);
    let (du, dv) = (flatten(side_u, 0.0), flatten(side_v, 0.0));
    let corner = CORNERS.map(|[s, t]| [0, 1, 2].map(|i| center[i] + du[i] * s + dv[i] * t));

    // Coins de la première dans la seconde (vue par la tranche, elle ne couvre rien).
    let det = du[0] * dv[1] - du[1] * dv[0];
    if det.abs() > f64::from(f32::EPSILON) * c * d {
        let inverse = 1.0 / det;
        for (i, [s, t]) in CORNERS.into_iter().enumerate() {
            let (u, v) = (s * a, t * b);
            let (x, y) = (u - center[0], v - center[1]);
            let s = (x * dv[1] - y * dv[0]) * inverse;
            let t = (y * du[0] - x * du[1]) * inverse;
            if s.abs() <= 1.0 && t.abs() <= 1.0 {
                let height = center[2] + du[2] * s + dv[2] * t;
                emit(Point {
                    one: one.at(half1, u, v),
                    two: two.at(half2, s * c, t * d),
                    distance: height,
                    ids: (one.ids.corners[i], two.ids.face),
                });
            }
        }
    }
    // Coins de la seconde dans la première.
    for (i, [u, v, height]) in corner.into_iter().enumerate() {
        if u.abs() <= a && v.abs() <= b {
            let [s, t] = CORNERS[i];
            emit(Point {
                one: one.at(half1, u, v),
                two: two.at(half2, s * c, t * d),
                distance: height,
                ids: (one.ids.face, two.ids.corners[i]),
            });
        }
    }
    // Croisements d'arêtes.
    for j in 0..4 {
        let (from, to) = (corner[j], corner[(j + 1) % 4]);
        let run = [to[0] - from[0], to[1] - from[1]];
        let inverse = [1.0 / run[0], 1.0 / run[1]];
        // Arêtes de la première face, dans l'ordre de `parry3d` : v = b, u = -a, v = -b, u = a.
        for (i, line) in [b, -a, -b, a].into_iter().enumerate() {
            let (fixed, free) = if i % 2 == 0 { (1, 0) } else { (0, 1) };
            let along = (line - from[fixed]) * inverse[fixed];
            // Arête parallèle : division par zéro, infini ou indéfini, jamais entre 0 et 1.
            if !(along > 0.0 && along < 1.0) {
                continue;
            }
            let other = from[free] + run[free] * along;
            if other.abs() >= if free == 0 { a } else { b } {
                continue;
            }
            let (u, v) = if fixed == 0 {
                (line, other)
            } else {
                (other, line)
            };
            let mix = |k: usize| CORNERS[j][k] + (CORNERS[(j + 1) % 4][k] - CORNERS[j][k]) * along;
            emit(Point {
                one: one.at(half1, u, v),
                two: two.at(half2, mix(0) * c, mix(1) * d),
                distance: from[2] + (to[2] - from[2]) * along,
                ids: (one.ids.edges[i], two.ids.edges[j]),
            });
        }
    }
}

/// Contacts de deux boîtes à moins de `reach` mètres.
fn touch<M, C: Default + Copy>(
    pos12: &rp::Pose,
    one: &Cuboid,
    two: &Cuboid,
    reach: rp::Real,
    manifold: &mut ContactManifold<M, C>,
) {
    if manifold.try_update_contacts(pos12) {
        return;
    }
    let gap = Gap::new(pos12, one, two);
    let Some(axis) = gap.axis(reach) else {
        manifold.clear();
        return;
    };
    // Les points se préparent dans la pile, reprennent l'élan des anciens, puis les remplacent
    // sur place : la mémoire froide coûte ici plus cher que le calcul.
    let old = &manifold.points;
    let mut fresh = [Point::EMPTY; MOST_POINTS];
    let mut count = 0;
    clip(&gap, axis.direction, |point| {
        if let Some(slot) = fresh.get_mut(count) {
            *slot = point;
            count += 1;
        }
    });
    let mut momentum = [C::default(); MOST_POINTS];
    for (point, data) in fresh[..count].iter().zip(&mut momentum) {
        // Le dernier l'emporte, comme `match_contacts`.
        let same = |o: &&TrackedContact<C>| (o.fid1, o.fid2) == point.ids;
        if let Some(o) = old.iter().rev().find(same) {
            *data = o.data;
        }
    }
    manifold.points.clear();
    manifold.points.extend(
        fresh[..count]
            .iter()
            .zip(momentum)
            .map(|(p, data)| TrackedContact {
                local_p1: widen(p.one.into()),
                local_p2: widen(p.two.into()),
                dist: p.distance,
                fid1: p.ids.0,
                fid2: p.ids.1,
                data,
            }),
    );
    manifold.local_n1 = widen(axis.direction);
    manifold.local_n2 = widen(turn(&gap.axes[1], -axis.direction));
}

/// Aiguilleur du moteur : les boîtes passent par [`touch`], tout le reste par `parry3d`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Dispatcher;

impl<M, C> PersistentQueryDispatcher<M, C> for Dispatcher
where
    DefaultQueryDispatcher: PersistentQueryDispatcher<M, C>,
    M: Default,
    C: Default + Copy,
{
    fn contact_manifolds(
        &self,
        pos12: &rp::Pose,
        one: &dyn Shape,
        two: &dyn Shape,
        reach: rp::Real,
        manifolds: &mut Vec<ContactManifold<M, C>>,
        workspace: &mut Option<ContactManifoldsWorkspace>,
    ) -> Result<(), Unsupported> {
        let (Some(a), Some(b)) = (one.as_cuboid(), two.as_cuboid()) else {
            return DefaultQueryDispatcher
                .contact_manifolds(pos12, one, two, reach, manifolds, workspace);
        };
        if manifolds.is_empty() {
            manifolds.push(ContactManifold::new());
        }
        if let Some(manifold) = manifolds.first_mut() {
            touch(pos12, a, b, reach, manifold);
        }
        Ok(())
    }

    fn contact_manifold_convex_convex(
        &self,
        pos12: &rp::Pose,
        one: &dyn Shape,
        two: &dyn Shape,
        normals1: Option<&dyn NormalConstraints>,
        normals2: Option<&dyn NormalConstraints>,
        reach: rp::Real,
        manifold: &mut ContactManifold<M, C>,
    ) -> Result<(), Unsupported> {
        if let (Some(a), Some(b)) = (one.as_cuboid(), two.as_cuboid()) {
            touch(pos12, a, b, reach, manifold);
            return Ok(());
        }
        DefaultQueryDispatcher
            .contact_manifold_convex_convex(pos12, one, two, normals1, normals2, reach, manifold)
    }
}

impl QueryDispatcher for Dispatcher {
    fn intersection_test(
        &self,
        pos12: &rp::Pose,
        one: &dyn Shape,
        two: &dyn Shape,
    ) -> Result<ShapeIntersection, Unsupported> {
        DefaultQueryDispatcher.intersection_test(pos12, one, two)
    }

    fn distance(
        &self,
        pos12: &rp::Pose,
        one: &dyn Shape,
        two: &dyn Shape,
    ) -> Result<ShapeDistance, Unsupported> {
        DefaultQueryDispatcher.distance(pos12, one, two)
    }

    fn contact(
        &self,
        pos12: &rp::Pose,
        one: &dyn Shape,
        two: &dyn Shape,
        reach: rp::Real,
    ) -> Result<Option<Contact>, Unsupported> {
        DefaultQueryDispatcher.contact(pos12, one, two, reach)
    }

    fn closest_points(
        &self,
        pos12: &rp::Pose,
        one: &dyn Shape,
        two: &dyn Shape,
        reach: rp::Real,
    ) -> Result<ClosestPoints, Unsupported> {
        DefaultQueryDispatcher.closest_points(pos12, one, two, reach)
    }

    fn cast_shapes(
        &self,
        pos12: &rp::Pose,
        velocity: rp::Vector,
        one: &dyn Shape,
        two: &dyn Shape,
        options: ShapeCastOptions,
    ) -> Result<Option<ShapeCastHit>, Unsupported> {
        DefaultQueryDispatcher.cast_shapes(pos12, velocity, one, two, options)
    }

    fn cast_shapes_nonlinear(
        &self,
        motion1: &NonlinearRigidMotion,
        one: &dyn Shape,
        motion2: &NonlinearRigidMotion,
        two: &dyn Shape,
        start: rp::Real,
        end: rp::Real,
        stop_at_penetration: bool,
    ) -> Result<Option<ShapeCastHit>, Unsupported> {
        DefaultQueryDispatcher.cast_shapes_nonlinear(
            motion1,
            one,
            motion2,
            two,
            start,
            end,
            stop_at_penetration,
        )
    }
}

#[cfg(test)]
mod tests {
    use glam::{DQuat, EulerRot};

    use super::*;

    type Manifold = ContactManifold<(), u32>;

    /// Tirage reproductible entre `low` et `high`.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, low: f64, high: f64) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            low + (high - low) * ((self.0 >> 40) as f64 / (1u64 << 24) as f64)
        }
    }

    /// Deux boîtes proches ; une fois sur trois, posées à plat l'une sur l'autre ou presque.
    fn pair(dice: &mut Dice, i: usize) -> (rp::Pose, Cuboid, Cuboid) {
        let mut half = || {
            rp::Vector::new(
                dice.roll(0.1, 1.0),
                dice.roll(0.1, 1.0),
                dice.roll(0.1, 1.0),
            )
        };
        let (a, b) = (half(), half());
        let tilt = match i % 3 {
            0 => 0.0,
            1 => 1.0e-3,
            _ => 3.0,
        };
        let q = DQuat::from_euler(
            EulerRot::YXZ,
            dice.roll(-3.0, 3.0),
            dice.roll(-tilt, tilt),
            dice.roll(-tilt, tilt),
        );
        let t = rp::Vector::new(
            dice.roll(-1.2, 1.2),
            dice.roll(-1.2, 1.2),
            dice.roll(-1.2, 1.2),
        );
        let pose = rp::Pose::from_parts(t, rp::Rotation::from_xyzw(q.x, q.y, q.z, q.w));
        (pose, Cuboid::new(a), Cuboid::new(b))
    }

    /// Mêmes contacts que `parry3d` : même verdict, même axe, mêmes points à l'arrondi près.
    #[test]
    fn same_contacts_as_parry() {
        const REACH: f64 = 0.02;
        let mut dice = Dice(7);
        let (mut touching, mut ties) = (0, 0);
        for i in 0..60_000 {
            let (pose, a, b) = pair(&mut dice, i);
            let (mut ours, mut theirs) = (Manifold::new(), Manifold::new());
            touch(&pose, &a, &b, REACH, &mut ours);
            DefaultQueryDispatcher
                .contact_manifold_convex_convex(&pose, &a, &b, None, None, REACH, &mut theirs)
                .unwrap();
            touching += usize::from(!theirs.points.is_empty());
            // Deux axes à égalité, ou un coin juste sur une arête : les deux réponses sont justes.
            let same = ours.points.len() == theirs.points.len()
                && (ours.local_n1 - theirs.local_n1).length() < 1.0e-3
                && ours.points.iter().zip(&theirs.points).all(|(o, t)| {
                    (o.fid1, o.fid2) == (t.fid1, t.fid2)
                        && (o.dist - t.dist).abs() < 1.0e-3
                        && (o.local_p1 - t.local_p1).length() < 1.0e-3
                        && (o.local_p2 - t.local_p2).length() < 1.0e-3
                });
            if !same {
                ties += 1;
            }
        }
        assert!(touching > 10_000, "{touching} paires en contact");
        assert!(ties < 60, "{ties} réponses différentes");
    }
}
