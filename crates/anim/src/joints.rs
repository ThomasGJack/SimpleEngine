//! Phase 127 : articulations humaines d'un squelette, en angles lisibles.
//!
//! Angles d'un os par rapport à son parent, depuis la station debout, autour des axes du
//! personnage au repos (il regarde vers −Z) : X latéral, Y le long du corps, Z avant-arrière.
//! Flexion de la hanche, de l'épaule, du coude et relevé du pied : +X ; flexion du genou, du
//! tronc et du cou : −X. La flexion du poignet se fait autour de Z (paume contre la cuisse).
//!
//! Le ragdoll actif s'en sert pour ses butées et ses muscles, les tests et l'outil MCP
//! `body_state` pour vérifier qu'aucune articulation ne dépasse sa limite.

use glam::{Mat4, Quat, Vec3};

use crate::anatomy::{BodyPart, CARRYING, JointRange, LOADED_FOOT};
use crate::body::{position, rotation};
use crate::pose::LocalPose;
use crate::retarget::standard_name;
use crate::skeleton::Skeleton;

/// Amplitude maximale du bras en flexion dans la simulation (degrés) : au-delà, les trois
/// angles d'une épaule ne sont plus uniques.
const SHOULDER_MAX: f32 = 150.0;

/// Membre d'un os du moteur ou Mixamo.
#[must_use]
pub fn part_of(name: &str) -> Option<BodyPart> {
    BodyPart::of_bone(name).or_else(|| standard_name(name).and_then(BodyPart::of_bone))
}

/// Butées `[minimum, maximum]` (degrés) autour de X, Y et Z. `side` : 1 pour un membre du côté
/// +X (la droite du personnage), −1 de l'autre. `None` pour le bassin.
#[must_use]
pub fn joint_limits(part: BodyPart, side: f32) -> Option<[[f32; 2]; 3]> {
    let JointRange {
        flexion,
        extension,
        abduction,
        adduction,
        inward,
        outward,
    } = part.range()?;
    // Côté droit, puis miroir : Y et Z changent de sens.
    let sided = |r: [f32; 2]| if side >= 0.0 { r } else { [-r[1], -r[0]] };
    Some(match part {
        BodyPart::Pelvis => return None,
        BodyPart::Torso | BodyPart::Head => [
            [-flexion, extension],
            [-outward, inward],
            [-adduction, abduction],
        ],
        BodyPart::Shank => [[-flexion, 0.0], [0.0; 2], [0.0; 2]],
        BodyPart::Forearm => [[0.0, flexion], [0.0; 2], [0.0; 2]],
        BodyPart::Hand => [
            [-adduction, abduction],
            sided([-outward, inward]),
            sided([-flexion, extension]),
        ],
        BodyPart::UpperArm | BodyPart::Thigh | BodyPart::Foot => [
            [-extension, flexion.min(SHOULDER_MAX)],
            sided([-outward, inward]),
            sided([-adduction, abduction]),
        ],
    })
}

/// Butées d'une pose à juger. Le squelette d'un clip peut mettre la torsion de l'avant-bras
/// dans le coude plutôt que dans le poignet, et le coude a son angle de portage : la
/// simulation, elle, garde une charnière. Le poids du corps plie la cheville deux fois plus que
/// les muscles du pied en l'air, seuls à l'œuvre pendant une chute.
fn reading_limits(part: BodyPart, side: f32) -> Option<[[f32; 2]; 3]> {
    let mut limits = joint_limits(part, side)?;
    if part == BodyPart::Forearm {
        limits[1] = joint_limits(BodyPart::Hand, side)?[1];
        limits[2] = [-CARRYING, CARRYING];
    }
    if part == BodyPart::Foot {
        let (flexion, [inward, outward]) = LOADED_FOOT;
        limits[0][1] = flexion;
        limits[1] = if side >= 0.0 {
            [-outward, inward]
        } else {
            [-inward, outward]
        };
    }
    Some(limits)
}

