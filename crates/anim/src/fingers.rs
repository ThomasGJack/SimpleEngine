//! Doigts articulés (phase 201) : os reconnus sur le squelette, forme de la main relevée sur sa
//! peau, limites humaines, et pose des doigts.
//!
//! Tout est donné dans le **repère de la main** ([`se_ecs::BoneSocket`]) : origine au creux de la
//! paume, +Y du côté du pouce, −Z vers le bout des doigts. La paume regarde vers −X à droite et
//! vers +X à gauche.
//!
//! Une [`Posture`] ne dit que des angles comptés depuis la main au repos : la même posture
//! convient à toutes les mains, y compris à celles d'un modèle Mixamo.

use std::sync::OnceLock;

use glam::{Affine3A, Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::body::{Arm, Rig, position, rotation};
use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

/// Doigts, du pouce à l'auriculaire : noms des os du moteur (`index1.D`, `index2.D`, `index3.D`).
pub const FINGERS: [&str; 5] = ["pouce", "index", "majeur", "annulaire", "auriculaire"];
/// Mêmes doigts chez Mixamo (`RightHandIndex1`).
const MIXAMO: [&str; 5] = ["Thumb", "Index", "Middle", "Ring", "Pinky"];

/// Billes le long d'une phalange.
const BEADS: usize = 5;
/// Petites billes ajoutées au plus à chaque phalange.
const EXTRA_BEADS: usize = 6;
/// Rayon des billes qui portent la paume (m).
const PALM_BEAD: f32 = 0.008;
/// Côté des cases où la paume est relevée (m).
const PALM_CELL: f32 = 0.012;

/// Angles d'une main (radians), depuis sa pose de repos. Pour chaque doigt : écartement (pour le
/// pouce : opposition, il passe devant la paume), puis flexion de ses trois articulations.
pub type Posture = [[f32; 4]; 5];

/// Bille de chair : la peau d'un doigt suit la surface de quelques billes alignées.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bead {
    /// Centre.
    pub at: Vec3,
    /// Rayon (m).
    pub radius: f32,
}

/// Un doigt au repos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Digit {
    /// Trois articulations, puis le bout.
    pub joints: [Vec3; 4],
    /// Axe des trois flexions.
    pub flex: Vec3,
    /// Axe de l'écartement (opposition pour le pouce).
    pub spread: Vec3,
    /// Butées de chaque angle de la [`Posture`], repos déduit (radians).
    pub range: [[f32; 2]; 4],
    /// Billes de chaque phalange.
    pub beads: [Vec<Bead>; 3],
}

/// Forme d'une main, à l'échelle 1 du modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandShape {
    /// Main droite.
    pub right: bool,
    /// Direction que regarde la paume.
    pub palm_normal: Vec3,
    /// Doigts, du pouce à l'auriculaire.
    pub digits: [Digit; 5],
    /// Billes de la paume, sous la peau.
    pub palm: Vec<Bead>,
}

/// Main d'un squelette : ses os et sa forme.
#[derive(Debug, Clone, PartialEq)]
pub struct Hand {
    /// Os de la main.
    pub bone: usize,
    /// Os des doigts, trois chacun.
    pub fingers: [[usize; 3]; 5],
    /// Forme relevée sur la peau.
    pub shape: HandShape,
}

/// Posture d'une prise envoyée ([`se_ecs::HandGrip::fingers`]).
#[must_use]
pub fn posture_of(fingers: &[[i16; 4]; 5]) -> Posture {
    fingers.map(|f| f.map(|a| (f32::from(a) * 0.1).to_radians()))
}

/// Angles d'une posture, prêts à envoyer (dixièmes de degré).
#[must_use]
pub fn encode(posture: &Posture) -> [[i16; 4]; 5] {
    posture.map(|f| f.map(|a| (a.to_degrees() * 10.0).round() as i16))
}

fn deg(low: f32, high: f32) -> [f32; 2] {
    [low.to_radians(), high.to_radians()]
}

