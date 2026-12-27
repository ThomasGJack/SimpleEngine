//! Tailleur : coupe les vêtements du catalogue sur n'importe quel corps qui a un squelette humain.
//!
//! Le corps est d'abord mis dans la pose du tailleur (bras écartés, jambes ouvertes). Un vêtement
//! est la surface à une certaine distance de la peau, que l'ampleur choisit ; sous la poitrine
//! d'un haut et sous les hanches d'une jupe, l'étoffe tombe droit au lieu de rentrer dans les
//! creux. Le col, les manches et les ourlets sont des coupes de cette surface.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glam::{Mat4, Quat, Vec2, Vec3};
use se_anim::{BodyPart, part_of};
use se_ecs::{Covers, Garment, GarmentInfo};
use se_render::{Skeleton, SkinVertex};

use super::{Body, Cut, Shape, Wear, bone_of, nearest};
use crate::ClothError;

/// Maille du vêtement le plus grossier (m).
const GRID: f32 = 0.036;
/// Maille (m) d'un corps refait d'un seul morceau.
const FUSED: f32 = 0.022;
/// Écart (m) jusqu'où la distance à la peau est connue.
const REACH: f32 = 0.16;
/// Bras écartés de la verticale, et cuisses (degrés).
const ARMS: f32 = 52.0;
const LEGS: f32 = 9.0;
/// Bras sous une cape.
const ARMS_CAPE: f32 = 12.0;
/// Bande tenue par l'élastique d'une taille (m).
const BELT: f32 = 0.03;
/// Écart entre deux couches (m).
const BETWEEN: f32 = 0.006;

/// Images que dure l'habillage.
pub const DRESSING: u32 = 40;

/// Un membre dans la pose du tailleur.
#[derive(Debug, Clone, Copy, Default)]
struct Limb {
    root: Vec3,
    along: Vec3,
    /// Longueur jusqu'au poignet ou à la cheville.
    length: f32,
}

/// Corps mis dans une pose où l'on peut tailler.
struct Stand {
    points: Vec<Vec3>,
    bones: Vec<Mat4>,
    arms: [Limb; 2],
    legs: [Limb; 2],
}

/// Corps à habiller et ses repères.
pub struct Mannequin {
    /// Peau que toucheront les vêtements.
    pub body: Arc<Body>,
    /// Membre et position au repos de chaque os de la palette, et son os parent.
    joints: Vec<(Option<BodyPart>, Vec3, Option<usize>)>,
    hips: Vec3,
    neck: Vec3,
    /// Taille du tronc par rapport à celui du corps de référence.
    unit: f32,
}

fn missing(what: &str) -> ClothError {
    ClothError::Mesh {
        garment: "tenue".to_owned(),
        message: format!(
            "le squelette n'a pas de {what} : il faut un corps humain (bassin, tête, bras, cuisses)"
        ),
    }
}

/// Ferme en pointe arrondie le bras dont les triangles `gone` de la main ont été retirés. Un tube
/// ouvert avalerait l'ourlet d'un t-shirt, qui ne quitterait plus le poignet.
fn close_wrists(
    points: &mut Vec<Vec3>,
    influences: &mut Vec<SkinVertex>,
    faces: &mut Vec<[u32; 3]>,
    gone: &[[u32; 3]],
) {
    if influences.len() != points.len() {
        return;
    }
    let weld = super::body::welded(points);
    let sides = |f: &[u32; 3]| [[f[0], f[1]], [f[1], f[2]], [f[2], f[0]]];
    let place = |[a, b]: [u32; 2]| (weld[a as usize], weld[b as usize]);
    // Un triangle voisin parcourt l'arête commune dans l'autre sens.
    let cut: HashSet<(u32, u32)> = (gone.iter().flat_map(sides))
        .map(|[a, b]| place([b, a]))
        .collect();
    let rim: Vec<[u32; 2]> = (faces.iter().flat_map(sides))
        .filter(|e| cut.contains(&place(*e)))
        .collect();
    for right in [false, true] {
        let on_side = |i: u32| (points[i as usize].x > 0.0) == right;
        let rim: Vec<[u32; 2]> = rim.iter().copied().filter(|e| on_side(e[0])).collect();
        let mean = |all: &mut dyn Iterator<Item = u32>| {
            let (sum, count) = all.fold((Vec3::ZERO, 0.0), |(sum, n), i| {
                (sum + points[i as usize], n + 1.0)
            });
            sum / f32::max(count, 1.0)
        };
        let Some(first) = rim.first().map(|e| e[0]) else {
            continue;
        };
        let middle = mean(&mut rim.iter().map(|e| e[0]));
        let hand = mean(&mut gone.iter().flatten().copied().filter(|i| on_side(*i)));
        let wide = middle.distance(points[first as usize]);
        let tip = middle + (hand - middle).normalize_or_zero() * wide;
        let led = influences[first as usize];
        let end = points.len() as u32;
        points.push(tip);
        influences.push(led);
        faces.extend(rim.iter().map(|[a, b]| [*b, *a, end]));
    }
}