/// Couple maximal (N·m, corps de 75 kg) des muscles pour tourner dans le sens positif puis
/// négatif, autour de X, Y et Z. La torsion et l'écartement n'ont pas de table : la moitié de
/// la flexion et la plus faible des deux valeurs (estimé).
#[must_use]
pub fn joint_strength(part: BodyPart) -> [[f32; 2]; 3] {
    let [flexion, extension] = part.strength();
    let weak = flexion.min(extension);
    let x = match part {
        BodyPart::Torso | BodyPart::Head | BodyPart::Shank => [extension, flexion],
        _ => [flexion, extension],
    };
    [x, [weak * 0.5; 2], [weak; 2]]
}

/// Angles (degrés) de `child` par rapport à `parent`, rotations comptées depuis le repos.
pub(crate) fn joint_angles(parent: Quat, child: Quat) -> Vec3 {
    let mut q = (parent.inverse() * child).normalize();
    if q.w < 0.0 {
        q = -q;
    }
    let angle = |c: f32| (2.0 * c.clamp(-1.0, 1.0).asin()).to_degrees();
    Vec3::new(angle(q.x), angle(q.y), angle(q.z))
}

/// Rotation (depuis le repos) dont les angles sont `angles`, ramenés dans `limits` ; `None` si
/// rien ne dépasse de plus de `slack` degrés.
pub(crate) fn clamp_joint(angles: Vec3, limits: [[f32; 2]; 3], slack: f32) -> Option<Quat> {
    let mut out = angles.to_array();
    let mut over = 0.0f32;
    for (a, [low, high]) in out.iter_mut().zip(limits) {
        let kept = a.clamp(low, high);
        over = over.max((*a - kept).abs());
        *a = kept;
    }
    if over <= slack {
        return None;
    }
    let v = Vec3::from(out.map(|a| (a.to_radians() * 0.5).sin()));
    Some(Quat::from_xyzw(v.x, v.y, v.z, (1.0 - v.length_squared()).max(0.0).sqrt()).normalize())
}

/// Une articulation à un instant.
#[derive(Debug, Clone, PartialEq)]
pub struct JointReading {
    /// Os porté par l'articulation.
    pub bone: String,
    /// Membre.
    pub part: BodyPart,
    /// Angles autour de X, Y et Z (degrés).
    pub angles: Vec3,
    /// Butées de chaque axe (degrés).
    pub limits: [[f32; 2]; 3],
}

impl JointReading {
    /// Dépassement de la butée la plus franchie (degrés), 0 si tout est dans les limites.
    #[must_use]
    pub fn excess(&self) -> f32 {
        self.limits
            .iter()
            .zip(self.angles.to_array())
            .map(|([low, high], a)| (low - a).max(a - high))
            .fold(0.0, f32::max)
    }
}

/// Passage du repos d'un modèle à la station debout du moteur.
struct Upright {
    /// Demi-tour d'un modèle qui regarde vers +Z.
    facing: Quat,
}

/// Le modèle regarde vers +Z au repos, comme ceux de Mixamo : ses orteils le disent ; sans
/// orteils, les noms de ses os. Les modèles du moteur regardent vers −Z.
pub(crate) fn faces_back(skeleton: &Skeleton, rest: &[Mat4]) -> bool {
    let ahead: f32 = skeleton
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| part_of(&n.name) == Some(BodyPart::Foot))
        .filter_map(|(i, _)| {
            let toe = skeleton
                .nodes
                .iter()
                .position(|n| n.parent == Some(i) && n.name.to_ascii_lowercase().contains("toe"))?;
            Some(position(&rest[toe]).z - position(&rest[i]).z)
        })
        .sum();
    if ahead.abs() > 1e-3 {
        ahead > 0.0
    } else {
        skeleton
            .nodes
            .iter()
            .any(|n| standard_name(&n.name) == Some("bassin"))
    }
}

fn upright(skeleton: &Skeleton, rest: &[Mat4]) -> Upright {
    Upright {
        facing: if faces_back(skeleton, rest) {
            Quat::from_rotation_y(std::f32::consts::PI)
        } else {
            Quat::IDENTITY
        },
    }
}

