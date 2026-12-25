//! Grands groupes musculaires : où ils s'attachent, ce qu'ils tirent, comment ils se tendent.
//!
//! La tension d'un muscle vient du couple de l'articulation qu'il tire, en part de sa force
//! maximale ([`joint_strength`]). Pendant une chute c'est le couple des moteurs du ragdoll ;
//! autrement, celui qu'il faut pour tenir la pose contre la pesanteur ([`holding`]).

use glam::Vec3;

use crate::anatomy::BodyPart::{
    self, Foot, Forearm, Hand, Head, Pelvis, Shank, Thigh, Torso, UpperArm,
};
use crate::joints::joint_strength;

/// Sens dans lequel un muscle tourne une articulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pull {
    /// Flexion (pied : relevé).
    Flex,
    /// Extension.
    Extend,
    /// Écarte le membre, ou penche le tronc du côté du muscle.
    Aside,
    /// Rapproche le membre.
    Inside,
}
use Pull::{Aside, Extend, Flex, Inside};

/// Point d'attache ou de passage : membre, part de sa longueur, angle (degrés : 0 devant, 90 du
/// côté extérieur, 180 derrière, −90 du côté intérieur), part de la distance de l'axe à la peau.
pub type Anchor = (BodyPart, f32, f32, f32);

/// Un groupe musculaire, décrit pour un côté du corps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Muscle {
    /// Nom stable.
    pub key: &'static str,
    /// Nom affiché.
    pub name: &'static str,
    /// De l'origine à l'insertion.
    pub path: &'static [Anchor],
    /// Articulations tirées (membre porté par l'articulation) et part de l'effort.
    pub pulls: &'static [(BodyPart, Pull, f32)],
    /// Largeur et épaisseur au repos, en part du rayon du membre où il gonfle.
    pub size: [f32; 2],
    /// Gonflement visible : membre, milieu et demi-longueur (parts), angle et demi-angle
    /// (degrés), hauteur à pleine tension (mm).
    pub bulge: Option<(BodyPart, f32, f32, f32, f32, f32)>,
}

/// Raccourci de lecture du tableau.
const fn muscle(
    key: &'static str,
    name: &'static str,
    path: &'static [Anchor],
    pulls: &'static [(BodyPart, Pull, f32)],
    size: [f32; 2],
    bulge: Option<(BodyPart, f32, f32, f32, f32, f32)>,
) -> Muscle {
    Muscle {
        key,
        name,
        path,
        pulls,
        size,
        bulge,
    }
}