/// Amplitude du doigt `f`, comptée depuis un doigt droit : écartement, puis trois flexions.
///
/// Flexions : moyennes de sept études (PMC4372184, tableau 3) : pouce 49, 61 et 81° ; index 80,
/// 104 et 68° ; majeur 85, 107 et 70° ; annulaire 87, 107 et 66° ; auriculaire 86, 104 et 69°.
/// Écartement, extension et opposition : choix du moteur.
fn human_range(f: usize) -> [[f32; 2]; 4] {
    match f {
        0 => [
            deg(-10.0, 70.0),
            deg(-15.0, 49.0),
            deg(-10.0, 61.0),
            deg(-15.0, 81.0),
        ],
        1 => [
            deg(-15.0, 15.0),
            deg(-20.0, 80.0),
            deg(0.0, 104.0),
            deg(-5.0, 68.0),
        ],
        2 => [
            deg(-12.0, 12.0),
            deg(-20.0, 85.0),
            deg(0.0, 107.0),
            deg(-5.0, 70.0),
        ],
        3 => [
            deg(-12.0, 12.0),
            deg(-20.0, 87.0),
            deg(0.0, 107.0),
            deg(-5.0, 66.0),
        ],
        _ => [
            deg(-18.0, 18.0),
            deg(-20.0, 86.0),
            deg(0.0, 104.0),
            deg(-5.0, 69.0),
        ],
    }
}

impl HandShape {
    /// Main droite ou gauche d'un homme de 1,78 m (corps de référence), pour les modèles dont
    /// les doigts ne sont pas articulés.
    #[must_use]
    pub fn standard(right: bool) -> &'static Self {
        static HANDS: OnceLock<[HandShape; 2]> = OnceLock::new();
        let hands = HANDS.get_or_init(|| {
            let read: Option<[HandShape; 2]> =
                serde_json::from_str(include_str!("../data/mains.json")).ok();
            read.unwrap_or_else(|| [Self::plain(true), Self::plain(false)])
        });
        &hands[usize::from(!right)]
    }

    /// Main schématique, si le relevé embarqué était illisible.
    fn plain(right: bool) -> Self {
        let palm_normal = if right { Vec3::NEG_X } else { Vec3::X };
        let digit = |f: usize| {
            let y = 0.03 - 0.02 * f as f32;
            let joints = [0.0, 0.03, 0.055, 0.08].map(|z| Vec3::new(0.0, y, -0.04 - z));
            Digit {
                joints,
                flex: Vec3::NEG_Z.cross(palm_normal),
                spread: palm_normal,
                range: human_range(f),
                beads: [0, 1, 2].map(|k: usize| {
                    vec![Bead {
                        at: joints[k].midpoint(joints[k + 1]),
                        radius: 0.008,
                    }]
                }),
            }
        };
        Self {
            right,
            palm_normal,
            digits: [0, 1, 2, 3, 4].map(digit),
            palm: Vec::new(),
        }
    }

    /// Angles ramenés dans les limites humaines.
    #[must_use]
    pub fn clamp(&self, posture: &Posture) -> Posture {
        let mut out = *posture;
        for (digit, angles) in self.digits.iter().zip(&mut out) {
            for (angle, [low, high]) in angles.iter_mut().zip(digit.range) {
                *angle = angle.clamp(low, high);
            }
        }
        out
    }

    /// Déplacement de chaque phalange du doigt `f`, depuis le repos.
    #[must_use]
    pub fn place(&self, f: usize, angles: &[f32; 4]) -> [Affine3A; 3] {
        let digit = &self.digits[f];
        let about = |at: Vec3, turn: Quat| {
            Affine3A::from_translation(at)
                * Affine3A::from_quat(turn)
                * Affine3A::from_translation(-at)
        };
        let [spread, a, b, c] = *angles;
        let flex = |angle: f32| Quat::from_axis_angle(digit.flex, angle);
        let first = about(
            digit.joints[0],
            Quat::from_axis_angle(digit.spread, spread) * flex(a),
        );
        let second = first * about(digit.joints[1], flex(b));
        let third = second * about(digit.joints[2], flex(c));
        [first, second, third]
    }

    /// Billes du doigt `f` dans la posture `angles`, phalange par phalange.
    pub fn beads(&self, f: usize, angles: &[f32; 4]) -> impl Iterator<Item = (usize, Bead)> + '_ {
        let places = self.place(f, angles);
        self.digits[f]
            .beads
            .iter()
            .enumerate()
            .flat_map(move |(k, beads)| {
                beads.iter().map(move |b| {
                    let bead = Bead {
                        at: places[k].transform_point3(b.at),
                        radius: b.radius,
                    };
                    (k, bead)
                })
            })
    }

    /// Centre de la pulpe du doigt `f` (surface qui pince) et direction qu'elle regarde.
    #[must_use]
    pub fn pad(&self, f: usize, angles: &[f32; 4]) -> (Vec3, Vec3) {
        let digit = &self.digits[f];
        let last = self.place(f, angles)[2];
        let beads = &digit.beads[2];
        let bead = beads
            .get(beads.len().min(BEADS) * 3 / 5)
            .copied()
            .unwrap_or(Bead {
                at: digit.joints[2].midpoint(digit.joints[3]),
                radius: 0.007,
            });
        let along = (digit.joints[3] - digit.joints[2]).normalize_or(Vec3::NEG_Z);
        let facing = digit.flex.cross(along).normalize_or(self.palm_normal);
        (
            last.transform_point3(bead.at + facing * bead.radius),
            last.transform_vector3(facing),
        )
    }
}