impl Mannequin {
    /// Corps de sommets `points` et de triangles `faces`, mené par `skeleton` et agrandi de
    /// `scale`. Les mains n'en sont pas : dans une animation elles passent à travers la cuisse,
    /// et y accrocheraient le tissu.
    ///
    /// # Errors
    /// Squelette qui n'est pas celui d'un corps humain.
    pub fn new(
        points: &[Vec3],
        faces: &[[u32; 3]],
        influences: &[SkinVertex],
        skeleton: &Skeleton,
        scale: Vec3,
    ) -> Result<Self, ClothError> {
        let mut joints = Vec::new();
        let mut place: HashMap<usize, usize> = HashMap::new();
        for skin in &skeleton.skins {
            for (node, inverse) in skin.joints.iter().zip(&skin.inverse_bind) {
                place.entry(*node).or_insert(joints.len());
                let part = skeleton.nodes.get(*node).and_then(|n| part_of(&n.name));
                let at = inverse.inverse().transform_point3(Vec3::ZERO) * scale;
                joints.push((part, at, *node));
            }
        }
        let parent = |node: usize| {
            let mut up = skeleton.nodes.get(node)?.parent;
            while let Some(k) = up {
                if let Some(j) = place.get(&k) {
                    return Some(*j);
                }
                up = skeleton.nodes.get(k)?.parent;
            }
            None
        };
        // Les doigts sont de la main qui les porte.
        let mut hands = vec![None; joints.len()];
        for (hand, (part, _, node)) in hands.iter_mut().zip(&joints) {
            let mut up = parent(*node);
            while let (None, Some(j)) = (part, up) {
                if joints[j].0.is_some() {
                    *hand = joints[j].0.filter(|p| *p == BodyPart::Hand);
                    break;
                }
                up = parent(joints[j].2);
            }
        }
        let joints: Vec<_> = (joints.into_iter().zip(hands))
            .map(|((part, at, node), hand)| (part.or(hand), at, parent(node)))
            .collect();
        let first = |part| {
            (joints.iter())
                .filter(|j| j.0 == Some(part))
                .map(|j| j.1)
                .min_by(|a, b| a.y.total_cmp(&b.y))
        };
        let hips = first(BodyPart::Pelvis).ok_or_else(|| missing("bassin"))?;
        let neck = first(BodyPart::Head).ok_or_else(|| missing("tête"))?;
        for (part, name) in [(BodyPart::UpperArm, "bras"), (BodyPart::Thigh, "cuisses")] {
            if joints.iter().filter(|j| j.0 == Some(part)).count() < 2 {
                return Err(missing(name));
            }
        }
        let hand = |i: u32| {
            influences.get(i as usize).is_some_and(|s| {
                let parts = s.joints.iter().zip(s.weights);
                parts
                    .filter(|(j, _)| {
                        joints
                            .get(**j as usize)
                            .is_some_and(|j| j.0 == Some(BodyPart::Hand))
                    })
                    .map(|(_, w)| w)
                    .sum::<f32>()
                    > 0.5
            })
        };
        let (gone, mut faces): (Vec<[u32; 3]>, Vec<[u32; 3]>) =
            (faces.iter().copied()).partition(|f| f.iter().all(|i| hand(*i)));
        let mut points: Vec<Vec3> = points.iter().map(|p| *p * scale).collect();
        let mut influences = influences.to_vec();
        close_wrists(&mut points, &mut influences, &mut faces, &gone);
        let influences = &influences[..];
        let mut man = Self {
            body: Arc::new(Body::new(&points, &faces, influences)),
            unit: ((neck.y - hips.y) / 0.574).clamp(0.2, 5.0),
            joints,
            hips,
            neck,
        };
        let groups = super::body::groups(&points, &faces);
        let mut size: BTreeMap<u32, f32> = BTreeMap::new();
        for (f, group) in faces.iter().zip(&groups) {
            let [a, b, c] = f.map(|i| points[i as usize]);
            *size.entry(*group).or_default() += (b - a).cross(c - a).length();
        }
        let most = size.values().copied().fold(0.0, f32::max);
        if most < 0.35 * size.values().sum::<f32>() {
            let whole: Vec<u32> = size.into_keys().collect();
            man.fuse(&points, &faces, influences, (&groups, &whole));
        }
        Ok(man)
    }

    /// Fait un seul corps lisse d'un modèle en morceaux posés l'un dans l'autre (bras, torse et
    /// cuisses à part) : le tissu se coincerait entre eux.
    fn fuse(
        &mut self,
        points: &[Vec3],
        faces: &[[u32; 3]],
        influences: &[SkinVertex],
        (groups, whole): (&[u32], &[u32]),
    ) {
        let raw = Body::new(points, faces, influences);
        self.body = Arc::new(raw);
        let stand = self.stand(ARMS, LEGS);
        let raw = Arc::clone(&self.body);
        let posed: Vec<Vec3> = (points.iter().zip(influences))
            .map(|(p, s)| bone_of(s, &stand.bones).transform_point3(*p))
            .collect();
        let mut parts: Vec<Field> = Vec::new();
        for group in whole {
            let own: Vec<[u32; 3]> = (faces.iter().zip(groups))
                .filter(|(_, g)| *g == group)
                .map(|(f, _)| *f)
                .collect();
            parts.push(Field::new(&own, &posed, FUSED, |_| true));
        }
        let far = |f: &Field| f.low + Vec3::from_array(f.size.map(|n| (n - 1) as f32)) * FUSED;
        let low = parts.iter().map(|f| f.low).fold(Vec3::INFINITY, Vec3::min);
        let high = parts.iter().map(far).fold(Vec3::NEG_INFINITY, Vec3::max);
        let inside = |p: Vec3| {
            let all = parts
                .iter()
                .filter(|f| p.cmpge(f.low).all() && p.cmple(far(f)).all());
            // Raccord arrondi entre deux morceaux.
            all.map(|f| f.at(p)).fold(REACH, |a, b| {
                let h = (0.5 + 0.5 * (a - b) / 0.02).clamp(0.0, 1.0);
                b * h + a * (1.0 - h) - 0.02 * h * (1.0 - h)
            }) - 0.002
        };
        let kept = |_: Vec3| 1.0;
        let mut sheet = Sheet::new((low, high), FUSED, &inside as &dyn Fn(Vec3) -> f32, &kept);
        sheet.relax(6);
        sheet.collapse();
        sheet.one_piece();
        let near = Field::new(&raw.faces, &stand.points, GRID, |_| true);
        let skin = lend(
            (&raw, &stand.points, &near),
            (&sheet.points, &sheet.faces),
            4,
        );
        let rest: Vec<Vec3> = (sheet.points.iter().zip(&skin))
            .map(|(p, s)| bone_of(s, &stand.bones).inverse().transform_point3(*p))
            .collect();
        self.body = Arc::new(Body::new(&rest, &sheet.faces, &skin));
    }

    /// Premier os du membre `part` du côté `side` (−1 ou 1 en X).
    fn root(&self, part: BodyPart, side: f32) -> Option<usize> {
        (0..self.joints.len()).find(|&j| {
            let (p, at, parent) = self.joints[j];
            p == Some(part)
                && (at.x - self.hips.x) * side > 0.0
                && parent.is_none_or(|k| self.joints[k].0 != Some(part))
        })
    }

    /// Met le corps en place, bras écartés de `arms` degrés et cuisses de `legs`.
    fn stand(&self, arms: f32, legs: f32) -> Stand {
        let mut bones = vec![Mat4::IDENTITY; self.joints.len()];
        let mut limbs = [[Limb::default(); 2]; 2];
        for (kind, (part, lower, end, angle)) in [
            (BodyPart::UpperArm, BodyPart::Forearm, BodyPart::Hand, arms),
            (BodyPart::Thigh, BodyPart::Shank, BodyPart::Foot, legs),
        ]
        .into_iter()
        .enumerate()
        {
            for (k, side) in [-1.0f32, 1.0].into_iter().enumerate() {
                let Some(root) = self.root(part, side) else {
                    continue;
                };
                let at = self.joints[root].1;
                let below: Vec<bool> = (0..self.joints.len())
                    .map(|j| {
                        let mut up = Some(j);
                        while let Some(i) = up {
                            if i == root {
                                return true;
                            }
                            up = self.joints[i].2;
                        }
                        false
                    })
                    .collect();
                let led = |s: &SkinVertex| -> f32 {
                    (s.joints.iter().zip(s.weights))
                        .filter(|(j, _)| below.get(**j as usize) == Some(&true))
                        .map(|(_, w)| w)
                        .sum()
                };
                // Bout du membre : l'os suivant du bout, sinon la peau la plus loin.
                let far = |part| {
                    (0..self.joints.len())
                        .find(|&j| below[j] && self.joints[j].0 == Some(part))
                        .map(|j| self.joints[j].1)
                };
                let skin: Vec<Vec3> = (self.body.rest.iter().zip(&self.body.skin))
                    .filter(|(_, s)| led(s) > 0.6)
                    .map(|(p, _)| *p)
                    .collect();
                let middle = skin.iter().sum::<Vec3>() / skin.len().max(1) as f32;
                let aim = far(end).or_else(|| far(lower)).unwrap_or(middle) - at;
                let along = aim.normalize_or(Vec3::NEG_Y);
                let tip = skin
                    .iter()
                    .map(|p| (*p - at).dot(along))
                    .fold(0.0, f32::max);
                let length =
                    far(end).map_or(tip * if kind == 0 { 0.86 } else { 0.9 }, |p| p.distance(at));
                let (sin, cos) = angle.to_radians().sin_cos();
                let wanted = Vec3::new(side * sin, -cos, 0.0);
                let turn = Mat4::from_translation(at)
                    * Mat4::from_quat(Quat::from_rotation_arc(along, wanted))
                    * Mat4::from_translation(-at);
                for (bone, below) in bones.iter_mut().zip(&below) {
                    if *below {
                        *bone = turn;
                    }
                }
                limbs[kind][k] = Limb {
                    root: at,
                    along: wanted,
                    length,
                };
            }
        }
        let points = (self.body.rest.iter().zip(&self.body.skin))
            .map(|(p, s)| bone_of(s, &bones).transform_point3(*p))
            .collect();
        let [arms, legs] = limbs;
        Stand {
            points,
            bones,
            arms,
            legs,
        }
    }

