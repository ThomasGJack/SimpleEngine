//! Phase 127 : se relever, depuis le dos ou depuis le ventre.
//!
//! Le geste est décrit par quelques poses clés du corps entier (bassin, buste, mains et pieds),
//! en parts de la hauteur du bassin : il convient à tout humanoïde. Entre deux clés, mains et
//! pieds restent posés sur le **vrai sol** ; marches et pentes comprises.
//!
//! - Dos : il s'assoit en s'appuyant sur les mains, ramène les pieds, bascule au-dessus d'eux
//!   et se déplie.
//! - Ventre : il pousse sur les mains, passe à quatre pattes, avance un pied et se redresse.
//!
//! [`getup_pose`] donne la pose à tout instant (ragdoll actif) ; Pantin en tire un clip `.seclip`
//! que l'on peut retoucher dans l'éditeur (« il se relève », voir
//! [`crate::pantin::from_text`]).

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::body::{arm_chain, position, rotation, set_global_rotation, standard_bone};
use crate::ik::{align_hinge, two_bone_ik};
use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

/// Côté sur lequel le personnage est couché.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lying {
    /// Sur le dos.
    Back,
    /// Sur le ventre.
    Front,
}

impl Lying {
    /// D'après la direction vers laquelle pointe l'avant du bassin (monde).
    #[must_use]
    pub fn from_front(front: Vec3) -> Self {
        if front.y >= 0.0 {
            Self::Back
        } else {
            Self::Front
        }
    }

    /// Durée du geste (s).
    #[must_use]
    pub fn seconds(self) -> f32 {
        match self {
            Self::Back => 2.4,
            Self::Front => 2.2,
        }
    }

    /// Fraction du geste où le corps a quitté le sol : assis en appui sur les mains, ou à quatre
    /// pattes. Le ragdoll rejoint cette pose, puis suit le geste.
    #[must_use]
    pub fn ready(self) -> f32 {
        match self {
            Self::Back => 0.26,
            Self::Front => 0.32,
        }
    }

    /// Distance du bassin couché au point où il sera debout, vers l'avant du personnage
    /// (part de la hauteur du bassin).
    #[must_use]
    pub fn stand_ahead(self) -> f32 {
        -self.keys()[0].pelvis[1]
    }

    /// Lacet (degrés) du personnage relevé, d'après l'axe bassin → tête du corps couché : sur
    /// le dos il regarde vers ses pieds, sur le ventre vers sa tête.
    #[must_use]
    pub fn yaw(self, pelvis_to_head: Vec3) -> f32 {
        let forward = match self {
            Self::Back => -pelvis_to_head,
            Self::Front => pelvis_to_head,
        };
        crate::interaction::yaw_facing(forward)
    }

    fn keys(self) -> &'static [Key] {
        match self {
            Self::Back => &BACK,
            Self::Front => &FRONT,
        }
    }
}

/// Main ou pied : écart latéral, hauteur, avant-arrière (+ = derrière).
#[derive(Debug, Clone, Copy)]
struct Limb {
    at: [f32; 3],
    /// Main : poids de l'appui. Pied : angle absolu (degrés, 0 = à plat).
    extra: f32,
}

const fn limb(x: f32, y: f32, z: f32, extra: f32) -> Limb {
    Limb {
        at: [x, y, z],
        extra,
    }
}

/// Pose clé. Longueurs en part de la hauteur du bassin debout, angles en degrés ; un angle
/// positif bascule vers l'arrière.
#[derive(Debug, Clone, Copy)]
struct Key {
    at: f32,
    /// Hauteur et avant-arrière du bassin.
    pelvis: [f32; 2],
    /// Bascule du bassin, puis du buste et de la tête par rapport à lui.
    pitch: [f32; 3],
    /// Les deux mains (symétriques).
    hands: Limb,
    /// Pied d'appui (droit), puis l'autre.
    feet: [Limb; 2],
}