/// Os d'un doigt : trois phalanges et, s'il existe, le bout.
fn chain(skeleton: &Skeleton, hand: usize, f: usize) -> Option<([usize; 3], Option<usize>)> {
    let below = |mut i: usize| {
        while let Some(p) = skeleton.nodes.get(i).and_then(|n| n.parent) {
            if p == hand {
                return true;
            }
            i = p;
        }
        false
    };
    let find = |k: usize| {
        let own = format!("{}{k}", FINGERS[f]);
        let other = format!("{}{k}", MIXAMO[f]);
        skeleton.nodes.iter().enumerate().position(|(i, n)| {
            let named = n.name.split('.').next() == Some(own.as_str()) || {
                let name = crate::retarget::normalize_bone_name(&n.name);
                name.contains("Hand") && name.ends_with(other.as_str())
            };
            named && below(i)
        })
    };
    let bones = [find(1)?, find(2)?, find(3)?];
    let linked = |child: usize, parent: usize| skeleton.nodes[child].parent == Some(parent);
    (linked(bones[1], bones[0]) && linked(bones[2], bones[1])).then(|| (bones, find(4)))
}

/// Cercle passant au mieux par `points` (moindres carrés algébriques) : centre et rayon.
fn circle(points: &[Vec2]) -> Option<(Vec2, f32)> {
    if points.len() < 6 {
        return None;
    }
    let count = points.len() as f32;
    let mean = points.iter().copied().sum::<Vec2>() / count;
    let (mut xx, mut xy, mut yy, mut xr, mut yr) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in points {
        let d = *p - mean;
        let r = d.length_squared();
        xx += d.x * d.x;
        xy += d.x * d.y;
        yy += d.y * d.y;
        xr += d.x * r;
        yr += d.y * r;
    }
    let det = xx * yy - xy * xy;
    if det.abs() < 1e-3 * (xx + yy).powi(2) {
        return None;
    }
    let shift = Vec2::new(xr * yy - yr * xy, yr * xx - xr * xy) / (2.0 * det);
    let radius = (shift.length_squared() + (xx + yy) / count).sqrt();
    Some((mean + shift, radius))
}