    /// Poses où l'on taille : vêtements, puis capes.
    fn stands(&self) -> [Stand; 2] {
        [self.stand(ARMS, LEGS), self.stand(ARMS_CAPE, 0.0)]
    }
}

/// Ce qui mène les vêtements : leurs os, et l'habillage depuis la pose du tailleur.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fitting {
    /// Os de chaque pose du tailleur, l'une après l'autre.
    stands: Vec<Mat4>,
    undone: Vec<Mat4>,
    heads: Vec<Vec3>,
    /// Os du bassin.
    hips: usize,
    /// Pose de départ.
    first: usize,
}

impl Fitting {
    fn new(man: &Mannequin, stands: &[Stand], first: usize) -> Self {
        let stands: Vec<Mat4> = stands
            .iter()
            .flat_map(|s| s.bones.iter().copied())
            .collect();
        Self {
            undone: stands.iter().map(Mat4::inverse).collect(),
            stands,
            heads: man.joints.iter().map(|j| j.1).collect(),
            hips: (man.joints.iter())
                .position(|j| j.0 == Some(BodyPart::Pelvis))
                .unwrap_or(0),
            first,
        }
    }

    /// Ajoute à `out` les os `bones` du corps, puis ceux des vêtements : les mêmes, défaits de
    /// chaque pose du tailleur.
    pub fn extend(&self, bones: &[Mat4], out: &mut Vec<Mat4>) {
        out.extend_from_slice(bones);
        if bones.is_empty() {
            return;
        }
        let undone = self.undone.iter().enumerate();
        out.extend(undone.map(|(k, m)| bones[k % bones.len()] * *m));
    }

    /// Pose du corps pendant qu'il s'habille : celle du tailleur à `part` 0, `bones` à 1. Les
    /// bras descendent ainsi hors de la jupe et dans leurs manches.
    #[must_use]
    pub fn dressing(&self, bones: &[Mat4], part: f32) -> Vec<Mat4> {
        let root = bones.get(self.hips).copied().unwrap_or(Mat4::IDENTITY);
        (bones.iter().enumerate())
            .map(|(j, to)| {
                let k = self.first * self.heads.len() + j;
                let (Some(from), Some(head)) = (self.stands.get(k), self.heads.get(j)) else {
                    return *to;
                };
                if part >= 1.0 {
                    return *to;
                }
                let from = root * *from;
                let turn = |m: &Mat4| m.to_scale_rotation_translation();
                let ((size, start, _), (_, end, _)) = (turn(&from), turn(to));
                let at = (from.transform_point3(*head)).lerp(to.transform_point3(*head), part);
                let turned =
                    Mat4::from_scale_rotation_translation(size, start.slerp(end, part), Vec3::ZERO);
                Mat4::from_translation(at - turned.transform_point3(*head)) * turned
            })
            .collect()
    }
}

/// Distance à la peau sur une grille, et triangle le plus proche.
struct Field {
    step: f32,
    low: Vec3,
    size: [usize; 3],
    away: Vec<f32>,
    face: Vec<u32>,
}

impl Field {
    /// Distance, tous les `step` mètres, aux triangles gardés d'un corps, négative dedans.
    fn new(all: &[[u32; 3]], points: &[Vec3], step: f32, keep: impl Fn(&[u32; 3]) -> bool) -> Self {
        let mut low = Vec3::INFINITY;
        let mut high = Vec3::NEG_INFINITY;
        for i in all.iter().filter(|f| keep(f)).flatten() {
            low = low.min(points[*i as usize]);
            high = high.max(points[*i as usize]);
        }
        if !low.is_finite() {
            (low, high) = (Vec3::ZERO, Vec3::ZERO);
        }
        low -= Vec3::splat(REACH + step);
        high += Vec3::splat(REACH + step);
        let size = ((high - low) / step).to_array().map(|n| n as usize + 2);
        let count = size[0] * size[1] * size[2];
        let mut out = Self {
            step,
            low,
            size,
            away: vec![f32::MAX; count],
            face: vec![u32::MAX; count],
        };
        let normals = super::body::smooth(points, all);
        for (k, f) in all.iter().enumerate().filter(|(_, f)| keep(f)) {
            let corners = f.map(|i| points[i as usize]);
            let from = corners.iter().copied().fold(Vec3::INFINITY, Vec3::min);
            let to = corners.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
            let cell = |p: Vec3, up: f32| ((p - low) / step + up).to_array().map(|x| x as usize);
            let (from, to) = (
                cell(from - Vec3::splat(REACH), 1.0),
                cell(to + Vec3::splat(REACH), 0.0),
            );
            for z in from[2]..=to[2].min(size[2] - 1) {
                for y in from[1]..=to[1].min(size[1] - 1) {
                    for x in from[0]..=to[0].min(size[0] - 1) {
                        let at = out.index([x, y, z]);
                        let p = out.point([x, y, z]);
                        let (q, bary) = nearest(p, corners);
                        let away = p.distance(q);
                        if away < out.away[at].abs() && away < REACH {
                            let n: Vec3 = (0..3)
                                .map(|c| normals[f[c] as usize] * bary.to_array()[c])
                                .sum();
                            out.away[at] = away.copysign((p - q).dot(n));
                            out.face[at] = k as u32;
                        }
                    }
                }
            }
        }
        out.fill();
        out
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        (z * self.size[1] + y) * self.size[0] + x
    }

    fn point(&self, at: [usize; 3]) -> Vec3 {
        self.low + Vec3::from_array(at.map(|n| n as f32)) * self.step
    }