/// Pied au repos : à l'aplomb de la hanche, cheville à cette hauteur (relue sur le squelette).
const ANKLE: f32 = 0.084;

/// Flexion de la cheville gardée en se relevant (degrés).
const DORSIFLEXION: f32 = 25.0;

/// Cheville talon levé, en appui sur la pointe.
const HEEL_UP: f32 = 0.13;

const BACK: [Key; 6] = [
    Key {
        at: 0.0,
        pelvis: [0.13, 0.42],
        pitch: [88.0, 0.0, 0.0],
        hands: limb(0.34, 0.05, 0.50, 0.0),
        feet: [
            limb(0.105, 0.09, -0.49, 78.0),
            limb(0.105, 0.09, -0.49, 78.0),
        ],
    },
    Key {
        at: 0.26,
        pelvis: [0.14, 0.42],
        pitch: [50.0, -28.0, -18.0],
        hands: limb(0.32, 0.05, 0.72, 1.0),
        feet: [limb(0.12, ANKLE, -0.06, 0.0), limb(0.12, 0.09, -0.32, 40.0)],
    },
    Key {
        at: 0.46,
        pelvis: [0.25, 0.34],
        pitch: [22.0, -42.0, -5.0],
        hands: limb(0.30, 0.05, 0.56, 1.0),
        feet: [limb(0.12, HEEL_UP, 0.0, -20.0), limb(0.12, ANKLE, 0.0, 0.0)],
    },
    Key {
        at: 0.64,
        pelvis: [0.46, 0.17],
        pitch: [-18.0, -42.0, 22.0],
        hands: limb(0.26, 0.30, -0.34, 0.0),
        feet: [
            limb(0.12, HEEL_UP, 0.0, -28.0),
            limb(0.12, HEEL_UP, 0.0, -28.0),
        ],
    },
    Key {
        at: 0.84,
        pelvis: [0.82, 0.05],
        pitch: [-14.0, -20.0, 12.0],
        hands: limb(0.26, 0.5, -0.2, 0.0),
        feet: [limb(0.11, 0.1, 0.0, -12.0), limb(0.11, 0.1, 0.0, -12.0)],
    },
    Key {
        at: 1.0,
        pelvis: [1.0, 0.0],
        pitch: [0.0, 0.0, 0.0],
        hands: limb(0.26, 0.5, 0.0, 0.0),
        feet: [limb(0.105, ANKLE, 0.0, 0.0), limb(0.105, ANKLE, 0.0, 0.0)],
    },
];

const FRONT: [Key; 7] = [
    Key {
        at: 0.0,
        pelvis: [0.12, 0.05],
        pitch: [-88.0, 0.0, 12.0],
        hands: limb(0.44, 0.06, -0.64, 1.0),
        feet: [
            limb(0.105, 0.15, 0.95, -130.0),
            limb(0.105, 0.15, 0.95, -130.0),
        ],
    },
    Key {
        at: 0.16,
        pelvis: [0.36, 0.08],
        pitch: [-78.0, 6.0, 20.0],
        hands: limb(0.32, 0.06, -0.50, 1.0),
        feet: [
            limb(0.11, 0.13, 0.90, -128.0),
            limb(0.11, 0.13, 0.90, -128.0),
        ],
    },
    Key {
        at: 0.32,
        pelvis: [0.63, 0.16],
        pitch: [-76.0, -4.0, 26.0],
        hands: limb(0.26, 0.05, -0.42, 1.0),
        feet: [
            limb(0.11, 0.10, 0.62, -118.0),
            limb(0.11, 0.10, 0.62, -118.0),
        ],
    },
    Key {
        at: 0.54,
        pelvis: [0.64, 0.12],
        pitch: [-50.0, -26.0, 26.0],
        hands: limb(0.25, 0.05, -0.42, 0.75),
        feet: [
            limb(0.12, 0.10, -0.12, -12.0),
            limb(0.11, 0.10, 0.52, -110.0),
        ],
    },
    Key {
        at: 0.70,
        pelvis: [0.69, 0.10],
        pitch: [-16.0, -22.0, 14.0],
        hands: limb(0.24, 0.35, -0.3, 0.0),
        feet: [
            limb(0.12, 0.10, -0.12, -14.0),
            limb(0.11, 0.17, 0.44, -68.0),
        ],
    },
    Key {
        at: 0.86,
        pelvis: [0.88, 0.03],
        pitch: [-10.0, -10.0, 6.0],
        hands: limb(0.24, 0.5, -0.2, 0.0),
        feet: [
            limb(0.11, 0.088, -0.06, -4.0),
            limb(0.11, 0.16, 0.14, -24.0),
        ],
    },
    Key {
        at: 1.0,
        pelvis: [1.0, 0.0],
        pitch: [0.0, 0.0, 0.0],
        hands: limb(0.26, 0.5, 0.0, 0.0),
        feet: [limb(0.105, ANKLE, 0.0, 0.0), limb(0.105, ANKLE, 0.0, 0.0)],
    },
];