/// Billes d'une phalange de `from` à `to`, d'après les points de peau qu'elle porte. `tip` : la
/// peau s'arrête au bout du doigt.
fn fit_beads(from: Vec3, to: Vec3, tip: bool, skin: &[Vec3]) -> Vec<Bead> {
    let axis = to - from;
    let length = axis.length();
    let Some(along) = axis.try_normalize() else {
        return Vec::new();
    };
    let (u, v) = along.any_orthonormal_pair();
    let flat = |p: Vec3| Vec2::new((p - from).dot(u), (p - from).dot(v));
    let reach = skin
        .iter()
        .map(|p| (*p - from).dot(along))
        .fold(length, f32::max);
    let end = if tip { reach } else { length };
    let mut beads: Vec<Bead> = Vec::with_capacity(BEADS);
    for i in 0..BEADS {
        let part = (i as f32 + 0.5) / BEADS as f32;
        let mut z = end * part;
        let window = end / BEADS as f32;
        let near: Vec<Vec2> = skin
            .iter()
            .filter(|p| ((**p - from).dot(along) - z).abs() < window)
            .map(|p| flat(*p))
            .collect();
        let before = beads.last().copied();
        let fitted =
            circle(&near).filter(|(c, r)| c.length() < 0.012 && (0.004..0.018).contains(r));
        let (mut center, mut radius) = fitted
            .or_else(|| before.map(|b| (flat(b.at), b.radius)))
            .unwrap_or((Vec2::ZERO, 0.008));
        if let Some(before) = before.filter(|_| tip && z + radius > end) {
            // Le bout est arrondi : la dernière bille s'arrête là où finit la peau.
            radius = radius.min(before.radius);
            center = center.lerp(flat(before.at), 0.5);
            z = end - radius;
        }
        beads.push(Bead {
            at: from + along * z + u * center.x + v * center.y,
            radius,
        });
    }
    beads
}

/// Petites billes là où la peau dépasse des premières, du côté qui saisit : un bout de doigt est
/// plus large que haut.
fn round_out(beads: &mut Vec<Bead>, facing: Vec3, skin: &[Vec3]) {
    let core = beads.len();
    // D'abord, aucune bille ne dépasse de la pulpe.
    for b in beads.iter_mut() {
        let level = |p: Vec3| (p - b.at).dot(facing);
        let pulp = skin
            .iter()
            .filter(|p| (**p - b.at - facing * level(**p)).length() < 0.0045 && level(**p) > 0.0)
            .map(|p| level(*p))
            .fold(f32::NAN, f32::max);
        if pulp.is_finite() && b.radius > pulp + 0.0003 {
            b.at -= facing * (b.radius - pulp - 0.0003);
        }
    }
    let out = |beads: &[Bead], p: Vec3| {
        beads
            .iter()
            .map(|b| p.distance(b.at) - b.radius)
            .fold(f32::INFINITY, f32::min)
    };
    for _ in 0..EXTRA_BEADS {
        let worst = skin
            .iter()
            .filter_map(|p| {
                let near = beads[..core]
                    .iter()
                    .min_by(|a, b| a.at.distance(*p).total_cmp(&b.at.distance(*p)))?;
                let away = (*p - near.at).try_normalize()?;
                (away.dot(facing) > -0.8).then(|| (out(beads, *p), *p, away))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, p, away)) = worst.filter(|w| (0.0007..0.008).contains(&w.0)) else {
            break;
        };
        beads.push(Bead {
            at: p - away * 0.004,
            radius: 0.004,
        });
    }
}

/// Billes sous la peau de la paume : la peau la plus en avant de chaque case.
fn fit_palm(normal: Vec3, skin: &[Vec3]) -> Vec<Bead> {
    let mut cells: std::collections::BTreeMap<(i32, i32), Vec3> = std::collections::BTreeMap::new();
    for p in skin {
        let key = (
            (p.y / PALM_CELL).round() as i32,
            (p.z / PALM_CELL).round() as i32,
        );
        let kept = cells.entry(key).or_insert(*p);
        if p.dot(normal) > kept.dot(normal) {
            *kept = *p;
        }
    }
    cells
        .into_values()
        .filter(|p| p.dot(normal) > 0.0)
        .map(|p| Bead {
            at: p - normal * PALM_BEAD,
            radius: PALM_BEAD,
        })
        .collect()
}