/// Groupes d'un côté du corps. Attaches d'après l'anatomie courante ; largeurs et gonflements
/// estimés à l'œil sur la vidéo de référence.
#[rustfmt::skip]
pub const MUSCLES: [Muscle; 26] = [
    muscle("trapezius", "trapèze",
        &[(Head, 0.68, 165.0, 0.70), (Torso, 0.10, 150.0, 0.90), (Torso, 0.16, 105.0, 0.85)],
        &[(Head, Extend, 0.8)], [0.38, 0.12], Some((Torso, 0.10, 0.14, 140.0, 40.0, 5.0))),
    muscle("sternomastoid", "sterno-cléido-mastoïdien",
        &[(Head, 0.62, 110.0, 0.72), (Torso, 0.08, 18.0, 0.45)],
        &[(Head, Flex, 1.0)], [0.16, 0.12], None),
    muscle("pectoral", "grand pectoral",
        &[(Torso, 0.30, 12.0, 0.90), (Torso, 0.22, 48.0, 0.98), (UpperArm, 0.16, 20.0, 0.60)],
        &[(UpperArm, Flex, 0.7), (UpperArm, Inside, 0.8)], [0.62, 0.16],
        Some((Torso, 0.27, 0.16, 35.0, 38.0, 8.0))),
    muscle("latissimus", "grand dorsal",
        &[(Torso, 0.86, 168.0, 0.86), (Torso, 0.48, 128.0, 0.96), (UpperArm, 0.12, -100.0, 0.60)],
        &[(UpperArm, Extend, 0.9), (UpperArm, Inside, 0.6)], [0.60, 0.12],
        Some((Torso, 0.45, 0.30, 130.0, 35.0, 5.0))),
    muscle("abdominal", "grand droit de l'abdomen",
        &[(Torso, 0.42, 10.0, 0.90), (Torso, 0.75, 10.0, 0.92), (Pelvis, 0.80, 6.0, 0.80)],
        &[(Torso, Flex, 1.0)], [0.30, 0.10], Some((Torso, 0.72, 0.26, 10.0, 26.0, 4.0))),
    muscle("oblique", "obliques",
        &[(Torso, 0.50, 78.0, 0.92), (Torso, 0.75, 62.0, 0.93), (Pelvis, 0.12, 48.0, 0.88)],
        &[(Torso, Aside, 0.9), (Torso, Flex, 0.5)], [0.48, 0.10],
        Some((Torso, 0.75, 0.22, 65.0, 32.0, 3.0))),
    muscle("spinal_erector", "érecteurs du rachis",
        &[(Torso, 0.12, 172.0, 0.80), (Torso, 0.55, 170.0, 0.88), (Pelvis, 0.35, 172.0, 0.82)],
        &[(Torso, Extend, 1.0)], [0.20, 0.16], Some((Torso, 0.70, 0.28, 168.0, 22.0, 6.0))),
    muscle("deltoid", "deltoïde",
        &[(Torso, 0.14, 88.0, 0.92), (UpperArm, 0.12, 90.0, 0.94), (UpperArm, 0.48, 90.0, 0.62)],
        &[(UpperArm, Aside, 1.0), (UpperArm, Flex, 0.5), (UpperArm, Extend, 0.4)], [1.25, 0.34],
        Some((UpperArm, 0.22, 0.24, 90.0, 80.0, 7.0))),
    muscle("biceps", "biceps",
        &[(UpperArm, 0.03, 10.0, 0.60), (UpperArm, 0.55, 0.0, 0.62), (Forearm, 0.12, 0.0, 0.45)],
        &[(Forearm, Flex, 1.0)], [0.80, 0.62], Some((UpperArm, 0.60, 0.28, 0.0, 55.0, 10.0))),
    muscle("triceps", "triceps",
        &[(UpperArm, 0.06, 180.0, 0.60), (UpperArm, 0.50, 180.0, 0.60), (Forearm, 0.02, 180.0, 0.70)],
        &[(Forearm, Extend, 1.0)], [0.92, 0.58], Some((UpperArm, 0.50, 0.32, 180.0, 60.0, 8.0))),
    muscle("forearm_flexors", "fléchisseurs de l'avant-bras",
        &[(UpperArm, 0.95, -90.0, 0.80), (Forearm, 0.28, -60.0, 0.62), (Hand, 0.15, -90.0, 0.35)],
        &[(Hand, Flex, 1.0), (Forearm, Flex, 0.25)], [0.85, 0.50],
        Some((Forearm, 0.28, 0.26, -60.0, 60.0, 5.0))),
    muscle("forearm_extensors", "extenseurs de l'avant-bras",
        &[(UpperArm, 0.93, 90.0, 0.80), (Forearm, 0.28, 110.0, 0.62), (Hand, 0.15, 90.0, 0.35)],
        &[(Hand, Extend, 1.0)], [0.78, 0.46], Some((Forearm, 0.28, 0.26, 110.0, 55.0, 5.0))),
    muscle("gluteus_maximus", "grand fessier",
        &[(Pelvis, 0.30, 160.0, 0.82), (Pelvis, 0.80, 138.0, 0.88), (Thigh, 0.24, 115.0, 0.52)],
        &[(Thigh, Extend, 1.0)], [0.72, 0.36], Some((Pelvis, 0.70, 0.36, 145.0, 42.0, 10.0))),
    muscle("gluteus_medius", "moyen fessier",
        &[(Pelvis, 0.12, 100.0, 0.90), (Pelvis, 0.50, 96.0, 0.92), (Thigh, 0.05, 90.0, 0.78)],
        &[(Thigh, Aside, 1.0)], [0.50, 0.18], Some((Pelvis, 0.40, 0.28, 95.0, 28.0, 5.0))),
    muscle("iliopsoas", "psoas-iliaque",
        &[(Torso, 0.85, 25.0, 0.25), (Pelvis, 0.60, 45.0, 0.68), (Thigh, 0.14, -50.0, 0.35)],
        &[(Thigh, Flex, 1.0)], [0.24, 0.18], None),
    muscle("adductors", "adducteurs",
        &[(Pelvis, 0.95, 20.0, 0.45), (Thigh, 0.30, -80.0, 0.66), (Thigh, 0.72, -80.0, 0.30)],
        &[(Thigh, Inside, 1.0)], [0.78, 0.46], Some((Thigh, 0.25, 0.25, -80.0, 45.0, 5.0))),
    muscle("rectus_femoris", "droit fémoral",
        &[(Pelvis, 0.60, 58.0, 0.80), (Thigh, 0.45, 4.0, 0.74), (Thigh, 0.96, 0.0, 0.74), (Shank, 0.09, 0.0, 0.72)],
        &[(Shank, Extend, 1.0), (Thigh, Flex, 0.6)], [0.52, 0.32],
        Some((Thigh, 0.48, 0.34, 4.0, 34.0, 7.0))),
    muscle("vastus_lateralis", "vaste latéral",
        &[(Thigh, 0.08, 95.0, 0.66), (Thigh, 0.52, 58.0, 0.70), (Thigh, 0.95, 16.0, 0.72), (Shank, 0.07, 10.0, 0.62)],
        &[(Shank, Extend, 1.0)], [0.66, 0.40], Some((Thigh, 0.55, 0.32, 62.0, 40.0, 7.0))),
    muscle("vastus_medialis", "vaste médial",
        &[(Thigh, 0.30, -40.0, 0.50), (Thigh, 0.74, -42.0, 0.70), (Thigh, 0.97, -14.0, 0.72), (Shank, 0.07, -10.0, 0.62)],
        &[(Shank, Extend, 1.0)], [0.54, 0.38], Some((Thigh, 0.78, 0.18, -42.0, 34.0, 8.0))),
    muscle("biceps_femoris", "biceps fémoral",
        &[(Pelvis, 0.96, 165.0, 0.60), (Thigh, 0.50, 150.0, 0.68), (Thigh, 0.94, 132.0, 0.80), (Shank, 0.08, 115.0, 0.76)],
        &[(Shank, Flex, 1.0), (Thigh, Extend, 0.6)], [0.50, 0.38],
        Some((Thigh, 0.52, 0.32, 150.0, 36.0, 7.0))),
    muscle("semitendinosus", "demi-tendineux",
        &[(Pelvis, 0.97, 172.0, 0.55), (Thigh, 0.50, -165.0, 0.68), (Thigh, 0.94, -130.0, 0.80), (Shank, 0.10, -70.0, 0.74)],
        &[(Shank, Flex, 1.0), (Thigh, Extend, 0.6)], [0.46, 0.36],
        Some((Thigh, 0.52, 0.32, -160.0, 34.0, 6.0))),
    muscle("gastrocnemius_lateral", "gastrocnémien latéral",
        &[(Thigh, 0.97, 150.0, 0.62), (Shank, 0.24, 155.0, 0.72), (Shank, 0.62, 172.0, 0.66), (Foot, 0.03, 180.0, 0.60)],
        &[(Foot, Extend, 1.0), (Shank, Flex, 0.3)], [0.62, 0.44],
        Some((Shank, 0.26, 0.20, 150.0, 40.0, 8.0))),
    muscle("gastrocnemius_medial", "gastrocnémien médial",
        &[(Thigh, 0.97, -150.0, 0.62), (Shank, 0.27, -152.0, 0.74), (Shank, 0.62, -172.0, 0.66), (Foot, 0.03, 180.0, 0.60)],
        &[(Foot, Extend, 1.0), (Shank, Flex, 0.3)], [0.66, 0.46],
        Some((Shank, 0.29, 0.22, -150.0, 42.0, 9.0))),
    muscle("soleus", "soléaire",
        &[(Shank, 0.12, 170.0, 0.45), (Shank, 0.46, 178.0, 0.55), (Foot, 0.03, 180.0, 0.55)],
        &[(Foot, Extend, 0.9)], [0.92, 0.32], Some((Shank, 0.52, 0.20, 180.0, 60.0, 4.0))),
    muscle("tibialis_anterior", "tibial antérieur",
        &[(Shank, 0.08, 42.0, 0.68), (Shank, 0.36, 30.0, 0.76), (Shank, 0.92, -6.0, 0.74), (Foot, 0.42, -60.0, 0.60)],
        &[(Foot, Flex, 1.0)], [0.44, 0.34], Some((Shank, 0.34, 0.26, 32.0, 28.0, 5.0))),
    muscle("fibularis", "fibulaires",
        &[(Shank, 0.10, 95.0, 0.72), (Shank, 0.42, 98.0, 0.76), (Shank, 0.95, 125.0, 0.80), (Foot, 0.38, 90.0, 0.60)],
        &[(Foot, Aside, 1.0), (Foot, Extend, 0.3)], [0.34, 0.28],
        Some((Shank, 0.38, 0.26, 98.0, 24.0, 4.0))),
];