/// Interpolation d'une valeur entre les clés : cubique monotone (Fritsch-Carlson), donc sans
/// à-coup et sans jamais dépasser une clé (un pied posé ne passe pas sous le sol).
fn sample(keys: &[Key], f: f32, get: impl Fn(&Key) -> f32) -> f32 {
    let Some(i) = keys.iter().rposition(|k| k.at <= f) else {
        return keys.first().map_or(0.0, get);
    };
    let Some(next) = keys.get(i + 1) else {
        return get(&keys[i]);
    };
    let slope = |a: usize| -> f32 {
        let (Some(p), Some(q)) = (keys.get(a), keys.get(a + 1)) else {
            return 0.0;
        };
        (get(q) - get(p)) / (q.at - p.at)
    };
    let tangent = |k: usize| -> f32 {
        if k == 0 || k + 1 == keys.len() {
            return 0.0;
        }
        let (a, b) = (slope(k - 1), slope(k));
        if a * b <= 0.0 {
            0.0
        } else {
            2.0 * a * b / (a + b)
        }
    };
    let h = next.at - keys[i].at;
    let t = (f - keys[i].at) / h;
    let (t2, t3) = (t * t, t * t * t);
    get(&keys[i]) * (2.0 * t3 - 3.0 * t2 + 1.0)
        + tangent(i) * h * (t3 - 2.0 * t2 + t)
        + get(next) * (3.0 * t2 - 2.0 * t3)
        + tangent(i + 1) * h * (t3 - t2)
}

/// Hauteur du sol sous un appui qui va d'une clé à la suivante, sans à-coup au bord d'une
/// marche : il monte tôt et redescend tard, donc ne racle pas l'arête.
fn support(
    keys: &[Key],
    f: f32,
    spot: &dyn Fn(&Key) -> [f32; 2],
    ground: &dyn Fn(f32, f32) -> f32,
) -> f32 {
    let i = keys.iter().rposition(|k| k.at <= f).unwrap_or(0);
    let height = |k: &Key| {
        let [x, z] = spot(k);
        ground(x, z)
    };
    let Some(from) = keys.get(i).map(height) else {
        return 0.0;
    };
    let Some(next) = keys.get(i + 1) else {
        return from;
    };
    let to = height(next);
    let t = (f - keys[i].at) / (next.at - keys[i].at);
    let t = if to > from {
        (t * 1.6).min(1.0)
    } else {
        (t * 1.6 - 0.6).max(0.0)
    };
    from + (to - from) * t * t * (3.0 - 2.0 * t)
}

