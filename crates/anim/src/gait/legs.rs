//! Jambes d'un squelette vues par la marche : os, longueurs, et points de la semelle qui
//! touchent le sol (talon, avant du pied).

use glam::{Mat3, Mat4, Quat, Vec3};

use crate::body::{position, rotation};
use crate::foot_ik::legs;
use crate::pose::LocalPose;
use crate::retarget::{normalize_bone_name, standard_name};
use crate::skeleton::Skeleton;

/// Longueur de jambe (de la hanche au sol, semelle comprise, m) de la personne de référence.
pub const REFERENCE_LEG: f32 = 0.923;

/// Une jambe.
#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    /// Cuisse, tibia, pied.
    pub chain: [usize; 3],
    /// Os des orteils, s'il y en a un.
    pub toe: Option<usize>,
    /// Cheville au repos (repère du modèle).
    pub ankle: Vec3,
    /// Hanche au repos.
    pub hip: Vec3,
    /// Direction de la cuisse, puis du tibia, au repos.
    pub axes: [Vec3; 2],
    /// Rotation de la cuisse au repos.
    pub thigh_rest: Quat,
    /// Rotation du pied au repos.
    pub foot_rest: Quat,
    /// Rotation du tibia au repos.
    pub shank_rest: Quat,
    /// Longueurs de la cuisse et du tibia.
    pub bones: [f32; 2],
    /// Talon, au sol, depuis la cheville au repos.
    pub heel: Vec3,
    /// Point où le pied plie (tête des métatarses, sous l'os des orteils) ou, pour un pied
    /// rigide, bout de la semelle, depuis la cheville au repos.
    pub ball: Vec3,
    /// Bout de la semelle, depuis la cheville au repos ; suit les orteils s'ils ont un os.
    pub tip: Vec3,
    /// Rotation des orteils au repos.
    pub toe_rest: Quat,
}

/// Les deux jambes d'un personnage : la gauche, puis la droite.
#[derive(Debug, Clone, PartialEq)]
pub struct Walker {
    /// Jambe gauche, jambe droite (vraies gauche et droite du personnage).
    pub legs: [Leg; 2],
    /// Bassin (parent commun des cuisses).
    pub pelvis: usize,
    /// Torse, s'il est connu.
    pub torso: Option<usize>,
    /// Rotation du bassin au repos.
    pub pelvis_rest: Quat,
    /// Longueur de jambe, de la hanche au sol (m).
    pub leg: f32,
    /// Direction de l'avant du modèle.
    pub forward: Vec3,
}

/// Semelle mesurée sur le modèle : recul du talon et avancée du bout, depuis la cheville (m).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sole {
    /// Distance de la cheville au talon.
    pub back: f32,
    /// Distance de la cheville au bout de la semelle.
    pub front: f32,
}

/// Rotation qui amène un os de direction `from` à la direction `to`, l'axe du genou passant de
/// `rest_side` à `side`.
fn hinge(from: Vec3, to: Vec3, rest_side: Vec3, side: Vec3) -> Quat {
    let frame = |along: Vec3, side: Vec3| {
        let y = -along.normalize_or(Vec3::NEG_Y);
        let x = (side - y * side.dot(y)).normalize_or(y.any_orthonormal_vector());
        Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)))
    };
    frame(to, side) * frame(from, rest_side).inverse()
}

impl Leg {
    /// Rotation de la cuisse depuis le repos pour qu'elle suive `along`, genou d'axe `side`
    /// (vers la droite du personnage) ; `right` : cet axe au repos.
    pub(crate) fn thigh_turn(&self, along: Vec3, right: Vec3, side: Vec3) -> Quat {
        hinge(self.axes[0], along, right, side)
    }

    /// Comme [`Self::thigh_turn`], pour le tibia.
    pub(crate) fn shank_turn(&self, along: Vec3, right: Vec3, side: Vec3) -> Quat {
        hinge(self.axes[1], along, right, side)
    }
}

impl Walker {
    /// Jambes de `skeleton` ; `None` s'il n'a pas deux jambes reconnues. `sole` : semelle
    /// mesurée sur le modèle ([`sole_of_glb`]) ; sinon elle suit la longueur des jambes.
    #[must_use]
    pub fn of(skeleton: &Skeleton, sole: Option<Sole>) -> Option<Self> {
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let found = legs(skeleton, &[]);
        let [a, b] = found.as_slice() else {
            return None;
        };
        let toe = |ankle: usize| {
            skeleton.nodes.iter().position(|n| {
                n.parent == Some(ankle) && normalize_bone_name(&n.name).ends_with("ToeBase")
            })
        };
        let forward = if crate::joints::faces_back(skeleton, &rest) {
            Vec3::Z
        } else {
            Vec3::NEG_Z
        };
        let left = Vec3::Y.cross(forward);
        let make = |l: &crate::foot_ik::Leg| {
            let [hip, knee, ankle] = l.chain.map(|i| position(&rest[i]));
            let size = (hip.y / REFERENCE_LEG).max(1e-3);
            let toe = toe(l.chain[2]);
            let (back, front) = sole.map_or((0.05 * size, 0.18 * size), |s| (s.back, s.front));
            let under = |ahead: f32| forward * ahead - Vec3::Y * ankle.y;
            Leg {
                chain: l.chain,
                toe,
                ankle,
                hip,
                axes: [
                    (knee - hip).normalize_or(Vec3::NEG_Y),
                    (ankle - knee).normalize_or(Vec3::NEG_Y),
                ],
                thigh_rest: rotation(&rest[l.chain[0]]),
                foot_rest: rotation(&rest[l.chain[2]]),
                shank_rest: rotation(&rest[l.chain[1]]),
                bones: [(knee - hip).length(), (ankle - knee).length()],
                heel: under(-back),
                ball: toe.map_or(under(front), |t| {
                    let joint = position(&rest[t]) - ankle;
                    joint.with_y(-ankle.y)
                }),
                tip: under(front),
                toe_rest: toe.map_or(Quat::IDENTITY, |t| rotation(&rest[t])),
            }
        };
        let (a, b) = (make(a), make(b));
        let pelvis = skeleton.nodes.get(a.chain[0])?.parent?;
        let leg = (a.hip.y + b.hip.y) * 0.5;
        // Cuisse ou tibia écrasé (modèle abîmé, os confondus) : aucun genou à plier.
        let bends = |l: &Leg| l.bones.iter().all(|b| b.is_finite() && *b > 0.02 * leg);
        if !(leg >= 0.05 && leg.is_finite() && bends(&a) && bends(&b)) {
            return None;
        }
        let torso = skeleton
            .nodes
            .iter()
            .position(|n| n.name == "torse" || standard_name(&n.name) == Some("torse"));
        let legs = if a.hip.dot(left) >= b.hip.dot(left) {
            [a, b]
        } else {
            [b, a]
        };
        Some(Self {
            legs,
            pelvis,
            torso,
            pelvis_rest: rotation(&rest[pelvis]),
            leg,
            forward,
        })
    }