impl Upright {
    /// Un modèle au repos bras écartés (pose en T) : rotation des bras pendants à ce repos.
    fn standing(&self, skeleton: &Skeleton, rest: &[Mat4], node: usize) -> Quat {
        let part = part_of(&skeleton.nodes[node].name);
        if !matches!(
            part,
            Some(BodyPart::UpperArm | BodyPart::Forearm | BodyPart::Hand)
        ) {
            return Quat::IDENTITY;
        }
        let along = match part {
            Some(BodyPart::Hand) => skeleton.nodes[node]
                .parent
                .map(|p| position(&rest[node]) - position(&rest[p])),
            _ => skeleton
                .nodes
                .iter()
                .position(|n| n.parent == Some(node) && part_of(&n.name).is_some())
                .map(|c| position(&rest[c]) - position(&rest[node])),
        };
        match along.and_then(Vec3::try_normalize) {
            Some(d) if d.y > -0.8 => Quat::from_rotation_arc(Vec3::NEG_Y, d),
            _ => Quat::IDENTITY,
        }
    }
}

/// Articulations de la pose `globals` (matrices monde par nœud).
#[must_use]
pub fn read_joints(skeleton: &Skeleton, globals: &[Mat4]) -> Vec<JointReading> {
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    if globals.len() != rest.len() {
        return Vec::new();
    }
    let about = upright(skeleton, &rest);
    // Rotation depuis la station debout, dans un repère où le personnage regarde vers −Z.
    let turned = |i: usize| {
        let q = rotation(&globals[i]) * rotation(&rest[i]).inverse();
        about.facing.inverse() * q * about.standing(skeleton, &rest, i) * about.facing
    };
    let mut out = Vec::new();
    for (i, node) in skeleton.nodes.iter().enumerate() {
        let Some(part) = part_of(&node.name) else {
            continue;
        };
        let mut above = node.parent;
        while let Some(p) = above.filter(|&p| part_of(&skeleton.nodes[p].name).is_none()) {
            above = skeleton.nodes[p].parent;
        }
        let side = (about.facing.inverse() * position(&rest[i])).x.signum();
        let (Some(p), Some(limits)) = (above, reading_limits(part, side)) else {
            continue;
        };
        out.push(JointReading {
            bone: node.name.clone(),
            part,
            angles: joint_angles(turned(p), turned(i)),
            limits,
        });
    }
    out
}

/// Bout d'un membre au repos (repère du modèle) : début, puis fin de l'axe mesuré par de Leva.
pub(crate) fn segment_axis(
    skeleton: &Skeleton,
    rest: &[Mat4],
    node: usize,
    part: BodyPart,
) -> [Vec3; 2] {
    let at = position(&rest[node]);
    let child = |wanted: BodyPart| {
        skeleton
            .nodes
            .iter()
            .enumerate()
            .find(|(_, n)| part_of(&n.name) == Some(wanted) && carrier(skeleton, n.parent) == node)
            .map(|(i, _)| position(&rest[i]))
    };
    let or = |found: Option<Vec3>, offset: Vec3| found.unwrap_or(at + offset);
    // Longueurs par défaut d'un homme de 1,80 m, pour les bouts sans os.
    match part {
        // De Leva compte le tronc du haut vers le bas.
        BodyPart::Pelvis => [at + Vec3::Y * 0.10, at + Vec3::NEG_Y * 0.05],
        BodyPart::Torso => [or(child(BodyPart::Head), Vec3::Y * 0.5), at],
        BodyPart::Head => [at + Vec3::Y * 0.25, at],
        BodyPart::UpperArm => [at, or(child(BodyPart::Forearm), Vec3::NEG_Y * 0.28)],
        BodyPart::Forearm => [at, or(child(BodyPart::Hand), Vec3::NEG_Y * 0.27)],
        BodyPart::Hand => [at, at + Vec3::NEG_Y * 0.10],
        BodyPart::Thigh => [at, or(child(BodyPart::Shank), Vec3::NEG_Y * 0.42)],
        BodyPart::Shank => [at, or(child(BodyPart::Foot), Vec3::NEG_Y * 0.43)],
        // Du talon aux orteils, sous la cheville.
        BodyPart::Foot => {
            let sole = Vec3::new(at.x, at.y * 0.5, at.z);
            [sole + Vec3::Z * 0.06, sole + Vec3::NEG_Z * 0.20]
        }
    }
}