    /// Loin de la peau : dehors si l'on y va depuis le bord de la grille, dedans sinon.
    fn fill(&mut self) {
        let mut outside = vec![false; self.away.len()];
        let mut open = vec![[0usize; 3]];
        outside[0] = true;
        while let Some(at) = open.pop() {
            for axis in 0..3 {
                for up in [false, true] {
                    let mut next = at;
                    if up && next[axis] + 1 < self.size[axis] {
                        next[axis] += 1;
                    } else if !up && next[axis] > 0 {
                        next[axis] -= 1;
                    } else {
                        continue;
                    }
                    let k = self.index(next);
                    if !outside[k] && self.away[k] > 0.0 {
                        outside[k] = true;
                        open.push(next);
                    }
                }
            }
        }
        for (away, out) in self.away.iter_mut().zip(&outside) {
            if *away == f32::MAX {
                *away = if *out { REACH } else { -REACH };
            }
        }
    }

    fn corner(&self, p: Vec3) -> ([usize; 3], Vec3) {
        let g = ((p - self.low) / self.step).max(Vec3::ZERO);
        let base = [0, 1, 2].map(|k| (g[k] as usize).min(self.size[k] - 2));
        let part = g - Vec3::from_array(base.map(|n| n as f32));
        (base, part.min(Vec3::ONE))
    }

    fn at(&self, p: Vec3) -> f32 {
        let ([x, y, z], t) = self.corner(p);
        let mut sum = 0.0;
        for k in 0..8 {
            let d = [k & 1, k >> 1 & 1, k >> 2];
            let w: f32 = (0..3)
                .map(|a| if d[a] == 1 { t[a] } else { 1.0 - t[a] })
                .product();
            sum += w * self.away[self.index([x + d[0], y + d[1], z + d[2]])];
        }
        sum
    }

    /// Triangle le plus proche de `p`, en marchant de voisin en voisin depuis la grille.
    fn closest(&self, body: &Body, points: &[Vec3], p: Vec3) -> Option<u32> {
        let ([x, y, z], _) = self.corner(p);
        let away = |k: u32| {
            let corners = body.faces[k as usize].map(|i| points[i as usize]);
            nearest(p, corners).0.distance_squared(p)
        };
        let mut best = (0..8)
            .map(|k| self.face[self.index([x + (k & 1), y + (k >> 1 & 1), z + (k >> 2)])])
            .filter(|k| *k != u32::MAX)
            .map(|k| (away(k), k))
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        for _ in 0..32 {
            let next = (body.rings.of(best.1 as usize).iter())
                .map(|k| (away(*k), *k))
                .min_by(|a, b| a.0.total_cmp(&b.0))?;
            if next.0 >= best.0 {
                break;
            }
            best = next;
        }
        Some(best.1)
    }
}

/// Patron d'un vêtement, en parts du corps.
#[derive(Clone, Copy)]
struct Pattern {
    /// Écart habituel à la peau (m).
    ease: f32,
    /// Bas du vêtement : part du tronc (0 au bassin, 1 au cou) ou, négative, part de la jambe.
    hem: f32,
    /// Manches, en part du bras.
    sleeve: f32,
    /// Ouvert devant.
    open: bool,
    /// Évasement d'une jupe ou d'une cape (m par m).
    flare: f32,
}

fn pattern(name: &str) -> Pattern {
    let p = |ease, hem, sleeve, open, flare| Pattern {
        ease,
        hem,
        sleeve,
        open,
        flare,
    };
    match name {
        "short" => p(0.028, -0.42, 0.0, false, 0.0),
        "pantalon" => p(0.024, -0.97, 0.0, false, 0.0),
        "jupe" => p(0.012, -0.55, 0.0, false, 0.28),
        "chemise" => p(0.026, -0.13, 0.98, false, 0.0),
        "robe" => p(0.014, -0.58, 0.18, false, 0.3),
        "pull" => p(0.032, -0.08, 1.0, false, 0.0),
        "veste" => p(0.042, -0.14, 1.0, true, 0.0),
        "blouson" => p(0.04, -0.02, 1.0, true, 0.0),
        "cape" => p(0.03, -0.72, 0.0, false, 0.2),
        _ => p(0.026, -0.1, 0.42, false, 0.0),
    }
}

/// Un vêtement en cours de coupe : son volume et ses coupes.
struct Draft<'a> {
    name: &'static str,
    covers: Covers,
    pattern: Pattern,
    ease: f32,
    man: &'a Mannequin,
    stand: &'a Stand,
    whole: &'a Field,
    trunk: &'a Field,
    /// Hauteurs : bas, taille, début de l'étoffe qui tombe droit.
    low: f32,
    waist: f32,
    drop: f32,
}

fn smooth_step(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Draft<'_> {
    /// Négatif sous l'étoffe.
    fn inside(&self, p: Vec3) -> f32 {
        let u = self.man.unit;
        let neck = self.man.neck;
        let mut ease = self.ease;
        if self.covers == Covers::Bottom {
            // La taille serre.
            ease = 0.007 + (ease - 0.007) * smooth_step(0.0, 0.14 * u, self.waist - p.y);
        } else {
            // Le col et les épaules portent le vêtement.
            let below = smooth_step(0.02 * u, 0.2 * u, neck.y - p.y);
            ease = ease.min(0.012) + (ease - ease.min(0.012)) * below;
            for arm in &self.stand.arms {
                // Une manche se resserre vers le poignet.
                let along = (p - arm.root).dot(arm.along) / arm.length.max(0.1);
                ease *= 1.0 - 0.45 * smooth_step(0.3, 1.0, along);
            }
        }
        let skin = self.whole.at(p) - ease;
        if p.y >= self.drop {
            return skin;
        }
        let down = self.drop - p.y;
        let axis = Vec2::new(self.man.hips.x, self.man.hips.z);
        let flat = Vec2::new(p.x, p.z) - axis;
        let r = flat.length();
        let back = (r - self.pattern.flare * down).max(0.0) / r.max(1e-4);
        let from = axis + flat * back;
        let field = if self.covers == Covers::Back {
            self.whole
        } else {
            self.trunk
        };
        let hang = field.at(Vec3::new(from.x, self.drop, from.y)) - ease;
        if self.pattern.flare > 0.0 {
            // Une jupe ne suit plus le corps.
            return if down > 0.08 * u {
                hang
            } else {
                hang.min(skin)
            };
        }
        hang.min(skin)
    }

    /// Distance à l'encolure, positive du côté gardé : un plan plus bas devant (−Z) que derrière,
    /// et pas plus large que le cou, même quand les épaules montent aussi haut que lui.
    fn collar(&self, p: Vec3) -> f32 {
        let u = self.man.unit;
        let from = self.man.neck - Vec3::Y * 0.022 * u - p;
        let plane = from.dot(Vec3::new(0.0, 0.9, -0.436));
        plane.max(Vec2::new(from.x, from.z).length() - 0.12 * u)
    }

    /// Positif du côté gardé.
    fn kept(&self, p: Vec3) -> f32 {
        let u = self.man.unit;
        let neck = self.man.neck;
        let mut keep = p.y - self.low;
        match self.covers {
            Covers::Bottom => keep = keep.min(self.waist - p.y),
            _ => {
                keep = keep.min(self.collar(p));
            }
        }
        if matches!(self.covers, Covers::Top | Covers::Whole) {
            for arm in &self.stand.arms {
                // Loin de l'axe du bras, c'est le flanc.
                let (from, along) = (p - arm.root, (p - arm.root).dot(arm.along));
                if (from - arm.along * along).length() < 0.17 * u {
                    keep = keep.min(self.pattern.sleeve * arm.length - along);
                }
            }
        }
        if self.pattern.hem < 0.0 && self.pattern.flare == 0.0 && self.covers == Covers::Bottom {
            for leg in &self.stand.legs {
                keep = keep.min(-self.pattern.hem * leg.length - (p - leg.root).dot(leg.along));
            }
        }
        if self.pattern.open && p.z < self.man.hips.z {
            keep = keep.min((p.x - neck.x).abs() - 0.012);
        }
        if self.covers == Covers::Back {
            keep = keep.min(p.z - (neck.z - 0.035 * u));
        }
        keep
    }

    /// Part cousue au corps.
    fn held(&self, p: Vec3) -> f32 {
        let u = self.man.unit;
        let sewn = match self.covers {
            Covers::Bottom => self.waist - p.y < BELT * u,
            Covers::Back => self.collar(p) < 0.03 * u,
            _ => false,
        };
        f32::from(sewn)
    }

    /// Direction de la chaîne : le long de la manche, sinon la hauteur.
    fn warp(&self, p: Vec3) -> Vec3 {
        for arm in &self.stand.arms {
            if (p - arm.root).dot(arm.along) > 0.03 && self.covers != Covers::Back {
                return arm.along;
            }
        }
        Vec3::Y
    }
}

