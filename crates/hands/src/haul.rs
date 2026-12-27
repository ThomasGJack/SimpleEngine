//! Porter lourd (phase 202) : dans les bras, sur l'épaule, dans le dos, à deux, ou en tirant.
//!
//! Aucun point à placer : la boîte de l'objet dit où vont les mains et où il se tient contre le
//! corps. Son poids passe au porteur ([`se_physics::Burden`]) : il se penche, ralentit, s'épuise
//! et enfonce dans l'eau comme il faut.

use glam::{DVec3, Mat3, Quat, Vec3};
use se_anim::{TorsoPlace, torso_place};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    BoneSocket, EntityId, Gesture, HandTarget, LocalTransform, Parent, Transform3d, find_entity,
};
use se_physics::{
    BodyKind, Burden, CharacterController, Collider3d, ColliderShape3d, ExternalForce3d, Physics3d,
    RigidBody3d, effort,
};
use serde::{Deserialize, Serialize};

use crate::act::{Actor, Done, PALM, Pose, euler, safe};
use crate::live::{Act, Hands, Side, What};
use crate::study::own_shape;

/// Ce que porte seul un adulte entraîné, dans les bras puis sur l'épaule ou le dos (kg). Choix
/// du moteur : au-delà des 25 kg conseillés au travail (ISO 11228-1), en deçà d'un record.
const MOST: (f32, f32) = (50.0, 65.0);
/// Force de traction d'un adulte debout (N).
const PULL: f32 = 350.0;
/// Un objet plus lourd, ou plus épais dans tous les sens, se prend à deux mains (kg, m).
const HEAVY: f32 = 25.0;
const THICK: f32 = 0.3;
/// Temps laissé pour atteindre l'objet (s), et portée des mains depuis les hanches (m).
const PATIENCE: f32 = 4.0;
/// Temps après lequel des mains qui n'y arrivent pas demandent un pas de plus (s).
const SHORT: f32 = 0.8;
const REACH: f32 = 1.15;
/// L'objet tiré qui reste en arrière de cette distance échappe des mains (m).
const LOST: f32 = 0.7;
/// La main est posée quand sa paume est à cette distance de son but (m).
const TOUCHING: f32 = 0.15;

/// Façon de porter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// Dans les bras, contre le ventre.
    #[default]
    Arms,
    /// Sur l'épaule droite.
    Shoulder,
    /// Dans le dos, les mains libres.
    Back,
    /// Au sol, tiré ou poussé en marchant.
    Drag,
}

/// Étape du port.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Les mains vont à l'objet.
    #[default]
    Reach,
    /// Il monte.
    Lift,
    /// Il est porté.
    Carry,
    /// Il descend là où on le pose.
    Lower,
}

/// Objet lourd porté par tout le corps.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Haul {
    /// Objet.
    pub item: u64,
    /// Façon de porter.
    pub way: Way,
    /// Étape.
    pub stage: Stage,
    /// Temps passé dans l'étape (s).
    pub time: f32,
    /// Masse de l'objet (kg).
    pub mass: f32,
    /// Autre porteur, et si c'est lui qui conduit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<u64>,
    /// Ce porteur suit l'autre.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub follows: bool,
    /// Les mains sont sur l'objet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ready: bool,
    /// Boîte de l'objet, dans son repère à l'échelle : centre et demi-tailles (m).
    pub center: Vec3,
    /// Demi-tailles.
    pub half: Vec3,
    /// Orientation de l'objet porté, dans le repère du porteur.
    pub turn: Quat,
    /// Place de départ de l'étape : centre de la boîte et orientation, repère du porteur.
    pub from: (Vec3, Quat),
    /// Place actuelle.
    pub at: (Vec3, Quat),
    /// Où le poser (monde), et son lacet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub put: Option<(Vec3, Option<f32>)>,
}

/// `true` si le personnage peut prendre à deux mains l'objet dynamique posé près de lui : lourd ou
/// encombrant, à portée, pas plus grand qu'un meuble.
#[must_use]
pub fn liftable(world: &World, who: Entity, item: Entity) -> bool {
    let near = || {
        let (a, b) = (
            world.get::<Transform3d>(who)?,
            world.get::<Transform3d>(item)?,
        );
        let body = world.get::<RigidBody3d>(item)?;
        let shape = world.get::<Collider3d>(item)?;
        let (low, high) = shape.shape.bounds();
        let size = (high - low) * b.scale.abs();
        let mass = world.get_resource::<Physics3d>()?.mass_of(item)?;
        let gap = (b.position() - a.position()).as_vec3().with_y(0.0).length();
        Some(
            body.kind == BodyKind::Dynamic
                && (mass > HEAVY || size.min_element() > THICK)
                && size.min_element() < 1.0
                && mass < 150.0
                && gap < REACH + 0.5 * size.x.max(size.z),
        )
    };
    near().unwrap_or(false)
}