/// Mains articulées d'un squelette (droite, gauche). `skin` : points de peau au repos, avec l'os
/// qui les porte.
pub(crate) fn measure(skeleton: &Skeleton, skin: &[(Vec3, usize)]) -> [Option<Hand>; 2] {
    let rig = Rig::new(skeleton);
    [true, false].map(|right| {
        let arm = rig.arms[usize::from(!right)]?;
        measure_hand(skeleton, &rig, &arm, right, skin)
    })
}

fn measure_hand(
    skeleton: &Skeleton,
    rig: &Rig,
    arm: &Arm,
    right: bool,
    skin: &[(Vec3, usize)],
) -> Option<Hand> {
    let bone = arm.chain[2];
    let mut fingers = [[0; 3]; 5];
    let mut tips = [None; 5];
    for f in 0..5 {
        (fingers[f], tips[f]) = chain(skeleton, bone, f)?;
    }
    let axes = rotation(&rig.rest[bone]) * arm.grip;
    let origin = position(&rig.rest[bone]) + axes * Vec3::NEG_Z * arm.palm;
    let into = |p: Vec3| axes.inverse() * (p - origin);
    let joint = |i: usize| into(position(&rig.rest[i]));
    let carried = |i: usize| -> Vec<Vec3> {
        skin.iter()
            .filter(|(_, b)| *b == i)
            .map(|(p, _)| into(*p))
            .collect()
    };
    let palm_normal = if right { Vec3::NEG_X } else { Vec3::X };
    let wrist = joint(bone);
    let mut digits = Vec::with_capacity(5);
    for f in 0..5 {
        let at = fingers[f].map(joint);
        let last = (at[2] - at[1]).try_normalize()?;
        let own = carried(fingers[f][2]);
        let reach = own
            .iter()
            .map(|p| (*p - at[2]).dot(last))
            .fold(f32::NAN, f32::max);
        let tip = tips[f].map(joint).unwrap_or_else(|| {
            at[2]
                + last
                    * if reach.is_finite() {
                        reach
                    } else {
                        (at[2] - at[1]).length()
                    }
        });
        let joints = [at[0], at[1], at[2], tip];
        let step = |k: usize| (joints[k + 1] - joints[k]).normalize_or(last);
        // Un doigt se plie dans le plan de sa courbure au repos ; presque droit, vers la paume.
        let curl = step(0).cross(step(2));
        let toward = step(0).cross(palm_normal).normalize_or_zero();
        let flex = if f == 0 {
            // Le pouce se plie en travers de la paume, pas vers elle.
            let across = step(0).cross(Vec3::NEG_Y + palm_normal * 0.35);
            (curl * 2.0 + across.normalize_or_zero()).try_normalize()?
        } else {
            (curl + toward).try_normalize()?
        };
        let before = if f == 0 {
            step(0)
        } else {
            (joints[0] - wrist).normalize_or(step(0))
        };
        let bend = |a: Vec3, b: Vec3| {
            let (a, b) = (a - flex * a.dot(flex), b - flex * b.dot(flex));
            a.cross(b).dot(flex).atan2(a.dot(b))
        };
        let rest = [
            0.0,
            bend(before, step(0)),
            bend(step(0), step(1)),
            bend(step(1), step(2)),
        ];
        let mut range = human_range(f);
        for (r, rest) in range.iter_mut().zip(rest) {
            // La pose de repos est toujours permise.
            *r = [(r[0] - rest).min(0.0), (r[1] - rest).max(0.0)];
        }
        let spread = if f == 0 {
            // Opposition : le pouce tourne autour de l'axe de la main, vers l'avant de la paume.
            if right { Vec3::Z } else { Vec3::NEG_Z }
        } else {
            palm_normal * if right { 1.0 } else { -1.0 }
        };
        let beads = [0, 1, 2].map(|k| {
            let skin = carried(fingers[f][k]);
            let mut beads = fit_beads(joints[k], joints[k + 1], k == 2, &skin);
            let facing = flex
                .cross(joints[k + 1] - joints[k])
                .normalize_or(palm_normal);
            round_out(&mut beads, facing, &skin);
            beads
        });
        digits.push(Digit {
            joints,
            flex,
            spread,
            range,
            beads,
        });
    }
    Some(Hand {
        bone,
        fingers,
        shape: HandShape {
            right,
            palm_normal,
            digits: digits.try_into().ok()?,
            palm: fit_palm(palm_normal, &carried(bone)),
        },
    })
}