/// Couple d'une articulation (N·m) sur les axes du personnage au repos, voir [`crate::joints`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointTorque {
    /// Membre porté.
    pub part: BodyPart,
    /// 1 du côté +X du corps, −1 de l'autre, 0 au milieu.
    pub side: f32,
    /// Couple donné par les muscles.
    pub torque: Vec3,
    /// Raidissement (0 à 1) : tension commune aux muscles opposés de l'articulation, qui la tient
    /// sans la tourner.
    pub brace: f32,
}

/// Raidissement qu'il faut pour tenir une articulation avec une fréquence propre de `hertz` :
/// la raideur d'un muscle suit sa tension, et vaut le carré de la fréquence. Un quart de la force
/// à 8 Hz (estimé).
#[must_use]
pub fn brace(hertz: f32) -> f32 {
    (0.25 * (hertz / 8.0).powi(2)).clamp(0.0, 1.0)
}

/// Gonflement (0 à 1) d'un muscle tendu à `tension`. Un muscle s'épaissit surtout au début de
/// l'effort ; près de sa force maximale il ne change presque plus.
#[must_use]
pub fn swelling(tension: f32) -> f32 {
    tension.clamp(0.0, 1.0).sqrt()
}

/// Part de la force maximale demandée dans le sens `pull`. `mirror` : côté du muscle.
fn demand(joint: &JointTorque, pull: Pull, mirror: f32, scale: f32) -> f32 {
    let strength = joint_strength(joint.part);
    let (axis, sign) = match (joint.part, pull) {
        // Le poignet plie autour de Z, paume contre la cuisse.
        (Hand, Flex) => (2, -mirror),
        (Hand, Extend) => (2, mirror),
        (Hand, Aside) => (0, 1.0),
        (Hand, Inside) => (0, -1.0),
        (Torso | Head | Shank, Flex) => (0, -1.0),
        (Torso | Head | Shank, Extend) => (0, 1.0),
        (_, Flex) => (0, 1.0),
        (_, Extend) => (0, -1.0),
        (Torso | Head, Aside) => (2, -mirror),
        (Torso | Head, Inside) => (2, mirror),
        (_, Aside) => (2, mirror),
        (_, Inside) => (2, -mirror),
    };
    let most = strength[axis][usize::from(sign < 0.0)] * scale;
    (joint.torque[axis] * sign / most.max(1e-3))
        .max(joint.brace)
        .clamp(0.0, 1.0)
}