type Triangles = Vec<[u32; 3]>;

/// Surface du vêtement, coupée au col, aux manches et aux ourlets.
struct Sheet<'a> {
    step: f32,
    inside: &'a dyn Fn(Vec3) -> f32,
    kept: &'a dyn Fn(Vec3) -> f32,
    points: Vec<Vec3>,
    faces: Triangles,
}

fn slope(f: &dyn Fn(Vec3) -> f32, p: Vec3, step: f32) -> Vec3 {
    let e = step * 0.3;
    Vec3::from_array([Vec3::X, Vec3::Y, Vec3::Z].map(|d| f(p + d * e) - f(p - d * e))) / (2.0 * e)
}

/// Rapproche `p` de la surface où `f` s'annule.
fn onto(f: &dyn Fn(Vec3) -> f32, p: Vec3, step: f32) -> Vec3 {
    let g = slope(f, p, step);
    let away = f(p) * g / g.length_squared().max(0.05);
    p - away.clamp_length_max(step * 0.5)
}

impl<'a> Sheet<'a> {
    /// Mailles de la surface (« surface nets » : un point par case traversée).
    fn new(
        (low, high): (Vec3, Vec3),
        step: f32,
        inside: &'a dyn Fn(Vec3) -> f32,
        kept: &'a dyn Fn(Vec3) -> f32,
    ) -> Self {
        let size = ((high - low) / step).to_array().map(|n| n as usize + 2);
        let index = |[x, y, z]: [usize; 3]| (z * size[1] + y) * size[0] + x;
        let point = |at: [usize; 3]| low + Vec3::from_array(at.map(|n| n as f32)) * step;
        let mut values = Vec::with_capacity(size[0] * size[1] * size[2]);
        for z in 0..size[2] {
            for y in 0..size[1] {
                for x in 0..size[0] {
                    values.push(inside(point([x, y, z])));
                }
            }
        }
        let mut points = Vec::new();
        let mut cells: HashMap<usize, u32> = HashMap::new();
        for z in 0..size[2] - 1 {
            for y in 0..size[1] - 1 {
                for x in 0..size[0] - 1 {
                    let corner = |k: usize| [x + (k & 1), y + (k >> 1 & 1), z + (k >> 2)];
                    let (mut sum, mut n) = (Vec3::ZERO, 0.0);
                    for a in 0..8usize {
                        for bit in [1, 2, 4] {
                            let b = a | bit;
                            if b == a {
                                continue;
                            }
                            let (u, v) = (values[index(corner(a))], values[index(corner(b))]);
                            if (u < 0.0) != (v < 0.0) {
                                sum += point(corner(a)).lerp(point(corner(b)), u / (u - v));
                                n += 1.0;
                            }
                        }
                    }
                    if n > 0.0 {
                        cells.insert(index([x, y, z]), points.len() as u32);
                        points.push(sum / n);
                    }
                }
            }
        }
        let mut faces = Vec::new();
        for z in 1..size[2] - 1 {
            for y in 1..size[1] - 1 {
                for x in 1..size[0] - 1 {
                    let here = values[index([x, y, z])] < 0.0;
                    for axis in 0..3 {
                        let mut next = [x, y, z];
                        next[axis] += 1;
                        if here == (values[index(next)] < 0.0) {
                            continue;
                        }
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        let cell = |du: usize, dv: usize| {
                            let mut at = [x, y, z];
                            at[u] -= du;
                            at[v] -= dv;
                            cells.get(&index(at)).copied()
                        };
                        let ring = (cell(1, 1), cell(0, 1), cell(0, 0), cell(1, 0));
                        let (Some(a), Some(b), Some(c), Some(d)) = ring else {
                            continue;
                        };
                        let quad = if here { [a, b, c, d] } else { [d, c, b, a] };
                        let at = quad.map(|i| points[i as usize]);
                        let [a, b, c, d] = quad;
                        if at[0].distance(at[2]) <= at[1].distance(at[3]) {
                            faces.extend([[a, b, c], [a, c, d]]);
                        } else {
                            faces.extend([[a, b, d], [b, c, d]]);
                        }
                    }
                }
            }
        }
        Self {
            step,
            inside,
            kept,
            points,
            faces,
        }
    }

    /// Arêtes et leurs triangles, toujours dans le même ordre : une coupe refaite est identique.
    fn sides(&self) -> BTreeMap<(u32, u32), Vec<usize>> {
        let mut sides: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        for (k, f) in self.faces.iter().enumerate() {
            for c in 0..3 {
                let (a, b) = (f[c], f[(c + 1) % 3]);
                sides.entry((a.min(b), a.max(b))).or_default().push(k);
            }
        }
        sides
    }

    /// Jette ce qui est loin d'être gardé.
    fn rough_cut(&mut self) {
        let keep: Vec<f32> = self.points.iter().map(|p| (self.kept)(*p)).collect();
        (self.faces).retain(|f| f.iter().any(|i| keep[*i as usize] > -self.step));
        self.compact();
    }