/// Rotation d'axes la plus proche de `q` : l'objet garde la face qu'il a en haut, à plat.
fn snapped(q: Quat) -> Quat {
    let m = Mat3::from_quat(q);
    let main = |v: Vec3, not: Vec3| {
        let v = v * (Vec3::ONE - not.abs());
        let a = v.abs();
        if a.x >= a.y && a.x >= a.z {
            Vec3::X * v.x.signum()
        } else if a.y >= a.z {
            Vec3::Y * v.y.signum()
        } else {
            Vec3::Z * v.z.signum()
        }
    };
    let y = main(m.y_axis, Vec3::ZERO);
    let x = main(m.x_axis, y);
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y)))
}

/// Demi-tailles d'une boîte tournée d'une rotation d'axes.
fn turned(half: Vec3, q: Quat) -> Vec3 {
    let m = Mat3::from_quat(q);
    m.x_axis.abs() * half.x + m.y_axis.abs() * half.y + m.z_axis.abs() * half.z
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Où se tient le centre d'un objet porté, dans le repère du porteur ; `half` y est aussi.
fn spot(way: Way, half: Vec3, k: f32, shared: bool, gesture: &Gesture) -> Vec3 {
    // Contre les omoplates : le dos est à 9 cm de l'axe du corps.
    let back = Vec3::new(0.0, (1.2 * k).max(0.75 * k + half.y), 0.1 * k + half.z);
    if way == Way::Back || gesture.climbs() {
        return back;
    }
    if gesture.swims() {
        // Il flotte devant le nageur, qui le pousse.
        return Vec3::new(0.0, 1.5 * k, -(0.45 * k + half.z));
    }
    match way {
        Way::Shoulder => Vec3::new(0.2 * k, 1.5 * k + half.y, 0.02 * k),
        _ => {
            let gap = if shared { 0.28 } else { 0.17 };
            let y = (0.82 * k + half.y).min(1.3 * k);
            Vec3::new(0.0, y, -(gap * k + half.z))
        }
    }
}

/// Où se posent les paumes, depuis le centre de l'objet : point et direction qui sort de sa
/// surface, dans le repère du porteur.
fn palms(way: Way, half: Vec3, k: f32, gesture: &Gesture) -> [Option<(Vec3, Vec3)>; 2] {
    if way == Way::Back || gesture.climbs() {
        return [None; 2];
    }
    let both = |f: &dyn Fn(f32) -> (Vec3, Vec3)| [Some(f(1.0)), Some(f(-1.0))];
    if way == Way::Drag {
        let y = (1.0 * k - half.y).clamp(-0.6 * half.y, 0.8 * half.y);
        let x = (0.2 * k).min(half.x * 0.8);
        return both(&|side| (Vec3::new(side * x, y, half.z), Vec3::Z));
    }
    if way == Way::Shoulder && !gesture.swims() {
        let at = Vec3::new(half.x, -0.2 * half.y, -(0.25 * k).min(half.z * 0.8));
        return [Some((at, Vec3::X)), None];
    }
    let z = half.z - (0.12 * k).min(half.z);
    if half.x < 0.32 * k {
        both(&|side| (Vec3::new(side * half.x, -0.45 * half.y, z), Vec3::X * side))
    } else {
        // Trop large pour ses bras : il le prend par-dessous.
        both(&|side| (Vec3::new(side * 0.24 * k, -half.y, z), Vec3::NEG_Y))
    }
}

/// Main à plat contre une surface dont la direction sortante est `normal`, doigts vers l'avant
/// ou vers le haut.
fn flat_hand(side: Side, normal: Vec3) -> Quat {
    let out = if side == Side::Right { normal } else { -normal };
    let along = Vec3::new(0.0, 0.25, -1.0) + Vec3::Y * normal.z.abs();
    let z = -along
        .reject_from_normalized(normal)
        .normalize_or(Vec3::NEG_Z);
    Quat::from_mat3(&Mat3::from_cols(out, z.cross(out), z))
}

impl Actor<'_> {
    /// Boîte d'un objet, dans son repère à l'échelle : centre et demi-tailles.
    fn bounds(&self, item: Entity) -> Done<(Vec3, Vec3)> {
        let scale = self.place(item)?.scale;
        if let Some(c) = self.world.get::<Collider3d>(item)
            && let ColliderShape3d::Box { half_extents } = c.shape
        {
            return Ok((c.offset * scale, half_extents * scale.abs()));
        }
        let shape = own_shape(self.world, item)?;
        let points = shape.as_flattened();
        let low = points.iter().copied().fold(Vec3::MAX, Vec3::min);
        let high = points.iter().copied().fold(Vec3::MIN, Vec3::max);
        if low.x > high.x {
            return Err("objet sans forme : lui donner un Collider3d ou un modèle".to_owned());
        }
        Ok(((low + high) * 0.5, (high - low) * 0.5))
    }

    /// `true` si une seule main n'en viendrait pas à bout.
    fn bulky(&self, item: Entity) -> bool {
        self.mass(item) > HEAVY
            || self
                .bounds(item)
                .is_ok_and(|(_, half)| 2.0 * half.min_element() > THICK)
    }

    /// Ordres qui concernent un objet lourd. `true` : l'ordre en tête est réglé, ou il attend.
    pub(crate) fn order_haul(&mut self, hands: &mut Hands) -> Option<bool> {
        let order = hands.orders.first()?.clone();
        if let Some(mut haul) = hands.haul {
            let settled = haul.stage == Stage::Carry;
            match order.act {
                Act::Drop => {
                    self.let_down(hands, What::Dropped, String::new());
                }
                Act::Put { at, yaw } if settled && !haul.follows => {
                    if haul.way == Way::Drag {
                        self.let_down(hands, What::Put, String::new());
                    } else {
                        haul.put = Some((at, yaw));
                        haul.stage = Stage::Lower;
                        haul.time = 0.0;
                        haul.from = haul.at;
                        hands.haul = Some(haul);
                    }
                }
                // Il porte déjà ce qu'on lui demande.
                Act::Lift { item, way, .. } if item == haul.item && way != Way::Drag => {
                    if haul.way != way && !haul.follows {
                        haul.way = way;
                        haul.stage = Stage::Lift;
                        haul.time = 0.0;
                        haul.from = haul.at;
                        hands.haul = Some(haul);
                    }
                }
                _ if !settled => return Some(false),
                _ => {
                    let reason = format!(
                        "porte l'objet {} de tout son corps : le poser ou le lâcher d'abord",
                        haul.item
                    );
                    self.tell(Side::Right, What::Failed, haul.item, reason);
                }
            }
            hands.orders.remove(0);
            return Some(true);
        }
        let (item, way, with) = match order.act {
            Act::Lift { item, way, with } => (item, way, with),
            Act::Take { item, grip: None } if order.hand.is_none() => {
                let entity = self.find(item).ok()?;
                if !self.bulky(entity) {
                    return None;
                }
                // Trop lourd pour ses bras : il le tire.
                let way = if self.mass(entity) > MOST.0 * hands.strength {
                    Way::Drag
                } else {
                    Way::Arms
                };
                (item, way, None)
            }
            _ => return None,
        };
        if hands.work.iter().any(Option::is_some) {
            return Some(false);
        }
        hands.orders.remove(0);
        match self.lift(hands, item, way, with) {
            Ok(haul) => hands.haul = Some(haul),
            Err(reason) => self.tell(Side::Right, What::Failed, item, reason),
        }
        Some(true)
    }

    fn lift(&mut self, hands: &Hands, id: u64, way: Way, with: Option<u64>) -> Done<Haul> {
        if hands.right.is_some() || hands.left.is_some() {
            return Err("porter lourd demande les deux mains libres".to_owned());
        }
        let item = self.find(id)?;
        if self.world.get::<Parent>(item).is_some() {
            return Err(format!("objet {id} déjà tenu ou attaché"));
        }
        let mass = self.mass(item);
        let people = if with.is_some() { 1.9 } else { 1.0 };
        let most = people * hands.strength * if way == Way::Arms { MOST.0 } else { MOST.1 };
        if way != Way::Drag && mass > most {
            return Err(format!(
                "trop lourd : {mass:.0} kg pour {most:.0} ; le tirer (drag) ou le porter à deux"
            ));
        }
        let (center, half) = self.bounds(item)?;
        let place = self.place(item)?;
        let now = self.body().quat().inverse() * place.quat();
        let mut turn = snapped(now);
        let wide = turned(half, turn);
        // Large dans les bras, long sur l'épaule ou entre deux porteurs.
        let long = way == Way::Shoulder || with.is_some();
        if way != Way::Drag
            && (wide.x > wide.z * 1.2) == long
            && (wide.x - wide.z).abs() > 0.2 * wide.x.max(wide.z)
        {
            turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) * turn;
        }
        let haul = Haul {
            item: id,
            way,
            stage: Stage::Reach,
            time: 0.0,
            mass,
            with,
            follows: false,
            ready: false,
            center,
            half,
            turn,
            from: (Vec3::ZERO, turn),
            at: (Vec3::ZERO, turn),
            put: None,
        };
        if let Some(other) = with {
            let other = self.find(other)?;
            if other == self.entity {
                return Err("porter à deux demande un autre personnage".to_owned());
            }
            let mut theirs = self.world.get::<Hands>(other).cloned().unwrap_or_default();
            if theirs.haul.is_some() || !Side::BOTH.into_iter().all(|s| theirs.free(s)) {
                return Err("l'autre porteur n'a pas les mains libres".to_owned());
            }
            let their = self.world.get::<Transform3d>(other).copied();
            let back = their.map_or(Quat::IDENTITY, |t| t.quat().inverse());
            theirs.haul = Some(Haul {
                with: Some(self.id),
                follows: true,
                turn: snapped(back * place.quat()),
                ..haul
            });
            self.world.entity_mut(other).insert(theirs);
        }
        Ok(haul)
    }

    /// Centre de l'objet et son orientation, dans le repère du personnage.
    fn seen(&self, haul: &Haul, item: Entity) -> Done<(Vec3, Quat)> {
        let t = self.place(item)?;
        let q = t.quat();
        let center = t.position() + (q * haul.center).as_dvec3();
        Ok((self.own(center), self.body().quat().inverse() * q))
    }

    /// Avance le port d'un tick et rend la pose des deux mains.
    pub(crate) fn haul(&mut self, hands: &mut Hands) -> Option<[Pose; 2]> {
        let mut haul = hands.haul?;
        match self.hauling(hands, &mut haul) {
            Ok(poses) => {
                if hands.haul.is_some() {
                    hands.haul = Some(haul);
                }
                Some(poses)
            }
            Err(reason) => {
                self.let_down(hands, What::Failed, reason);
                None
            }
        }
    }

    fn hauling(&mut self, hands: &mut Hands, haul: &mut Haul) -> Done<[Pose; 2]> {
        let item = self.find(haul.item)?;
        haul.time += self.dt;
        let gesture = self
            .world
            .get::<Gesture>(self.entity)
            .copied()
            .unwrap_or_default();
        let hand = self.hand(Side::Right)?;
        let k = hand.scale;
        let shared = haul.with.is_some();
        let partner = match haul.with {
            Some(id) => {
                let other = self.find(id)?;
                let theirs = self
                    .world
                    .get::<Hands>(other)
                    .and_then(|h| h.haul)
                    .filter(|h| h.item == haul.item);
                Some(theirs.ok_or("l'autre porteur a lâché")?)
            }
            None => None,
        };
        let (center, turn) = self.seen(haul, item)?;
        haul.at = (center, turn);
        let half = turned(haul.half, haul.turn);
        // Les mains suivent l'objet tel qu'il est, à la place qu'elles auront dessus.
        let show = palms(haul.way, half, k, &gesture);
        let scale = self.place(item)?.scale;
        let poses = Side::BOTH.map(|side| {
            let reach = show[side.index()].map(|(at, normal)| {
                let back = haul.turn.inverse();
                let at = at + normal * (PALM * k);
                HandTarget {
                    target: Some(haul.item),
                    point: (haul.center + back * at) / safe(scale),
                    normal: None,
                    turn: Some(back * flat_hand(side, normal)),
                }
            });
            Pose { reach, grasp: None }
        });
        match haul.stage {
            Stage::Reach => {
                self.face(hands, self.world_of(center));
                // Le second porteur rejoint l'autre bout. Seul, il fait le pas qui manque quand ses
                // mains n'y arrivent pas, sauf un joueur en ligne : sa machine prédit ses pas.
                let short = !haul.ready && haul.time > SHORT && !hands.steady;
                if (haul.follows || short) && haul.time < PATIENCE {
                    self.join(half, k, center);
                }
                haul.ready = Side::BOTH.into_iter().zip(&show).all(|(side, palm)| {
                    palm.is_none()
                        || self
                            .hand(side)
                            .is_ok_and(|h| h.weight > 0.9 && h.off < TOUCHING * k)
                }) && Self::near(center, half, k);
                let all = haul.ready && partner.is_none_or(|p| p.ready || p.stage != Stage::Reach);
                if haul.follows {
                    if partner.is_some_and(|p| p.stage != Stage::Reach) {
                        haul.stage = Stage::Carry;
                        haul.time = 0.0;
                    }
                } else if all {
                    if haul.time > SHORT && !hands.steady {
                        self.walk(Vec3::ZERO);
                    }
                    self.pick_up(haul, item)?;
                } else if haul.time > PATIENCE {
                    let far = Vec3::new(center.x, 0.0, center.z).length() - half.z;
                    return Err(if haul.ready {
                        "l'autre porteur n'atteint pas l'objet : le placer à l'autre bout"
                            .to_owned()
                    } else {
                        format!(
                            "objet {} hors de portée des mains (à {far:.1} m) : s'approcher, face à lui",
                            haul.item
                        )
                    });
                }
            }
            _ if haul.follows => {
                self.follow(haul, half, k, center)?;
            }
            Stage::Lift | Stage::Carry if haul.way == Way::Drag => {
                self.pull(haul, half, k, item)?
            }
            Stage::Lift | Stage::Carry => {
                let ours = self
                    .world
                    .get::<Parent>(item)
                    .is_some_and(|p| p.id.0 == self.id);
                if !ours {
                    return Err("l'objet lui a été pris".to_owned());
                }
                let goal = spot(haul.way, half, k, shared, &gesture);
                // Dans le dos, il suit le buste, qui se penche, s'accroupit et nage à plat ventre.
                let on_back = haul.way == Way::Back || gesture.climbs();
                let strapped = self.world.get::<BoneSocket>(item).is_some();
                if on_back && strapped && haul.stage == Stage::Carry {
                    self.weigh(hands, haul, half);
                    return Ok(poses);
                }
                let torso = on_back
                    .then(|| torso_place(self.world, self.entity))
                    .flatten();
                let (goal, turn) = torso.map_or((goal, haul.turn), |t| {
                    (t.at + t.turn * (goal - t.standing), t.turn * haul.turn)
                });
                let next = if haul.stage == Stage::Lift {
                    let span = 0.7 + haul.mass / 40.0;
                    let t = haul.time / span;
                    if t >= 1.0 {
                        haul.stage = Stage::Carry;
                    }
                    // Vers l'épaule ou le dos, il passe d'abord devant le ventre.
                    let front = spot(Way::Arms, half, k, shared, &gesture);
                    let at = if matches!(haul.way, Way::Shoulder | Way::Back) {
                        let (a, b) = (ease(t * 2.0), ease(t * 2.0 - 1.0));
                        let side = Vec3::new(0.45 * k + half.x, 0.2 * k, -0.1 * k);
                        let round = side * (std::f32::consts::PI * b).sin() * 0.8;
                        haul.from.0.lerp(front, a).lerp(goal, b) + round
                    } else {
                        haul.from.0.lerp(goal, ease(t))
                    };
                    (at, haul.from.1.slerp(turn, ease(t * 1.5)))
                } else {
                    // Grimper le passe dans le dos, nager le pousse devant : sans saut.
                    let gap = goal - haul.at.0;
                    let step = (2.2 * k * self.dt / gap.length().max(1e-6)).min(1.0);
                    if let Some(torso) = torso
                        && step >= 1.0
                    {
                        self.strap(haul, item, &torso, goal)?;
                        self.weigh(hands, haul, half);
                        return Ok(poses);
                    }
                    (haul.at.0 + gap * step, haul.at.1.slerp(turn, step.max(0.3)))
                };
                self.settle(haul, item, next)?;
            }
            Stage::Lower => {
                let (at, yaw) = haul.put.unwrap_or_default();
                let q = Quat::from_rotation_y(yaw.map_or_else(
                    || {
                        (self.body().quat() * haul.turn)
                            .to_euler(glam::EulerRot::YXZ)
                            .0
                    },
                    f32::to_radians,
                ));
                let q = yaw.map_or(self.body().quat() * haul.turn, |_| q);
                let goal = self.own(at.as_dvec3() + (q * haul.center).as_dvec3());
                if goal.with_y(0.0).length() > (REACH + 0.3) * k + half.z {
                    return Err(format!(
                        "endroit trop loin pour le poser : {:.1} m",
                        goal.with_y(0.0).length()
                    ));
                }
                let own = self.body().quat().inverse() * q;
                let t = haul.time / (0.7 + haul.mass / 40.0);
                let lifted = Vec3::Y * (0.12 * k * (std::f32::consts::PI * t.min(1.0)).sin());
                let next = (
                    haul.from.0.lerp(goal, ease(t)) + lifted,
                    haul.from.1.slerp(own, ease(t)),
                );
                self.settle(haul, item, next)?;
                if t >= 1.0 {
                    self.let_down(hands, What::Put, String::new());
                }
            }
        }
        if haul.stage != Stage::Reach && (shared || haul.way == Way::Drag) {
            self.square_up(haul, center);
        }
        self.weigh(hands, haul, half);
        Ok(poses)
    }

    /// L'objet est à portée des bras, baissé ou debout.
    fn near(center: Vec3, half: Vec3, k: f32) -> bool {
        center.with_y(0.0).length() - half.z.max(half.x) < REACH * k && center.y < 2.2 * k
    }

    fn pick_up(&mut self, haul: &mut Haul, item: Entity) -> Done<()> {
        haul.stage = Stage::Lift;
        haul.time = 0.0;
        haul.from = haul.at;
        if haul.way == Way::Drag {
            if !self
                .world
                .get::<RigidBody3d>(item)
                .is_some_and(|b| b.kind == BodyKind::Dynamic)
            {
                return Err(format!(
                    "objet {} immobile : lui donner un RigidBody3d dynamique pour le tirer",
                    haul.item
                ));
            }
        } else {
            let local = self.local(haul, haul.at, item)?;
            se_ecs::attach(self.world, item, self.entity, Some(local))
                .map_err(|e| e.to_string())?;
        }
        let how = match haul.way {
            Way::Arms if haul.with.is_some() => "à deux",
            Way::Arms => "dans les bras",
            Way::Shoulder => "sur l'épaule",
            Way::Back => "dans le dos",
            Way::Drag => "tiré",
        };
        self.tell(
            Side::Right,
            What::Taken,
            haul.item,
            format!("{how}, {:.0} kg", haul.mass),
        );
        Ok(())
    }

    fn local(&self, haul: &Haul, (at, turn): (Vec3, Quat), item: Entity) -> Done<LocalTransform> {
        let scale = self.body().scale;
        Ok(LocalTransform::D3(Transform3d {
            translation: (at - turn * haul.center) / safe(scale),
            rotation: euler(turn),
            scale: self.place(item)?.scale / safe(scale),
            ..Transform3d::IDENTITY
        }))
    }

    /// Place l'objet contre le corps ; rien n'est écrit s'il y est déjà.
    fn settle(&mut self, haul: &mut Haul, item: Entity, next: (Vec3, Quat)) -> Done<()> {
        let strapped = self.world.get::<BoneSocket>(item).is_some();
        let moved = next.0.distance(haul.at.0) > 1e-3 || next.1.angle_between(haul.at.1) > 2e-3;
        if moved || strapped {
            if strapped {
                self.world.entity_mut(item).remove::<BoneSocket>();
            }
            let local = self.local(haul, next, item)?;
            se_ecs::attach(self.world, item, self.entity, Some(local))
                .map_err(|e| e.to_string())?;
            haul.at = next;
        }
        Ok(())
    }

    /// Attache l'objet au buste, `at` étant sa place contre le dos dans le repère du personnage.
    fn strap(&mut self, haul: &Haul, item: Entity, torso: &TorsoPlace, at: Vec3) -> Done<()> {
        let seat = torso.turn.inverse() * (at - torso.at);
        let local = self.local(haul, (seat, haul.turn), item)?;
        let scale = safe(self.body().scale);
        let mut socket = BoneSocket::new("torse");
        socket.frame = Transform3d {
            translation: torso.at / scale,
            rotation: euler(torso.turn),
            ..Transform3d::IDENTITY
        };
        self.world.entity_mut(item).insert(socket);
        se_ecs::attach(self.world, item, self.entity, Some(local)).map_err(|e| e.to_string())
    }

    /// Le second porteur va à l'autre bout.
    fn join(&mut self, half: Vec3, k: f32, center: Vec3) {
        let flat = center.with_y(0.0);
        let want = half.z + 0.3 * k;
        let gap = flat.length() - want;
        if gap > 0.05 {
            self.walk(flat.normalize_or_zero() * gap.min(1.0));
        } else {
            self.walk(Vec3::ZERO);
        }
    }

    /// Le second porteur garde sa place par rapport à l'objet.
    fn follow(&mut self, haul: &Haul, half: Vec3, k: f32, center: Vec3) -> Done<()> {
        let flat = center.with_y(0.0);
        if flat.length() > half.z + 1.2 * k {
            return Err(format!("n'a pas suivi : objet {} lâché", haul.item));
        }
        // Sa place : dans l'axe de l'objet, face au premier porteur.
        let other = self.find(haul.with.unwrap_or_default())?;
        let lead = self.own(self.place(other)?.position()).with_y(0.0);
        let axis = (flat - lead).normalize_or(Vec3::Z);
        self.walk(flat + axis * (half.z + 0.28 * k));
        Ok(())
    }

    /// À deux, chacun reste face à l'objet : le second le regarde, le premier tourne doucement
    /// et recule sans se retourner.
    fn square_up(&mut self, haul: &Haul, center: Vec3) {
        let ahead = self.body().quat() * Vec3::NEG_Z;
        let toward = self.body().quat() * center.with_y(0.0);
        let dt = self.dt;
        let Some(mut c) = self.world.get_mut::<CharacterController>(self.entity) else {
            return;
        };
        let wish = c.input.wish.normalize_or_zero();
        let goal = if haul.follows {
            toward
        } else if wish.dot(ahead) > -0.3 && wish != Vec3::ZERO {
            wish
        } else {
            ahead
        };
        let angle = ahead.with_y(0.0).angle_between(goal.with_y(0.0));
        let most = if haul.follows { 3.0 } else { 0.6 } * dt;
        let side = ahead.cross(goal).y.signum();
        let turn = Quat::from_rotation_y(side * angle.min(most));
        c.input.facing = Some(turn * ahead);
        c.input.strafes = true;
    }

    /// Fait marcher ce personnage vers `to` (son repère, m), s'il n'est pas conduit par un joueur.
    fn walk(&mut self, to: Vec3) {
        let body = self.body();
        let ahead = body.quat() * to;
        if let Some(mut c) = self.world.get_mut::<CharacterController>(self.entity) {
            c.input.wish = if to.length() < 0.03 {
                Vec3::ZERO
            } else {
                (ahead * 4.0).clamp_length_max(1.4)
            };
        } else if let Some(mut t) = self.world.get_mut::<Transform3d>(self.entity) {
            let step = ahead.clamp_length_max(1.4 * self.dt);
            let at = t.position() + step.as_dvec3();
            t.set_position(at);
        }
    }

    /// Tire ou pousse l'objet au sol : un effort qui le ramène devant les pieds.
    fn pull(&mut self, haul: &mut Haul, half: Vec3, k: f32, item: Entity) -> Done<()> {
        haul.stage = Stage::Carry;
        let gap = Vec3::new(0.0, 0.0, -(0.5 * k + half.z)) - haul.at.0.with_y(0.0);
        if gap.length() > LOST * k {
            return Err("l'objet lui a échappé des mains".to_owned());
        }
        let walker = self
            .world
            .get::<CharacterController>(self.entity)
            .map_or(Vec3::ZERO, |c| c.state.moving);
        let speed = self
            .world
            .get::<RigidBody3d>(item)
            .map_or(Vec3::ZERO, |b| b.velocity);
        // Il ne tire que si l'objet est en retard, et le retient s'il part trop vite.
        let strain = if gap.length() > 0.02 * k {
            let away = speed - walker;
            let fast = away - away.clamp_length_max(0.6);
            self.body().quat() * gap * (150.0 * haul.mass) - fast * (10.0 * haul.mass)
        } else {
            Vec3::ZERO
        };
        let force = strain.with_y(0.0).clamp_length_max(PULL);
        if self.world.get::<ExternalForce3d>(item).is_none() {
            self.world
                .entity_mut(item)
                .insert(ExternalForce3d::default());
        }
        if let Some(mut f) = self.world.get_mut::<ExternalForce3d>(item) {
            f.add(force, Vec3::ZERO);
        }
        haul.from.0.x += (force.length() - haul.from.0.x) * 0.2;
        Ok(())
    }

    /// Fait peser l'objet sur le corps.
    fn weigh(&mut self, hands: &Hands, haul: &Haul, half: Vec3) {
        if hands.haul.is_none() || haul.stage == Stage::Reach {
            return;
        }
        let share = if haul.with.is_some() { 0.5 } else { 1.0 };
        let held = if haul.way == Way::Drag {
            let mass = self
                .world
                .get::<CharacterController>(self.entity)
                .map_or(75.0, |c| c.config.mass);
            // `from.x` : effort de traction lissé (N).
            let load = effort::towing(mass, haul.from.0.x);
            Burden {
                mass: (load / 2.0).round() * 2.0,
                volume: 0.0,
                ahead: 0.0,
                ..Burden::default()
            }
        } else {
            Burden {
                mass: haul.mass * share,
                volume: 8000.0 * half.element_product() * share,
                ahead: ((-haul.at.0.z) * 20.0).round() / 20.0,
                ..Burden::default()
            }
        };
        self.bear(held);
    }

    /// Écrit ce que tiennent les mains, sans toucher au sac que porte déjà le personnage.
    pub(crate) fn bear(&mut self, held: Burden) {
        let held = [held.mass, held.volume, held.ahead];
        let was = self.world.get::<Burden>(self.entity).copied();
        if was.map_or([0.0; 3], |b| b.held) == held {
            return;
        }
        let next = Burden {
            held,
            ..was.unwrap_or_default()
        };
        let mut entity = self.world.entity_mut(self.entity);
        if next == Burden::default() {
            entity.remove::<Burden>();
        } else {
            entity.insert(next);
        }
    }

    /// L'objet quitte le corps, là où il est.
    fn let_down(&mut self, hands: &mut Hands, what: What, detail: String) {
        let Some(haul) = hands.haul.take() else {
            return;
        };
        if let Some(item) = find_entity(self.world, EntityId(haul.item)) {
            let ours = self
                .world
                .get::<Parent>(item)
                .is_some_and(|p| p.id.0 == self.id);
            if ours {
                let speed = self
                    .world
                    .get::<CharacterController>(self.entity)
                    .map_or(Vec3::ZERO, |c| c.state.moving);
                self.set_free(item, if what == What::Put { Vec3::ZERO } else { speed });
            }
        }
        if (haul.with.is_some() || haul.way == Way::Drag)
            && let Some(mut c) = self.world.get_mut::<CharacterController>(self.entity)
        {
            c.input.facing = None;
            c.input.strafes = false;
        }
        // Le second porteur s'arrête, et l'autre le voit au tick suivant.
        if haul.follows || (haul.stage == Stage::Reach && !hands.steady) {
            self.walk(Vec3::ZERO);
        }
        self.bear(Burden::default());
        if !haul.follows || what == What::Failed {
            self.tell(Side::Right, what, haul.item, detail);
        }
    }
}

/// Place du second porteur pour porter un objet long de `half_z` (m), face au premier : à cette
/// distance devant lui.
#[must_use]
pub fn partner_distance(half_z: f32) -> f32 {
    2.0 * half_z + 0.56
}

/// Point du monde d'où porter un objet : devant lui, à portée.
#[must_use]
pub fn stand_before(item: DVec3, from: DVec3, half: f32) -> DVec3 {
    let way = (from - item).with_y(0.0).normalize_or(DVec3::Z);
    item + way * f64::from(half + 0.4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crate_keeps_its_top_up() {
        let q = Quat::from_rotation_y(0.4) * Quat::from_rotation_x(0.1);
        let s = snapped(q);
        assert!((s * Vec3::Y).dot(Vec3::Y) > 0.999, "{s}");
        let half = turned(Vec3::new(0.1, 0.2, 0.3), Quat::from_rotation_y(1.571));
        assert!(half.abs_diff_eq(Vec3::new(0.3, 0.2, 0.1), 1e-3), "{half}");
    }
}