/// Tension de chaque muscle (0 à 1), côté +X puis côté −X. `scale` : force du personnage par
/// rapport à un adulte moyen de 75 kg.
#[must_use]
pub fn tensions(joints: &[JointTorque], scale: f32) -> [[f32; MUSCLES.len()]; 2] {
    [1.0, -1.0].map(|side: f32| {
        MUSCLES.map(|m| {
            let pulled = m.pulls.iter().filter_map(|(part, pull, share)| {
                let joint = (joints.iter())
                    .find(|j| j.part == *part && (j.side == 0.0 || j.side * side > 0.0))?;
                Some(demand(joint, *pull, side, scale) * share)
            });
            pulled.fold(0.0, f32::max)
        })
    })
}

/// Fait suivre à `now` la tension `wanted` : un muscle se tend en 15 ms et se relâche en 50 ms.
pub fn follow(now: &mut f32, wanted: f32, dt: f32) {
    let time = if wanted > *now { 0.015 } else { 0.05 };
    *now += (wanted - *now) * (1.0 - (-dt / time).exp());
}

/// Un membre vu par [`holding`], dans un repère qui ne bouge pas.
#[derive(Debug, Clone, Copy)]
pub struct Limb {
    /// Membre.
    pub part: BodyPart,
    /// 1 du côté +X, −1 de l'autre, 0 au milieu.
    pub side: f32,
    /// Membre qui le porte.
    pub parent: Option<usize>,
    /// Place de l'articulation (m).
    pub joint: Vec3,
    /// Bouts du membre, dans l'ordre de ses mesures (m).
    pub ends: [Vec3; 2],
    /// Rotation du membre porteur depuis le repos.
    pub frame: glam::Mat3A,
}