/// Masses des membres d'un squelette, préparées pour mesurer beaucoup de poses.
#[derive(Debug, Clone)]
pub struct MassModel {
    rest: Vec<Mat4>,
    /// Os, centre de masse du membre dans le repère de l'os, part de la masse.
    parts: Vec<(usize, Vec3, f32)>,
}

impl MassModel {
    /// Membres reconnus de `skeleton`.
    #[must_use]
    pub fn of(skeleton: &Skeleton) -> Self {
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let mut parts = Vec::new();
        for (i, node) in skeleton.nodes.iter().enumerate() {
            let Some(part) = part_of(&node.name) else {
                continue;
            };
            let segment = part.segment();
            let [a, b] = segment_axis(skeleton, &rest, i, part);
            let local = rest[i]
                .inverse()
                .transform_point3(a.lerp(b, segment.center));
            parts.push((i, local, segment.mass));
        }
        Self { rest, parts }
    }

    /// Centre de masse de la pose `globals` (l'origine sans membre reconnu).
    #[must_use]
    pub fn center(&self, globals: &[Mat4]) -> Vec3 {
        let (mut sum, mut mass) = (Vec3::ZERO, 0.0);
        for (i, local, m) in &self.parts {
            if let Some(now) = globals.get(*i) {
                sum += now.transform_point3(*local) * *m;
                mass += m;
            }
        }
        if mass > 0.0 { sum / mass } else { Vec3::ZERO }
    }

    /// Rotation d'un os depuis le repos.
    pub(crate) fn turned(&self, node: usize, globals: &[Mat4]) -> Quat {
        rotation(&globals[node]) * rotation(&self.rest[node]).inverse()
    }

    /// Vecteur d'un os à un autre au repos.
    pub(crate) fn rest_direction(&self, from: usize, to: usize) -> Vec3 {
        position(&self.rest[to]) - position(&self.rest[from])
    }
}

/// Premier os reconnu en remontant depuis `node` (un squelette importé a plusieurs vertèbres
/// entre le bassin et la tête) ; `usize::MAX` s'il n'y en a pas.
fn carrier(skeleton: &Skeleton, mut node: Option<usize>) -> usize {
    while let Some(at) = node {
        let Some(n) = skeleton.nodes.get(at) else {
            break;
        };
        if part_of(&n.name).is_some() {
            return at;
        }
        node = n.parent;
    }
    usize::MAX
}

/// Centre de masse d'une pose (matrices monde par nœud) ; `None` sans bassin.
#[must_use]
pub fn mass_center(skeleton: &Skeleton, globals: &[Mat4]) -> Option<Vec3> {
    let model = MassModel::of(skeleton);
    (!model.parts.is_empty()).then(|| model.center(globals))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_mirror_from_one_side_to_the_other() {
        for part in BodyPart::ALL {
            let (Some(r), Some(l)) = (joint_limits(part, 1.0), joint_limits(part, -1.0)) else {
                assert_eq!(part, BodyPart::Pelvis);
                continue;
            };
            assert_eq!(r[0], l[0], "{part:?}");
            if part.is_paired() {
                assert_eq!(r[2], [-l[2][1], -l[2][0]], "{part:?}");
            }
            for [low, high] in r {
                assert!(low <= 0.0 && high >= 0.0, "{part:?} : debout hors limites");
            }
        }
    }

    #[test]
    fn a_raised_thigh_reads_as_flexion() {
        let up = Quat::from_rotation_x(60f32.to_radians());
        // Cuisse vers l'avant (−Z).
        assert!((up * Vec3::NEG_Y).z < 0.0);
        let a = joint_angles(Quat::IDENTITY, up);
        assert!((a.x - 60.0).abs() < 1e-3 && a.y.abs() < 1e-3, "{a}");
    }
}
