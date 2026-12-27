//! Squelette d'une bête, calculé depuis ses mesures : le rendu y attache la peau, la pose le plie.

use glam::{Mat4, Quat, Vec3};

use super::BeastShape;
use crate::skeleton::{NodeData, Skeleton, SkinData};

/// Os du tronc, avant ceux des pattes (quatre par patte : cuisse, jambe, canon, sabot).
const TRUNK: [(&str, usize); 11] = [
    ("corps", 0),
    ("poitrail", 0),
    ("bassin", 0),
    ("cou", 1),
    ("cou haut", 3),
    ("tête", 4),
    ("oreille.G", 5),
    ("oreille.D", 5),
    ("queue", 2),
    ("queue milieu", 8),
    ("queue bout", 9),
];

/// Indices des os du tronc.
pub(super) mod bone {
    pub const BODY: usize = 0;
    pub const CHEST: usize = 1;
    pub const PELVIS: usize = 2;
    pub const NECK: usize = 3;
    pub const HIGH_NECK: usize = 4;
    pub const HEAD: usize = 5;
    pub const EARS: usize = 6;
    pub const TAIL: usize = 8;
}

/// Morceau de peau, pour savoir quels os le portent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeastPart {
    /// Tronc.
    Body,
    /// Cou.
    Neck,
    /// Tête, bois et museau.
    Head,
    /// Oreille (0 à gauche, 1 à droite).
    Ear(usize),
    /// Queue.
    Tail,
    /// Patte, dans l'ordre de [`BeastBones::legs`].
    Leg(usize),
}

/// Une patte au repos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegBones {
    /// Premier de ses trois os.
    pub first: usize,
    /// Os du tronc qui la porte.
    pub holder: usize,
    /// Hanche, genou, jarret, sabot (repère du modèle).
    pub joints: [Vec3; 4],
    /// Part de patte arrière (0 devant, 1 derrière).
    pub hind: f32,
    /// Paire, depuis l'avant.
    pub pair: usize,
    /// −1 à gauche, 1 à droite.
    pub side: f32,
}

/// Squelette d'une bête au repos.
#[derive(Debug, Clone, PartialEq)]
pub struct BeastBones {
    /// Mesures.
    pub shape: BeastShape,
    /// Place de chaque os au repos (repère du modèle ; tous sont sans rotation).
    pub at: Vec<Vec3>,
    /// Os parent de chaque os.
    pub parent: Vec<Option<usize>>,
    /// Pattes : de l'avant vers l'arrière, gauche puis droite.
    pub legs: Vec<LegBones>,
}

/// Direction d'une queue au repos.
pub(super) fn tail_line(shape: &BeastShape) -> (Vec3, Vec3) {
    let root = Vec3::new(
        0.0,
        shape.back() + shape.radius() * 0.62,
        shape.length * 0.48,
    );
    (root, Vec3::new(0.0, -0.88, 0.32).normalize())
}

/// Oreille : son départ.
fn ear_root(shape: &BeastShape, side: f32) -> Vec3 {
    shape.neck_line().2
        + Vec3::new(
            side * shape.head * 0.13,
            shape.head * 0.15,
            shape.head * 0.08,
        )
}

impl LegBones {
    /// Longueur de la patte tendue (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.joints.windows(2).map(|j| j[0].distance(j[1])).sum()
    }
}

impl BeastBones {
    /// Os d'une bête de mesures `shape`.
    #[must_use]
    pub fn new(shape: BeastShape) -> Self {
        let back = shape.back();
        let quarter = shape.length * 0.25;
        let (neck, dir, top) = shape.neck_line();
        let (tail, fall) = tail_line(&shape);
        let mut at = vec![
            Vec3::new(0.0, back, 0.0),
            Vec3::new(0.0, back, -quarter * 0.6),
            Vec3::new(0.0, back, quarter * 0.6),
            neck,
            neck + dir * shape.neck.0 * 0.5,
            top,
            ear_root(&shape, -1.0),
            ear_root(&shape, 1.0),
            tail,
            tail + fall * shape.tail * 0.33,
            tail + fall * shape.tail * 0.66,
        ];
        let mut parent: Vec<Option<usize>> = (TRUNK.iter().enumerate())
            .map(|(i, (_, p))| (i > 0).then_some(*p))
            .collect();
        let mut legs = Vec::new();
        for (pair, (z, hind)) in shape.pairs().enumerate() {
            for side in [-1.0f32, 1.0] {
                let joints = shape.leg(z, hind, side);
                let holder = if shape.legs == 2 {
                    bone::BODY
                } else if z < -quarter * 0.6 {
                    bone::CHEST
                } else if z > quarter * 0.6 {
                    bone::PELVIS
                } else {
                    bone::BODY
                };
                let first = at.len();
                at.extend(&joints[..3]);
                parent.extend([Some(holder), Some(first), Some(first + 1)]);
                legs.push(LegBones {
                    first,
                    holder,
                    joints,
                    hind,
                    pair,
                    side,
                });
            }
        }
        Self {
            shape,
            at,
            parent,
            legs,
        }
    }