    /// Ne garde que les sommets utilisés.
    fn compact(&mut self) {
        let mut place = vec![u32::MAX; self.points.len()];
        let mut points = Vec::new();
        for i in self.faces.iter_mut().flatten() {
            let slot = &mut place[*i as usize];
            if *slot == u32::MAX {
                *slot = points.len() as u32;
                points.push(self.points[*i as usize]);
            }
            *i = *slot;
        }
        self.points = points;
    }

    /// Coupe net : les sommets proches de la coupe y glissent, les autres arêtes sont partagées.
    fn cut(&mut self) {
        let kept = self.kept;
        let mut away: Vec<f32> = Vec::with_capacity(self.points.len());
        for p in &mut self.points {
            let mut d = kept(*p);
            if d.abs() < 0.4 * self.step {
                for _ in 0..4 {
                    *p = onto(self.inside, onto(kept, *p, self.step), self.step);
                }
                if kept(*p).abs() < 0.1 * self.step {
                    d = 0.0;
                }
            }
            away.push(d);
        }
        let mut between: HashMap<(u32, u32), u32> = HashMap::new();
        let mut faces = Vec::with_capacity(self.faces.len());
        for f in std::mem::take(&mut self.faces) {
            let d = f.map(|i| away[i as usize]);
            if d.iter().all(|d| *d >= 0.0) {
                if d.iter().any(|d| *d > 0.0) {
                    faces.push(f);
                }
                continue;
            }
            if d.iter().all(|d| *d <= 0.0) {
                continue;
            }
            let mut ring = Vec::with_capacity(4);
            for c in 0..3 {
                let (a, b) = (f[c], f[(c + 1) % 3]);
                let (da, db) = (d[c], d[(c + 1) % 3]);
                if da >= 0.0 {
                    ring.push(a);
                }
                if da * db < 0.0 {
                    let points = &mut self.points;
                    ring.push(*between.entry((a.min(b), a.max(b))).or_insert_with(|| {
                        let (p, q) = (points[a as usize], points[b as usize]);
                        points.push(p.lerp(q, da / (da - db)));
                        (points.len() - 1) as u32
                    }));
                }
            }
            for c in 2..ring.len() {
                faces.push([ring[0], ring[c - 1], ring[c]]);
            }
        }
        self.faces = faces;
        self.compact();
    }

    /// Garde le plus grand morceau, sans arête partagée par plus de deux triangles.
    fn one_piece(&mut self) {
        let mut group: Vec<u32> = (0..self.points.len() as u32).collect();
        fn top(group: &mut [u32], mut i: u32) -> u32 {
            while group[i as usize] != i {
                group[i as usize] = group[group[i as usize] as usize];
                i = group[i as usize];
            }
            i
        }
        for f in &self.faces {
            let a = top(&mut group, f[0]);
            for i in &f[1..] {
                let b = top(&mut group, *i);
                group[b as usize] = a;
            }
        }
        let mut size: HashMap<u32, usize> = HashMap::new();
        for f in &self.faces {
            *size.entry(top(&mut group, f[0])).or_default() += 1;
        }
        let best = size.iter().max_by_key(|(g, n)| (**n, **g)).map(|(g, _)| *g);
        (self.faces).retain(|f| Some(top(&mut group, f[0])) == best);
        for _ in 0..4 {
            let mut bad: Vec<usize> = (self.sides().into_values())
                .filter(|f| f.len() > 2)
                .flat_map(|mut f| f.split_off(2))
                .collect();
            if bad.is_empty() {
                break;
            }
            bad.sort_unstable();
            bad.dedup();
            for k in bad.into_iter().rev() {
                self.faces.remove(k);
            }
        }
        self.compact();
    }