/// Squelette au repos dont une main prend `posture` : place de chaque os, et repère de la main
/// ([`se_ecs::BoneSocket`]). Pour vérifier une prise sur la vraie peau.
#[must_use]
pub fn posed(skeleton: &Skeleton, right: bool, posture: &Posture) -> Option<(Vec<Mat4>, Affine3A)> {
    let rig = Rig::new(skeleton);
    let arm = rig.arms[usize::from(!right)]?;
    let mut pose = LocalPose::rest(skeleton);
    if let Some(hand) = &skeleton.hands[usize::from(!right)] {
        apply(skeleton, &mut pose, hand, arm.grip, &rig.rest, posture, 1.0);
    }
    let globals = pose.globals(skeleton, Mat4::IDENTITY);
    let bone = &globals[arm.chain[2]];
    let axes = rotation(bone) * arm.grip;
    let at = position(bone) + axes * Vec3::NEG_Z * arm.palm;
    Some((globals, Affine3A::from_rotation_translation(axes, at)))
}

/// Pose les doigts de `hand` dans la posture `posture`. `part` : 0 garde l'animation, 1 donne la
/// posture entière.
pub(crate) fn apply(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    hand: &Hand,
    grip: Quat,
    rest: &[Mat4],
    posture: &Posture,
    part: f32,
) {
    let own = rotation(&rest[hand.bone]).inverse();
    for (f, bones) in hand.fingers.iter().enumerate() {
        let places = hand.shape.place(f, &posture[f]);
        let mut above = Quat::IDENTITY;
        // Un os peut s'intercaler entre la main et le doigt : il garde sa pose de repos.
        if let Some(p) = skeleton.nodes[bones[0]].parent {
            above = own * rotation(&rest[p]);
        }
        for (k, &bone) in bones.iter().enumerate() {
            let turn = Quat::from_mat3a(&places[k].matrix3);
            let to = (grip * turn * grip.inverse() * own * rotation(&rest[bone])).normalize();
            if let Some(n) = pose.nodes.get_mut(bone) {
                let posed = (above.inverse() * to).normalize();
                n.rotation = n.rotation.slerp(posed, part);
            }
            above = to;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference() -> Skeleton {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/models/corps_reference.glb"
        );
        crate::skeleton::load_skeleton_glb(std::path::Path::new(path)).unwrap()
    }

    /// Le relevé embarqué suit le corps de référence. `SE_MAINS_ECRIRE=1` le régénère.
    #[test]
    fn standard_hands_are_those_of_the_reference_body() {
        let hands = reference()
            .hands
            .map(|h| h.expect("main articulée").shape.clone());
        if std::env::var_os("SE_MAINS_ECRIRE").is_some() {
            let round = serde_json::to_value(&hands).unwrap();
            fn cut(v: &mut serde_json::Value) {
                match v {
                    serde_json::Value::Number(n) => {
                        let x = (n.as_f64().unwrap() * 1e5).round() / 1e5;
                        *v = serde_json::json!(x);
                    }
                    serde_json::Value::Array(a) => a.iter_mut().for_each(cut),
                    serde_json::Value::Object(o) => o.values_mut().for_each(cut),
                    _ => {}
                }
            }
            let mut round = round;
            cut(&mut round);
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/mains.json");
            std::fs::write(path, round.to_string() + "\n").unwrap();
            return;
        }
        for hand in &hands {
            let kept = HandShape::standard(hand.right);
            assert_eq!(kept.palm.len(), hand.palm.len());
            for (a, b) in kept.digits.iter().zip(&hand.digits) {
                for (a, b) in a.beads.iter().flatten().zip(b.beads.iter().flatten()) {
                    assert!(a.at.distance(b.at) < 1e-4 && (a.radius - b.radius).abs() < 1e-4);
                }
            }
        }
    }

    /// Une main humaine : doigts de 6 à 12 cm, pulpes de 5 à 12 mm de rayon, symétrique.
    #[test]
    fn measured_hands_are_human() {
        let hands = reference().hands.map(|h| h.expect("main articulée"));
        for hand in &hands {
            for (f, digit) in hand.shape.digits.iter().enumerate() {
                let length: f32 = digit.joints.windows(2).map(|w| w[0].distance(w[1])).sum();
                assert!(
                    (0.055..0.135).contains(&length),
                    "{} : {length}",
                    FINGERS[f]
                );
                for b in digit.beads.iter().flatten() {
                    assert!((0.004..0.019).contains(&b.radius), "{} : {b:?}", FINGERS[f]);
                }
            }
            assert!(hand.shape.palm.len() > 20);
        }
        for (r, l) in hands[0].shape.digits.iter().zip(&hands[1].shape.digits) {
            for (r, l) in r.joints.iter().zip(&l.joints) {
                assert!(
                    (*r - *l * Vec3::new(-1.0, 1.0, 1.0)).length() < 2e-3,
                    "{r} {l}"
                );
            }
        }
    }

    /// Fermer le poing amène les pulpes vers la paume, main droite comme main gauche.
    #[test]
    fn closing_brings_the_pads_to_the_palm() {
        for hand in reference().hands.map(|h| h.expect("main articulée")) {
            let shape = &hand.shape;
            let mut fist = Posture::default();
            for f in &mut fist[1..] {
                *f = [0.0, 1.2, 1.4, 0.8];
            }
            let fist = shape.clamp(&fist);
            for f in 1..5 {
                let open = shape.pad(f, &[0.0; 4]).0;
                let closed = shape.pad(f, &fist[f]).0;
                assert!(open.z < -0.05, "doigt vers −Z au repos : {open}");
                assert!(
                    closed.length() < 0.05,
                    "pulpe de {} à {closed} de la paume",
                    FINGERS[f]
                );
            }
        }
    }

    /// Les os posés suivent exactement les phalanges calculées.
    #[test]
    fn posed_bones_follow_the_posture() {
        let skeleton = reference();
        let rig = Rig::new(&skeleton);
        for (i, hand) in skeleton.hands.iter().flatten().enumerate() {
            let arm = rig.arms[i].unwrap();
            let posture = hand.shape.clamp(&[[0.2, 0.7, 0.9, 0.5]; 5]);
            let mut pose = LocalPose::rest(&skeleton);
            apply(
                &skeleton, &mut pose, hand, arm.grip, &rig.rest, &posture, 1.0,
            );
            let globals = pose.globals(&skeleton, Mat4::IDENTITY);
            let axes = rotation(&globals[hand.bone]) * arm.grip;
            let origin = position(&globals[hand.bone]) + axes * Vec3::NEG_Z * arm.palm;
            for f in 0..5 {
                let places = hand.shape.place(f, &posture[f]);
                for k in 0..3 {
                    let wanted = places[k].transform_point3(hand.shape.digits[f].joints[k]);
                    let got = axes.inverse() * (position(&globals[hand.fingers[f][k]]) - origin);
                    assert!(wanted.distance(got) < 1e-4, "{f} {k} : {wanted} {got}");
                }
            }
        }
    }
}