    /// Le même, au format commun des modèles.
    #[must_use]
    pub fn skeleton(&self) -> Skeleton {
        let name = |i: usize| match TRUNK.get(i) {
            Some((name, _)) => (*name).to_owned(),
            None => {
                let (leg, part) = ((i - TRUNK.len()) / 3, (i - TRUNK.len()) % 3);
                let side = if leg.is_multiple_of(2) { "G" } else { "D" };
                format!(
                    "{} {}.{side}",
                    ["cuisse", "jambe", "canon"][part],
                    leg / 2 + 1
                )
            }
        };
        Skeleton {
            nodes: (self.at.iter().zip(&self.parent).enumerate())
                .map(|(i, (at, parent))| NodeData {
                    name: name(i),
                    parent: *parent,
                    translation: *at - parent.map_or(Vec3::ZERO, |p| self.at[p]),
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                })
                .collect(),
            skins: vec![SkinData {
                joints: (0..self.at.len()).collect(),
                inverse_bind: (self.at.iter())
                    .map(|at| Mat4::from_translation(-*at))
                    .collect(),
            }],
            clips: Vec::new(),
            body: None,
            hands: [None, None],
        }
    }

    /// Os qui portent le point `p` du morceau `part`, et leurs poids (somme : 1).
    #[must_use]
    pub fn weights(&self, part: BeastPart, p: Vec3) -> ([u32; 4], [f32; 4]) {
        // Entre deux os voisins, le poids passe doucement de l'un à l'autre.
        let ease = |low: f32, high: f32, x: f32| {
            let t = ((x - low) / (high - low).max(1e-6)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let two = |a: usize, b: usize, w: f32| ([a as u32, b as u32, 0, 0], [1.0 - w, w, 0.0, 0.0]);
        let shape = &self.shape;
        let trunk = |p: Vec3| {
            let quarter = shape.length * 0.25;
            if p.z < 0.0 {
                two(bone::CHEST, bone::BODY, ease(-quarter * 1.3, 0.0, p.z))
            } else {
                two(bone::BODY, bone::PELVIS, ease(0.0, quarter * 1.3, p.z))
            }
        };
        match part {
            BeastPart::Body => trunk(p),
            BeastPart::Head => two(bone::HEAD, bone::HEAD, 0.0),
            BeastPart::Ear(side) => two(bone::EARS + side.min(1), bone::HEAD, 0.0),
            BeastPart::Neck => {
                let (from, dir, _) = shape.neck_line();
                let t = (p - from).dot(dir) / shape.neck.0.max(1e-4);
                if t < 0.25 {
                    two(bone::CHEST, bone::NECK, ease(-0.25, 0.25, t))
                } else if t < 0.75 {
                    two(bone::NECK, bone::HIGH_NECK, ease(0.25, 0.75, t))
                } else {
                    two(bone::HIGH_NECK, bone::HEAD, ease(0.8, 1.1, t))
                }
            }
            BeastPart::Tail => {
                let (root, fall) = tail_line(shape);
                let t = (p - root).dot(fall) / shape.tail.max(1e-4);
                if t < 0.15 {
                    two(bone::PELVIS, bone::TAIL, ease(-0.1, 0.1, t))
                } else if t < 0.5 {
                    two(bone::TAIL, bone::TAIL + 1, ease(0.15, 0.5, t))
                } else {
                    two(bone::TAIL + 1, bone::TAIL + 2, ease(0.5, 0.85, t))
                }
            }
            BeastPart::Leg(leg) => {
                let Some(leg) = self.legs.get(leg) else {
                    return trunk(p);
                };
                let [hip, knee, hock, _] = leg.joints;
                let (above, below) = (hip.y - knee.y, knee.y - hock.y);
                if p.y > knee.y + above * 0.5 {
                    two(
                        leg.first,
                        leg.holder,
                        ease(hip.y - above * 0.3, hip.y + above * 0.35, p.y),
                    )
                } else if p.y > hock.y + below * 0.5 {
                    let band = below.min(above) * 0.45;
                    two(
                        leg.first + 1,
                        leg.first,
                        ease(knee.y - band, knee.y + band, p.y),
                    )
                } else {
                    let band = below * 0.25;
                    two(
                        leg.first + 2,
                        leg.first + 1,
                        ease(hock.y - band, hock.y + band, p.y),
                    )
                }
            }
        }
    }
}