    /// Supprime les arêtes très courtes, sans déformer les bords.
    fn collapse(&mut self) {
        for _ in 0..6 {
            let sides = self.sides();
            let mut edge = vec![false; self.points.len()];
            for ((a, b), f) in &sides {
                if f.len() == 1 {
                    edge[*a as usize] = true;
                    edge[*b as usize] = true;
                }
            }
            let mut near: Vec<Vec<u32>> = vec![Vec::new(); self.points.len()];
            for (a, b) in sides.keys() {
                near[*a as usize].push(*b);
                near[*b as usize].push(*a);
            }
            // Un triangle plat perd aussi son plus petit côté.
            let mut thin = std::collections::HashSet::new();
            for f in &self.faces {
                if self.flatness(f) < 0.12 {
                    let side = |c: usize| {
                        let (a, b) = (f[c], f[(c + 1) % 3]);
                        let l = self.points[a as usize].distance(self.points[b as usize]);
                        (l, (a.min(b), a.max(b)))
                    };
                    let least = [side(0), side(1), side(2)];
                    if let Some((_, e)) = least.iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
                        thin.insert(*e);
                    }
                }
            }
            let mut short: Vec<(f32, u32, u32)> = sides
                .iter()
                .map(|((a, b), f)| {
                    let l = self.points[*a as usize].distance(self.points[*b as usize]);
                    (l, *a, *b, f.len())
                })
                .filter(|(l, a, b, n)| {
                    // Une arête qui relie deux bords les pincerait.
                    let both = edge[*a as usize] && edge[*b as usize];
                    (*l < 0.5 * self.step || thin.contains(&(*a, *b))) && (!both || *n == 1)
                })
                .map(|(l, a, b, _)| (l, a, b))
                .collect();
            short.sort_by(|x, y| x.0.total_cmp(&y.0).then((x.1, x.2).cmp(&(y.1, y.2))));
            let mut touched = vec![false; self.points.len()];
            let mut into: Vec<u32> = (0..self.points.len() as u32).collect();
            let mut any = false;
            for (_, a, b) in short {
                let common = (near[a as usize].iter())
                    .filter(|i| near[b as usize].contains(i))
                    .count();
                let faces = sides[&(a, b)].len();
                let around = near[a as usize].iter().chain(&near[b as usize]);
                if common != faces || around.clone().any(|i| touched[*i as usize]) {
                    continue;
                }
                for i in near[a as usize].iter().chain(&near[b as usize]) {
                    touched[*i as usize] = true;
                }
                // Le sommet du bord reste en place.
                let (keep, gone) = if edge[b as usize] { (b, a) } else { (a, b) };
                if edge[a as usize] == edge[b as usize] {
                    self.points[keep as usize] =
                        (self.points[a as usize] + self.points[b as usize]) * 0.5;
                }
                into[gone as usize] = keep;
                any = true;
            }
            if !any {
                break;
            }
            for f in &mut self.faces {
                *f = f.map(|i| into[i as usize]);
            }
            (self.faces).retain(|f| f[0] != f[1] && f[1] != f[2] && f[0] != f[2]);
            // Deux triangles dos à dos ne sont plus que l'arête qui les portait.
            let set = |f: &[u32; 3]| {
                let mut f = *f;
                f.sort_unstable();
                f
            };
            let mut same: HashMap<[u32; 3], u32> = HashMap::new();
            for f in &self.faces {
                *same.entry(set(f)).or_default() += 1;
            }
            self.faces.retain(|f| same[&set(f)] == 1);
            self.compact();
        }
    }

    /// Hauteur d'un triangle en part de son plus grand côté.
    fn flatness(&self, f: &[u32; 3]) -> f32 {
        let at = f.map(|i| self.points[i as usize]);
        let long = (0..3)
            .map(|c| at[c].distance(at[(c + 1) % 3]))
            .fold(1e-9, f32::max);
        (at[1] - at[0]).cross(at[2] - at[0]).length() / long / long
    }

    /// Retire les triangles presque plats du bord.
    fn trim(&mut self) {
        for _ in 0..8 {
            let sides = self.sides();
            let before = self.faces.len();
            let mut faces = std::mem::take(&mut self.faces);
            faces.retain(|f| {
                let rim = (0..3).any(|c| {
                    let (a, b) = (f[c], f[(c + 1) % 3]);
                    sides[&(a.min(b), a.max(b))].len() == 1
                });
                self.flatness(f) > 0.12 || !rim
            });
            self.faces = faces;
            if self.faces.len() == before {
                break;
            }
        }
    }

    /// Retourne les arêtes qui donnent de meilleurs triangles.
    fn flip(&mut self) {
        let sides = self.sides();
        let mut known: std::collections::HashSet<(u32, u32)> = sides.keys().copied().collect();
        let mut touched = vec![false; self.faces.len()];
        for ((a, b), f) in sides {
            let [f, g] = f[..] else { continue };
            if touched[f] || touched[g] {
                continue;
            }
            // `a` puis `b` dans le premier triangle.
            let turned = |face: [u32; 3]| {
                (0..3).find_map(|k| {
                    let [x, y, z] = [face[k], face[(k + 1) % 3], face[(k + 2) % 3]];
                    ((x, y) == (a, b) || (x, y) == (b, a)).then_some((x, y, z))
                })
            };
            let (Some((u, v, p)), Some((_, _, q))) = (turned(self.faces[f]), turned(self.faces[g]))
            else {
                continue;
            };
            if p == q || known.contains(&(p.min(q), p.max(q))) {
                continue;
            }
            let at = [u, v, p, q].map(|i| self.points[i as usize]);
            let angle = |a: Vec3, b: Vec3, c: Vec3| (b - a).angle_between(c - a);
            let across = angle(at[2], at[0], at[1]) + angle(at[3], at[0], at[1]);
            let (n1, n2) = (
                (at[1] - at[0]).cross(at[2] - at[0]),
                (at[3] - at[0]).cross(at[1] - at[0]),
            );
            if across > std::f32::consts::PI + 0.05 && n1.angle_between(n2) < 0.6 {
                self.faces[f] = [u, q, p];
                self.faces[g] = [q, v, p];
                known.remove(&(a, b));
                known.insert((p.min(q), p.max(q)));
                touched[f] = true;
                touched[g] = true;
            }
        }
    }

    /// Répartit les sommets également, sur la surface et le long des coupes.
    fn relax(&mut self, turns: usize) {
        for turn in 0..turns {
            if turn % 4 == 0 {
                self.flip();
            }
            let n = self.points.len();
            let (mut sum, mut count) = (vec![Vec3::ZERO; n], vec![0.0f32; n]);
            let (mut rim, mut rims) = (vec![Vec3::ZERO; n], vec![0.0f32; n]);
            for ((a, b), f) in self.sides() {
                for (i, j) in [(a as usize, b as usize), (b as usize, a as usize)] {
                    sum[i] += self.points[j];
                    count[i] += 1.0;
                    if f.len() == 1 {
                        rim[i] += self.points[j];
                        rims[i] += 1.0;
                    }
                }
            }
            for i in 0..n {
                let p = self.points[i];
                if rims[i] > 0.0 {
                    if (rims[i] - 2.0).abs() < 0.1 {
                        let wanted = p.lerp(rim[i] * 0.5, 0.4);
                        let q = onto(self.kept, onto(self.inside, wanted, self.step), self.step);
                        // Un coin de la coupe reste un coin.
                        if q.distance(wanted) < 0.3 * self.step {
                            self.points[i] = q;
                        }
                    }
                } else if count[i] > 0.0 {
                    self.points[i] = onto(self.inside, p.lerp(sum[i] / count[i], 0.5), self.step);
                }
            }
        }
    }
}

/// Os d'un vêtement : ceux de la peau proche, adoucis de voisin en voisin.
fn lend(
    (body, points, field): (&Body, &[Vec3], &Field),
    sheet: (&[Vec3], &[[u32; 3]]),
    turns: usize,
) -> Vec<SkinVertex> {
    let mut all: Vec<BTreeMap<u32, f32>> = (sheet.0.iter())
        .map(|p| {
            let face =
                (field.closest(body, points, *p)).unwrap_or_else(|| body.closest(points, *p));
            let ids = body.faces[face as usize].map(|i| i as usize);
            let bary = nearest(*p, ids.map(|i| points[i])).1.to_array();
            let mut out = BTreeMap::new();
            for (i, share) in ids.iter().zip(bary) {
                let skin = &body.skin[*i];
                for (j, w) in skin.joints.iter().zip(skin.weights) {
                    if w * share > 0.0 {
                        *out.entry(*j).or_insert(0.0) += w * share;
                    }
                }
            }
            out
        })
        .collect();
    let mut near = vec![Vec::new(); sheet.0.len()];
    for f in sheet.1 {
        for c in 0..3 {
            near[f[c] as usize].push(f[(c + 1) % 3]);
        }
    }
    for _ in 0..turns {
        all = (all.iter().zip(&near))
            .map(|(own, near)| {
                let mut out = own.clone();
                for j in near {
                    for (joint, w) in &all[*j as usize] {
                        *out.entry(*joint).or_insert(0.0) += w / near.len() as f32;
                    }
                }
                out.values_mut().for_each(|w| *w *= 0.5);
                out
            })
            .collect();
    }
    all.into_iter()
        .map(|parts| {
            let mut parts: Vec<(u32, f32)> = parts.into_iter().collect();
            parts.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            parts.resize(4, (0, 0.0));
            let sum: f32 = parts.iter().map(|p| p.1).sum::<f32>().max(1e-9);
            SkinVertex {
                joints: [0, 1, 2, 3].map(|k| parts[k].0),
                weights: [0, 1, 2, 3].map(|k| parts[k].1 / sum),
            }
        })
        .collect()
}