/// Couples qui tiennent la pose : poids de ce que porte chaque articulation, et réaction du sol
/// `push` (force totale, N) sous les pieds posés. `mass` : masse du corps (kg).
#[must_use]
pub fn holding(limbs: &[Limb], mass: f32, push: Vec3) -> Vec<JointTorque> {
    let weight = Vec3::NEG_Y * 9.81;
    let center = |l: &Limb| l.ends[0].lerp(l.ends[1], l.part.segment().center);
    let whole: f32 = limbs.iter().map(|l| l.part.segment().mass).sum();
    let balance = (limbs.iter())
        .map(|l| center(l) * l.part.segment().mass)
        .sum::<Vec3>()
        / whole.max(1e-6);
    // Pieds posés : à moins de trois centimètres du plus bas.
    let low = |l: &Limb| l.ends[0].y.min(l.ends[1].y);
    let feet: Vec<usize> = (0..limbs.len())
        .filter(|i| limbs[*i].part == Foot)
        .collect();
    let floor = feet
        .iter()
        .map(|i| low(&limbs[*i]))
        .fold(f32::MAX, f32::min);
    let below = limbs.iter().map(low).fold(f32::MAX, f32::min);
    // (membre, point d'appui, force)
    let mut pushes: Vec<(usize, Vec3, Vec3)> = Vec::new();
    // Couché ou assis, les pieds ne portent pas le corps.
    if floor < below + 0.05 && balance.y > floor + 0.5 {
        for &i in &feet {
            if low(&limbs[i]) < floor + 0.03 {
                let (a, b) = (limbs[i].ends[0], limbs[i].ends[1]);
                let along = (b - a).with_y(0.0);
                let t = (balance - a).dot(along) / along.length_squared().max(1e-6);
                pushes.push((i, a + (b - a) * t.clamp(0.0, 1.0), Vec3::ZERO));
            }
        }
    }
    // Deux pieds : chacun porte d'autant plus que le centre de gravité est près de lui.
    let far: Vec<f32> = (pushes.iter())
        .map(|p| (p.1 - balance).with_y(0.0).length().max(0.01))
        .collect();
    let near: f32 = far.iter().map(|f| 1.0 / f).sum();
    for (p, far) in pushes.iter_mut().zip(&far) {
        p.2 = push / (far * near);
    }
    let carries = |joint: usize, mut limb: usize| loop {
        if limb == joint {
            return true;
        }
        match limbs[limb].parent {
            Some(up) => limb = up,
            None => return false,
        }
    };
    let turning = |k: usize| -> Vec3 {
        let at = limbs[k].joint;
        let hung = (0..limbs.len()).filter(|i| carries(k, *i)).map(|i| {
            let l = &limbs[i];
            (center(l) - at).cross(weight * (l.part.segment().mass * mass))
        });
        let pushed = (pushes.iter())
            .filter(|p| carries(k, p.0))
            .map(|p| (p.1 - at).cross(p.2));
        hung.chain(pushed).sum()
    };
    (0..limbs.len())
        .filter(|k| limbs[*k].parent.is_some())
        .map(|k| JointTorque {
            part: limbs[k].part,
            side: limbs[k].side,
            // Les muscles s'opposent à ce que donnent les forces, vu du membre porteur.
            torque: limbs[k].frame.transpose() * -turning(k),
            brace: 0.0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(joints: &[JointTorque], key: &str) -> [f32; 2] {
        let i = MUSCLES.iter().position(|m| m.key == key).unwrap_or(0);
        tensions(joints, 1.0).map(|side| side[i])
    }

    #[test]
    fn a_bending_elbow_tightens_the_biceps_of_its_side() {
        let elbow = JointTorque {
            part: Forearm,
            side: 1.0,
            torque: Vec3::X * 25.5,
            brace: 0.0,
        };
        assert!((at(&[elbow], "biceps")[0] - 0.5).abs() < 1e-3);
        assert_eq!(at(&[elbow], "biceps")[1], 0.0);
        assert_eq!(at(&[elbow], "triceps"), [0.0, 0.0]);
    }

    #[test]
    fn an_arm_held_out_pulls_on_the_deltoid() {
        let limb = |part, parent, joint: Vec3, end: Vec3| Limb {
            part,
            side: if parent == Some(0) { 1.0 } else { 0.0 },
            parent,
            joint,
            ends: [joint, end],
            frame: glam::Mat3A::IDENTITY,
        };
        let limbs = [
            limb(Torso, None, Vec3::Y, Vec3::Y * 1.5),
            limb(
                UpperArm,
                Some(0),
                Vec3::new(0.2, 1.4, 0.0),
                Vec3::new(0.5, 1.4, 0.0),
            ),
        ];
        let joints = holding(&limbs, 75.0, Vec3::ZERO);
        // 2,71 % de 75 kg au bout de 17 cm : 3,5 N·m.
        assert!((joints[0].torque.z - 3.45).abs() < 0.1, "{joints:?}");
        assert!(at(&joints, "deltoid")[0] > 0.04);
        assert_eq!(at(&joints, "deltoid")[1], 0.0);
    }
}