    /// Rapport à la personne de référence : longueurs à multiplier, durées par sa racine.
    #[must_use]
    pub fn size(&self) -> f32 {
        self.leg / REFERENCE_LEG
    }

    /// Talon, avant et bout du pied `side` (0 gauche, 1 droite) dans la pose `globals` d'une
    /// entité à l'échelle `scale`.
    #[must_use]
    pub fn sole_points(&self, side: usize, globals: &[Mat4], scale: f32) -> [Vec3; 3] {
        let leg = &self.legs[side];
        let Some(foot) = globals.get(leg.chain[2]) else {
            return [Vec3::ZERO; 3];
        };
        let turn = rotation(foot) * leg.foot_rest.inverse();
        let at = position(foot);
        let ball = at + turn * leg.ball * scale;
        let toes = leg
            .toe
            .and_then(|t| globals.get(t))
            .map_or(turn, |t| rotation(t) * leg.toe_rest.inverse());
        [
            at + turn * leg.heel * scale,
            ball,
            ball + toes * (leg.tip - leg.ball) * scale,
        ]
    }
}

/// Mesure la semelle d'un `.glb` : étendue, d'avant en arrière, des sommets du pied à moins de
/// 1 cm du sol dans la pose de repos. `None` si le modèle n'a pas de peau sur ses pieds.
///
/// # Errors
/// Texte lisible si le contenu n'est pas un glTF binaire valide.
pub fn sole_of_glb(bytes: &[u8], skeleton: &Skeleton) -> Result<Option<Sole>, String> {
    let Some(walker) = Walker::of(skeleton, None) else {
        return Ok(None);
    };
    let gltf = crate::glb::open_glb(bytes)?;
    let blob = gltf.blob.as_deref().unwrap_or(&[]);
    let buffer = |b: gltf::Buffer<'_>| match b.source() {
        gltf::buffer::Source::Bin => Some(blob),
        gltf::buffer::Source::Uri(_) => None,
    };
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    let mut low: Vec<(usize, Vec3)> = Vec::new();
    for node in gltf.nodes() {
        let (Some(mesh), Some(skin)) = (node.mesh(), node.skin()) else {
            continue;
        };
        let Some(data) = skeleton.skins.get(skin.index()) else {
            continue;
        };
        for primitive in mesh.primitives() {
            let reader = primitive.reader(buffer);
            let (Some(points), Some(joints), Some(weights)) = (
                reader.read_positions(),
                reader.read_joints(0),
                reader.read_weights(0),
            ) else {
                continue;
            };
            for ((p, j), w) in points.zip(joints.into_u16()).zip(weights.into_f32()) {
                let best = (0..4).max_by(|&a, &b| w[a].total_cmp(&w[b])).unwrap_or(0);
                let Some((&bone, bind)) = data
                    .joints
                    .get(usize::from(j[best]))
                    .zip(data.inverse_bind.get(usize::from(j[best])))
                else {
                    continue;
                };
                let side = walker
                    .legs
                    .iter()
                    .position(|l| l.chain[2] == bone || l.toe == Some(bone));
                if let (Some(side), Some(g)) = (side, rest.get(bone)) {
                    low.push((side, (*g * *bind).transform_point3(Vec3::from(p))));
                }
            }
        }
    }
    let mut spans = Vec::new();
    for (side, leg) in walker.legs.iter().enumerate() {
        let points = || low.iter().filter(move |(s, _)| *s == side).map(|(_, p)| *p);
        let floor = points().map(|p| p.y).fold(f32::INFINITY, f32::min);
        let ahead = |p: Vec3| (p - leg.ankle).dot(walker.forward);
        let on_ground = points()
            .filter(|p| p.y < floor + 0.01 * walker.size())
            .map(ahead);
        let (back, front) = on_ground.fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), x| {
            (a.min(x), b.max(x))
        });
        if back < -0.005 * walker.size() && front > 0.02 * walker.size() {
            spans.push((-back, front));
        }
    }
    let n = spans.len() as f32;
    Ok((!spans.is_empty()).then(|| Sole {
        back: spans.iter().map(|s| s.0).sum::<f32>() / n,
        front: spans.iter().map(|s| s.1).sum::<f32>() / n,
    }))
}