/// Taille les vêtements `pieces` (de la peau vers l'extérieur) sur `man`. Chaque triangle est
/// partagé en quatre `splits` fois pour le maillage fin.
///
/// Les pièces suivent les os que donne [`Fitting::extend`].
///
/// # Errors
/// Vêtement ou étoffe inconnus, corps sur lequel la coupe n'a rien laissé.
pub fn tailor(
    man: &Mannequin,
    pieces: &[&Garment],
    splits: usize,
) -> Result<(Vec<Wear>, Fitting), ClothError> {
    let refused = |garment: &Garment, message: String| ClothError::Mesh {
        garment: garment.garment.clone(),
        message,
    };
    let body = &*man.body;
    // Os des bras et de la tête, que le tronc ne suit pas.
    let limbs: Vec<bool> = (man.joints.iter())
        .map(|j| {
            use BodyPart::{Forearm, Hand, Head, UpperArm};
            matches!(j.0, Some(UpperArm | Forearm | Hand | Head))
        })
        .collect();
    let trunk = |f: &[u32; 3]| {
        f.iter().all(|i| {
            let s = &body.skin[*i as usize];
            let limb: f32 = (s.joints.iter().zip(s.weights))
                .filter(|(j, _)| limbs.get(**j as usize) == Some(&true))
                .map(|(_, w)| w)
                .sum();
            limb < 0.5
        })
    };
    let stands = man.stands();
    let cape = |info: &GarmentInfo| usize::from(info.covers == Covers::Back);
    let mut fields: [Option<[Field; 2]>; 2] = [None, None];
    for piece in pieces {
        let k = cape(piece.info().map_err(|e| refused(piece, e))?);
        if fields[k].is_none() {
            let points = &stands[k].points;
            fields[k] = Some([
                Field::new(&body.faces, points, GRID, |_| true),
                Field::new(&body.faces, points, GRID, trunk),
            ]);
        }
    }
    let mut out: Vec<Wear> = Vec::new();
    let mut drafts: Vec<(usize, Draft)> = Vec::new();
    for piece in pieces {
        let info = piece.info().map_err(|e| refused(piece, e))?;
        let fabric = piece.cloth().map_err(|e| refused(piece, e))?;
        let k = cape(info);
        let Some([whole, trunk_field]) = &fields[k] else {
            continue;
        };
        let stand = &stands[k];
        let mut pattern = pattern(info.name);
        pattern.sleeve *= piece.length;
        pattern.hem *= if pattern.hem < 0.0 { piece.length } else { 1.0 };
        // Une manche ou une jambe s'arrête avant la main ou le pied.
        pattern.sleeve = pattern.sleeve.min(1.02);
        pattern.hem = pattern.hem.max(-1.0);
        let (u, hips) = (man.unit, man.hips);
        let leg = stand.legs[0].length;
        let thigh = stand.legs[0].root.y;
        let waist = hips.y + 0.055 * u;
        let draft = Draft {
            name: info.name,
            covers: info.covers,
            ease: (0.006 + (pattern.ease - 0.006) * piece.ease) * u,
            man,
            stand,
            whole,
            trunk: trunk_field,
            low: if info.covers == Covers::Bottom && pattern.flare == 0.0 {
                0.0
            } else {
                thigh + pattern.hem * leg
            },
            waist,
            drop: match info.covers {
                Covers::Bottom if pattern.flare == 0.0 => f32::MIN,
                Covers::Bottom => thigh - 0.02 * u,
                Covers::Whole => thigh,
                Covers::Top => hips.y + 0.62 * (man.neck.y - hips.y),
                Covers::Back => stand.arms[0].root.y - 0.06 * u,
            },
            pattern,
        };
        let mut draft = draft;
        if info.covers == Covers::Back {
            // Par-dessus tout le reste, taillé dans une autre pose.
            let below = drafts.iter().map(|(_, d)| d.ease).fold(0.0, f32::max);
            draft.ease = draft.ease.max(below + 0.015);
        }
        drafts.push((k, draft));
        let Some((_, draft)) = drafts.last() else {
            continue;
        };
        // Toute pièce passe par-dessus celles du dessous.
        let inside = |p: Vec3| {
            let mut own = draft.inside(p);
            let mut gap = 0.0;
            for (j, under) in drafts[..drafts.len() - 1].iter().rev() {
                gap += BETWEEN;
                if *j == k && (under.covers != Covers::Bottom || p.y < under.waist) {
                    own = own.min(under.inside(p) - gap);
                }
            }
            own
        };
        let kept = |p: Vec3| draft.kept(p);
        let (low, size) = (whole.low, whole.size);
        let far = Vec3::from_array(size.map(|n| (n - 1) as f32)) * GRID;
        let spread = Vec3::new(1.0, 0.0, 1.0) * draft.pattern.flare * leg;
        let mut sheet = Sheet::new(
            (low - spread, low + far + spread),
            GRID,
            &inside as &dyn Fn(Vec3) -> f32,
            &kept,
        );
        sheet.rough_cut();
        sheet.relax(8);
        sheet.cut();
        sheet.one_piece();
        sheet.collapse();
        sheet.relax(24);
        sheet.collapse();
        sheet.relax(8);
        sheet.collapse();
        sheet.trim();
        sheet.collapse();
        sheet.one_piece();
        if sheet.faces.len() < 50 {
            return Err(refused(
                piece,
                "la coupe n'a presque rien laissé : le corps est trop petit ou trop ouvert"
                    .to_owned(),
            ));
        }
        let mut rim = vec![false; sheet.points.len()];
        for ((a, b), f) in sheet.sides() {
            if f.len() == 1 {
                rim[a as usize] = true;
                rim[b as usize] = true;
            }
        }
        let shape = Shape::new(
            draft.name,
            fabric,
            &sheet.points,
            &sheet.faces,
            |k| {
                let f = sheet.faces[k];
                let middle = f.iter().map(|i| sheet.points[*i as usize]).sum::<Vec3>() / 3.0;
                // Ourlets et cols sont cousus en double.
                let double = f.iter().filter(|i| rim[**i as usize]).count() >= 2;
                (
                    Cut::Along(draft.warp(middle)),
                    if double { 2.0 } else { 1.0 },
                )
            },
            splits,
            |p| draft.held(p),
        )?;
        let leading = if info.covers == Covers::Back || draft.pattern.flare > 0.0 {
            trunk_field
        } else {
            whole
        };
        // Une jupe et une cape se partagent entre les deux côtés du corps.
        let turns = if draft.pattern.flare > 0.0 { 24 } else { 3 } << splits;
        let faces: Vec<[u32; 3]> = shape.finest().panels.iter().map(|p| p.corners).collect();
        let mut skin = lend((body, &stand.points, leading), (&shape.rest, &faces), turns);
        let first = ((k + 1) * man.joints.len()) as u32;
        for s in &mut skin {
            s.joints = s.joints.map(|j| j + first);
        }
        let starts = (shape.rest.iter())
            .map(|p| {
                (whole.closest(body, &stand.points, *p))
                    .unwrap_or_else(|| body.closest(&stand.points, *p))
            })
            .collect();
        out.push(Wear {
            shape: Arc::new(shape),
            skin: Arc::new(skin),
            starts: Arc::new(starts),
            under: out.len().checked_sub(1),
        });
    }
    let first = usize::from(fields[1].is_some());
    Ok((out, Fitting::new(man, &stands, first)))
}