/// Pose du geste à la fraction `f` (0 = couché, 1 = debout, pose de repos), dans le repère du
/// personnage relevé : origine entre ses pieds, avant −Z. `ground` : hauteur du sol sous un
/// point de ce repère.
///
/// `None` : squelette sans bassin.
#[must_use]
pub fn getup_pose(
    skeleton: &Skeleton,
    from: Lying,
    f: f32,
    ground: &dyn Fn(f32, f32) -> f32,
) -> Option<LocalPose> {
    let f = f.clamp(0.0, 1.0);
    let keys = from.keys();
    let root = Mat4::IDENTITY;
    let mut pose = LocalPose::rest(skeleton);
    let rest = pose.globals(skeleton, root);
    let pelvis = standard_bone(skeleton, "bassin")?;
    let hip = position(&rest[pelvis]).y;
    let v = |get: &dyn Fn(&Key) -> f32| sample(keys, f, get);
    let on_ground = |at: Vec3, spot: &dyn Fn(&Key) -> [f32; 2]| {
        Vec3::new(at.x, at.y + support(keys, f, spot, ground), at.z)
    };

    // 1. Bassin, buste, tête.
    let tilt = v(&|k| k.pitch[0]);
    let at = on_ground(
        Vec3::new(0.0, v(&|k| k.pelvis[0]) * hip, v(&|k| k.pelvis[1]) * hip),
        &|k| [0.0, k.pelvis[1] * hip],
    );
    let parent = skeleton.nodes[pelvis]
        .parent
        .and_then(|p| rest.get(p))
        .copied()
        .unwrap_or(root);
    pose.nodes[pelvis].translation = parent.inverse().transform_point3(at);
    let body = Quat::from_rotation_x(tilt.to_radians());
    set_global_rotation(
        skeleton,
        &mut pose,
        root,
        pelvis,
        body * rotation(&rest[pelvis]),
    );
    let mut turn = body;
    for (bone, i) in [("torse", 1), ("tete", 2)] {
        turn = Quat::from_rotation_x(v(&|k| k.pitch[i]).to_radians()) * turn;
        if let Some(b) = standard_bone(skeleton, bone) {
            set_global_rotation(skeleton, &mut pose, root, b, turn * rotation(&rest[b]));
        }
    }
    let front = body * Vec3::NEG_Z;

    // 2. Jambes : le genou part du côté du ventre, le pied tourne autour de la cheville.
    let right_is_d =
        standard_bone(skeleton, "cuisse.D").is_some_and(|b| position(&rest[b]).x > 0.0);
    for (i, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let letter = if (side > 0.0) == right_is_d { "D" } else { "G" };
        let chain = [
            standard_bone(skeleton, &format!("cuisse.{letter}")),
            standard_bone(skeleton, &format!("tibia.{letter}")),
            standard_bone(skeleton, &format!("pied.{letter}")),
        ];
        let [Some(thigh), Some(shank), Some(foot)] = chain else {
            continue;
        };
        let ankle = position(&rest[foot]);
        let get = |axis: usize| v(&move |k: &Key| k.feet[i].at[axis]);
        // Aux deux bouts, la vraie cheville du squelette.
        let lift = get(1) + ankle.y / hip - ANKLE;
        let target = on_ground(
            Vec3::new(get(0) * hip * side, lift * hip, get(2) * hip + ankle.z),
            &|k| {
                let at = k.feet[i].at;
                [at[0] * hip * side, at[2] * hip + ankle.z]
            },
        );
        let target = target.lerp(ankle, ((f - 0.9) / 0.1).clamp(0.0, 1.0));
        let from_hip = pose.globals(skeleton, root).get(thigh).map_or(at, position);
        let knee = from_hip.midpoint(target) + front + Vec3::NEG_Z * 0.2 + Vec3::Y * 0.1;
        two_bone_ik(
            skeleton,
            &mut pose,
            root,
            [thigh, shank, foot],
            target,
            knee,
            1.0,
        );
        align_hinge(skeleton, &mut pose, root, &rest, [thigh, shank, foot], -1.0);
        // Le talon se lève plutôt que de plier la cheville plus qu'un humain (une marche haute
        // ramène le genou en avant).
        let mut flat = Quat::from_rotation_x(v(&|k| k.feet[i].extra).to_radians());
        if let Some(shin) = pose.globals(skeleton, root).get(shank).map(rotation) {
            let shin = shin * rotation(&rest[shank]).inverse();
            let mut bend = shin.inverse() * flat;
            if bend.w < 0.0 {
                bend = -bend;
            }
            let excess = bend.to_scaled_axis().x - DORSIFLEXION.to_radians();
            if excess > 0.0 {
                flat = shin * bend * Quat::from_rotation_x(-excess);
            }
        }
        set_global_rotation(
            skeleton,
            &mut pose,
            root,
            foot,
            flat * rotation(&rest[foot]),
        );
    }

    // 3. Mains en appui, coudes vers l'arrière et l'extérieur.
    let weight = v(&|k| k.hands.extra).clamp(0.0, 1.0);
    if weight > 0.0 {
        for (right, side) in [(true, 1.0f32), (false, -1.0)] {
            let Some(chain) = arm_chain(skeleton, &rest, right) else {
                continue;
            };
            let get = |axis: usize| v(&move |k: &Key| k.hands.at[axis]) * hip;
            let target = on_ground(Vec3::new(get(0) * side, get(1), get(2)), &|k| {
                let at = k.hands.at;
                [at[0] * hip * side, at[2] * hip]
            });
            let shoulder = pose
                .globals(skeleton, root)
                .get(chain[0])
                .map_or(target, position);
            // Sol trop bas (bord d'une marche) : la main ne cherche pas le vide.
            let arm = (position(&rest[chain[1]]) - position(&rest[chain[0]])).length()
                + (position(&rest[chain[2]]) - position(&rest[chain[1]])).length();
            let far = ((target.distance(shoulder) - arm) / (0.35 * arm)).clamp(0.0, 1.0);
            let elbow = shoulder.midpoint(target) - front * 0.4 + Vec3::X * (0.35 * side);
            two_bone_ik(
                skeleton,
                &mut pose,
                root,
                chain,
                target,
                elbow,
                weight * (1.0 - far),
            );
            align_hinge(skeleton, &mut pose, root, &rest, chain, 1.0);
            // Paume vers le sol, sans plier le poignet plus qu'un humain.
            let globals = pose.globals(skeleton, root);
            let straight = rotation(&globals[chain[1]])
                * rotation(&rest[chain[1]]).inverse()
                * rotation(&rest[chain[2]]);
            let fingers = (position(&globals[chain[2]]) - position(&globals[chain[1]]))
                .normalize_or(Vec3::NEG_Y);
            let flat = match from {
                Lying::Back => Vec3::new(side, 0.0, 1.0),
                Lying::Front => Vec3::new(0.3 * side, 0.0, -1.0),
            }
            .normalize();
            let bend = fingers.angle_between(flat).max(1e-4);
            let turn = Quat::IDENTITY.slerp(
                Quat::from_rotation_arc(fingers, flat),
                (1.0f32 / bend).min(1.0) * weight,
            );
            set_global_rotation(skeleton, &mut pose, root, chain[2], turn * straight);
        }
    }
    Some(pose)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_pass_by_the_keys_without_overshoot() {
        for lying in [Lying::Back, Lying::Front] {
            let keys = lying.keys();
            for k in keys {
                let y = sample(keys, k.at, |k| k.pelvis[0]);
                assert!((y - k.pelvis[0]).abs() < 1e-5);
            }
            let mut last = 0.0f32;
            for i in 0..=100 {
                let y = sample(keys, i as f32 / 100.0, |k| k.pelvis[0]);
                assert!(y >= last - 1e-5, "le bassin ne redescend jamais");
                last = y;
            }
        }
    }
}
