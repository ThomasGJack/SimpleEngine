//! Phase 127 : mains posées, regard et objets tenus.
//!
//! Les intentions ([`Reach`], [`LookAt`], [`BoneSocket`]) viennent de `se_ecs` ; ce module en
//! tire une pose, en tout petit nombre d'étapes :
//!
//! 1. à chaque pas, [`step_body`] retrouve les cibles, décide si elles sont à portée d'un corps
//!    humain et fait avancer les ressorts critiques de [`BodyState`] (aucun à-coup, même
//!    résultat quelle que soit la cadence : la solution du ressort est exacte) ;
//! 2. à l'affichage, [`apply_body`] tourne le buste et la tête, puis amène les mains par l'IK à
//!    deux os, paume contre la surface ;
//! 3. [`step_sockets`] place le repère des objets tenus sur leur os, [`held_transforms`] donne
//!    leur place à l'instant affiché.
//!
//! Rien ici n'est envoyé sur le réseau : chaque machine refait le même calcul.

use std::collections::HashMap;

use glam::{DVec3, EulerRot, Mat3, Mat4, Quat, Vec3};
use se_command::EntityId;
use se_core::{FixedStep, PreviousTransform3d, SceneOrder};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With};
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{BoneSocket, Grasp, HandTarget, LookAt, Model3d, Parent, Reach, Transform3d};
use se_physics::{ColliderShape3d, Physics3d, QueryFilter3d};

use crate::anatomy::BodyPart;
use crate::assets::AnimAssets;
use crate::eval::{base_pose, evaluate_entity};
use crate::ik::{align_hinge, two_bone_ik};
use crate::pose::LocalPose;
use crate::retarget::standard_name;
use crate::skeleton::Skeleton;

/// Noms d'os compris par [`BoneSocket`] en plus des noms exacts du modèle.
pub const BONE_ALIASES: [&str; 5] = ["main_droite", "main_gauche", "tete", "torse", "bassin"];

/// Pulsation du ressort des mains (rad/s) : geste fini en un tiers de seconde.
const HAND_OMEGA: f32 = 14.0;
/// Pas d'un trajet suivi sans retard, par tick (m et radians).
const STRIDE: (f32, f32) = (0.065, 0.12);
/// Pulsation du ressort qui baisse le corps (rad/s).
const STOOP_OMEGA: f32 = 7.0;
/// Pulsation du ressort du regard (rad/s).
const GAZE_OMEGA: f32 = 9.0;
/// Pulsation du ressort des doigts (rad/s) : une main se ferme en un cinquième de seconde.
const FINGER_OMEGA: f32 = 24.0;
/// Rotation maximale tête + buste, puis angle où le personnage renonce (degrés).
const GAZE_YAW: f32 = 85.0;
const GAZE_GIVE_UP: f32 = 115.0;
/// Part du buste dans la rotation du regard.
const GAZE_TORSO: f32 = 0.25;
/// Flexion et extension maximales du cou (degrés).
const GAZE_DOWN: f32 = 50.0;
const GAZE_UP: f32 = 45.0;
/// Inclinaison maximale du buste pour atteindre un objet (radians).
const LEAN: f32 = 0.44;
/// Flexion maximale du poignet (radians).
const WRIST: f32 = 1.13;

/// Valeur ramenée vers un but par un ressort critique : la solution exacte de
/// `x'' = −2ωx' − ω²(x − but)`, donc indépendante du pas.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Spring {
    value: f32,
    rate: f32,
    goal: f32,
}

impl Spring {
    fn after(self, omega: f32, dt: f32) -> Self {
        let offset = self.value - self.goal;
        let slope = self.rate + omega * offset;
        let decay = (-omega * dt).exp();
        Self {
            value: self.goal + (offset + slope * dt) * decay,
            rate: (self.rate - omega * slope * dt) * decay,
            goal: self.goal,
        }
    }

    fn still(self) -> bool {
        (self.value - self.goal).abs() < 1e-3 && self.rate.abs() < 1e-2
    }
}

/// Une main en mouvement.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct HandState {
    /// Dernier but connu (gardé le temps de lâcher).
    target: Option<HandTarget>,
    entity: Option<Entity>,
    /// But du tick précédent, quand la main suit un trajet : elle y est, sans retard.
    before: Option<HandTarget>,
    weight: Spring,
    /// Écart entre l'ancien et le nouveau but, résorbé en douceur (repère du personnage).
    slide: [Spring; 3],
    /// Même chose pour l'orientation d'une prise : vecteur rotation, dans le même repère.
    twist: [Spring; 3],
    /// Angles des doigts (radians) et part de la prise dans leur pose.
    fingers: [[Spring; 4]; 5],
    clasp: Spring,
}

/// `true` si le but avance d'un petit pas : la main suit un trajet au lieu de changer de but.
fn follows(old: &HandTarget, new: &HandTarget) -> bool {
    let (Some(a), Some(b)) = (old.turn, new.turn) else {
        return false;
    };
    old.point.distance(new.point) < STRIDE.0 && a.angle_between(b) < STRIDE.1
}

/// But d'une main dans le monde.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Goal {
    /// Point à toucher.
    pub(crate) at: Vec3,
    /// Direction sortante de la surface.
    pub(crate) normal: Option<Vec3>,
    /// Orientation complète de la main.
    pub(crate) turn: Option<Quat>,
}

/// État local des gestes : ressorts en cours. Jamais sauvegardé ni envoyé.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct BodyState {
    /// Main droite, puis gauche.
    hands: [HandState; 2],
    yaw: Spring,
    pitch: Spring,
    gaze: Spring,
    lost: bool,
    /// De combien le corps se baisse, 0 à 1 ([`crate::stoop`]).
    stoop: Spring,
    /// Ticks passés sans que rien ne change : les mains dorment ([`hands_rest`]).
    rest: u32,
}

impl BodyState {
    /// `true` si chaque main tient sa place par rapport au corps, ressorts arrêtés.
    fn settled(
        &self,
        own: Option<EntityId>,
        wanted: &[Option<HandTarget>; 2],
        clasps: &[Option<se_ecs::HandGrip>; 2],
    ) -> bool {
        self.gaze.goal == 0.0
            && self.gaze.still()
            && self.stoop.still()
            && self.hands.iter().enumerate().all(|(i, hand)| {
                let held = f32::from(u8::from(wanted[i].is_some()));
                hand.before.is_none()
                    && wanted[i].is_none_or(|w| {
                        hand.target == Some(w) && w.target.is_some_and(|t| own == Some(EntityId(t)))
                    })
                    && hand.weight.goal == held
                    && hand.weight.still()
                    && hand.clasp.goal == f32::from(u8::from(clasps[i].is_some()))
                    && hand.clasp.still()
                    && hand.slide.iter().chain(&hand.twist).all(|s| s.still())
                    && hand.fingers.iter().flatten().all(|s| s.still())
                    && clasps[i].is_none_or(|g| {
                        let posture = crate::fingers::posture_of(&g.fingers);
                        hand.fingers
                            .iter()
                            .flatten()
                            .zip(posture.as_flattened())
                            .all(|(s, goal)| s.goal == *goal)
                    })
            })
    }
}

/// Une main endormie est revue de temps en temps : l'épaule bouge avec l'animation. L'image,
/// elle, suit toujours la pose affichée.
const RECHECK: u32 = 64;

/// `true` quand les mains gardent leur place par rapport au corps : ce qu'elles tiennent aussi,
/// et rien n'est à recalculer.
#[must_use]
pub fn hands_rest(world: &World, entity: Entity) -> bool {
    world.get::<BodyState>(entity).is_some_and(|s| s.rest > 3)
}

/// Bras d'un squelette et repère de sa main.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Arm {
    /// Bras, avant-bras, main.
    pub(crate) chain: [usize; 3],
    /// Repère de la main (voir [`BoneSocket`]) dans celui de l'os.
    pub(crate) grip: Quat,
    /// Côté : +1 à droite, −1 à gauche.
    pub(crate) side: f32,
    /// Longueur du bras et de l'avant-bras (m, modèle à l'échelle 1).
    pub(crate) length: f32,
    /// Distance du poignet au creux de la paume (m).
    pub(crate) palm: f32,
}

/// Ce que les gestes ont besoin de savoir d'un squelette humanoïde.
#[derive(Debug, Clone)]
pub(crate) struct Rig {
    pub(crate) rest: Vec<Mat4>,
    pub(crate) arms: [Option<Arm>; 2],
    pub(crate) torso: Option<usize>,
    pub(crate) head: Option<usize>,
}

pub(crate) fn rotation(m: &Mat4) -> Quat {
    m.to_scale_rotation_translation().1.normalize()
}

pub(crate) fn position(m: &Mat4) -> Vec3 {
    m.w_axis.truncate()
}

/// Os standard (`main.D`, `tete`…) d'un squelette du moteur ou Mixamo.
pub(crate) fn standard_bone(skeleton: &Skeleton, name: &str) -> Option<usize> {
    skeleton.node_index(name).or_else(|| {
        skeleton
            .nodes
            .iter()
            .position(|n| standard_name(&n.name) == Some(name))
    })
}

/// Chaîne d'un bras (bras, avant-bras, main). Le côté vient de la géométrie, pas du nom : le
/// modèle regarde −Z, sa droite est donc du côté +X.
pub(crate) fn arm_chain(skeleton: &Skeleton, rest: &[Mat4], right: bool) -> Option<[usize; 3]> {
    ["G", "D"]
        .iter()
        .filter_map(|side| {
            Some([
                standard_bone(skeleton, &format!("bras.{side}"))?,
                standard_bone(skeleton, &format!("avant-bras.{side}"))?,
                standard_bone(skeleton, &format!("main.{side}"))?,
            ])
        })
        .find(|chain| {
            rest.get(chain[2])
                .is_some_and(|m| (m.w_axis.x > 0.0) == right)
        })
}

impl Rig {
    pub(crate) fn new(skeleton: &Skeleton) -> Self {
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let arm = |right: bool| -> Option<Arm> {
            let chain = arm_chain(skeleton, &rest, right)?;
            let [a, b, c] = chain.map(|i| rest.get(i).map_or(Vec3::ZERO, position));
            let fingers = (c - b).try_normalize()?;
            // Bras le long du corps ou à l'horizontale : le pouce est vers l'avant.
            let thumb = (Vec3::NEG_Z - fingers * Vec3::NEG_Z.dot(fingers)).try_normalize()?;
            let axes = Mat3::from_cols(thumb.cross(-fingers), thumb, -fingers);
            let forearm = (c - b).length();
            Some(Arm {
                chain,
                grip: rotation(rest.get(chain[2])?).inverse() * Quat::from_mat3(&axes),
                side: if right { 1.0 } else { -1.0 },
                length: (b - a).length() + forearm,
                palm: forearm * 0.22,
            })
        };
        Self {
            arms: [arm(true), arm(false)],
            torso: standard_bone(skeleton, "torse"),
            head: standard_bone(skeleton, "tete"),
            rest,
        }
    }

    /// Repère d'un objet tenu par l'os `name` (monde), d'après la pose `globals`.
    fn socket(&self, skeleton: &Skeleton, globals: &[Mat4], name: &str) -> Option<(Vec3, Quat)> {
        let hand = match name {
            "main_droite" => self.arms[0],
            "main_gauche" => self.arms[1],
            _ => None,
        };
        let bone = hand
            .map(|a| a.chain[2])
            .or_else(|| standard_bone(skeleton, name))?;
        let hand = hand.or_else(|| self.arms.into_iter().flatten().find(|a| a.chain[2] == bone));
        let global = globals.get(bone)?;
        Some(match hand {
            Some(arm) => {
                let axes = rotation(global) * arm.grip;
                // Le modèle peut être à l'échelle (Mixamo en centimètres, personnage agrandi).
                let elbow = globals.get(arm.chain[1]).map_or(Vec3::ZERO, position);
                let rest = (position(&self.rest[arm.chain[2]])
                    - position(&self.rest[arm.chain[1]]))
                .length();
                let scale = (position(global) - elbow).length() / rest.max(1e-6);
                (
                    position(global) + axes * Vec3::NEG_Z * (arm.palm * scale),
                    axes,
                )
            }
            None => (
                position(global),
                rotation(global) * rotation(self.rest.get(bone)?).inverse(),
            ),
        })
    }
}

pub(crate) fn set_global_rotation(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    root: Mat4,
    i: usize,
    to: Quat,
) {
    let globals = pose.globals(skeleton, root);
    let parent = skeleton
        .nodes
        .get(i)
        .and_then(|n| n.parent)
        .and_then(|p| globals.get(p))
        .copied()
        .unwrap_or(root);
    if let Some(n) = pose.nodes.get_mut(i) {
        n.rotation = (rotation(&parent).inverse() * to).normalize();
    }
}

/// Transform affiché d'une entité : interpolé entre deux ticks quand `alpha` est donné.
fn shown_transform(world: &World, entity: Entity, alpha: Option<f32>) -> Option<Transform3d> {
    let current = world.get::<Transform3d>(entity)?;
    Some(match (alpha, world.get::<PreviousTransform3d>(entity)) {
        (Some(alpha), Some(previous)) => previous.0.lerp(current, alpha),
        _ => *current,
    })
}

fn yaw_pitch(dir: Vec3) -> (f32, f32) {
    let flat = dir.x.hypot(dir.z);
    (
        (-dir.x).atan2(-dir.z).to_degrees(),
        dir.y.atan2(flat).to_degrees(),
    )
}

/// But d'une main dans le monde : point et direction sortante de la surface.
fn hand_goal(world: &World, hand: &HandState, alpha: Option<f32>, origin: DVec3) -> Option<Goal> {
    let mut target = hand.target?;
    if let (Some(alpha), Some(old)) = (alpha, hand.before) {
        target.point = old.point.lerp(target.point, alpha);
        if let (Some(a), Some(b)) = (old.turn, target.turn) {
            target.turn = Some(a.slerp(b, alpha));
        }
    }
    let straight = |q: Quat| q.is_finite().then(|| q.normalize());
    if target.target.is_none() {
        return Some(Goal {
            at: (target.point.as_dvec3() - origin).as_vec3(),
            normal: target.normal.and_then(Vec3::try_normalize),
            turn: target.turn.and_then(straight),
        });
    }
    let t = shown_transform(world, hand.entity?, alpha)?.seen_from(origin);
    Some(Goal {
        at: t.matrix().transform_point3(target.point),
        normal: target.normal.and_then(|n| (t.quat() * n).try_normalize()),
        turn: target.turn.and_then(straight).map(|q| t.quat() * q),
    })
}

/// Point que regarde `look`.
fn gaze_goal(world: &World, look: &LookAt, target: Option<Entity>, origin: DVec3) -> Option<Vec3> {
    if look.target.is_none() {
        return look.point.map(|p| (p.as_dvec3() - origin).as_vec3());
    }
    let target = target?;
    let t = world.get::<Transform3d>(target)?.seen_from(origin);
    if let Some(offset) = look.point {
        return Some(t.matrix().transform_point3(offset));
    }
    // Un personnage : ses yeux, un peu au-dessus de l'os de la tête.
    let eyes = world.get::<Model3d>(target).and_then(|m| {
        let skeleton = world
            .get_resource::<AnimAssets>()?
            .skeleton(&m.model)
            .ok()?;
        let rest = LocalPose::rest(&skeleton).globals(&skeleton, Mat4::IDENTITY);
        rest.get(standard_bone(&skeleton, "tete")?)
            .map(|head| position(head) + Vec3::Y * EYES)
    });
    Some(t.matrix().transform_point3(eyes.unwrap_or(Vec3::ZERO)))
}

/// Hauteur des yeux au-dessus de l'os de la tête (m).
const EYES: f32 = 0.1;

/// Entités du monde miroir par identifiant réseau (client) : retrouvées une fois.
#[derive(Resource, Default)]
struct MirrorIndex(HashMap<u64, Entity>);

/// Entité citée par un composant : `EntityId` sur la machine qui décide, identifiant réseau
/// (`SceneOrder` du monde miroir) chez un client.
fn resolve(world: &mut World, id: u64, authority: bool) -> Option<Entity> {
    if authority {
        return se_ecs::find_entity(world, EntityId(id));
    }
    let known = world
        .get_resource::<MirrorIndex>()
        .and_then(|m| m.0.get(&id).copied())
        .filter(|e| world.get::<SceneOrder>(*e).is_some_and(|o| o.0 == id));
    if known.is_some() {
        return known;
    }
    let mut query = world.query::<(Entity, &SceneOrder)>();
    let map: HashMap<u64, Entity> = query.iter(world).map(|(e, o)| (o.0, e)).collect();
    let found = map.get(&id).copied();
    world.insert_resource(MirrorIndex(map));
    found
}

/// Entité citée par le composant d'une autre ; `authority` : ce monde est celui de la machine qui décide.
pub fn cited_entity(world: &mut World, id: u64, authority: bool) -> Option<Entity> {
    resolve(world, id, authority)
}

/// `true` si l'entité a un geste demandé ou en cours.
pub(crate) type HasBody = Or<(With<Reach>, With<LookAt>, With<Grasp>, With<BodyState>)>;

/// Un pas des gestes : cibles, portée, ressorts. `dt` en secondes.
pub(crate) fn step_body(world: &mut World, dt: f32, authority: bool) {
    let mut query = world.query_filtered::<Entity, (HasBody, With<Model3d>)>();
    let mut entities: Vec<Entity> = query.iter(world).collect();
    entities.sort_unstable();
    for entity in entities {
        let reach = world.get::<Reach>(entity).copied().unwrap_or_default();
        let look = world.get::<LookAt>(entity).copied();
        let grasp = world.get::<Grasp>(entity).copied().unwrap_or_default();
        let clasps = [grasp.right, grasp.left];
        let wanted = [reach.right, reach.left];
        let own = world.get::<EntityId>(entity).copied();
        let asleep = look.is_none()
            && wanted != [None, None]
            && world
                .get::<crate::ActiveRagdoll>(entity)
                .is_none_or(|r| !r.drives_pose())
            && world
                .get::<BodyState>(entity)
                .is_some_and(|s| s.settled(own, &wanted, &clasps));
        let mut review = true;
        if let Some(mut state) = world.get_mut::<BodyState>(entity) {
            // Deux personnages ne sont pas revus au même tick.
            state.rest = match (asleep, state.rest) {
                (false, _) => 0,
                (true, 0) => 1,
                (true, 3) => 4 + own.map_or(0, |id| id.0 % 59) as u32,
                (true, n) => n.checked_add(1).unwrap_or(4),
            };
            review = state.rest <= 3 || state.rest.is_multiple_of(RECHECK);
        }
        if !review {
            continue;
        }
        let mut state = world.get::<BodyState>(entity).cloned().unwrap_or_default();
        let mut entities = [None; 2];
        for (found, hand) in entities.iter_mut().zip(&wanted) {
            *found = hand
                .and_then(|h| h.target)
                .and_then(|id| resolve(world, id, authority));
        }
        let watched = look
            .and_then(|l| l.target)
            .and_then(|id| resolve(world, id, authority));
        advance_body(
            world, entity, &mut state, &wanted, entities, look, watched, clasps, dt,
        );
        let idle = |s: Spring| s.goal == 0.0 && s.still();
        let done = wanted == [None, None]
            && clasps == [None, None]
            && look.is_none()
            && idle(state.gaze)
            && idle(state.stoop)
            && state.hands.iter().all(|h| idle(h.weight) && idle(h.clasp));
        if done {
            world.entity_mut(entity).remove::<BodyState>();
        } else if world.get::<BodyState>(entity) != Some(&state) {
            world.entity_mut(entity).insert(state);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn advance_body(
    world: &World,
    entity: Entity,
    state: &mut BodyState,
    wanted: &[Option<HandTarget>; 2],
    targets: [Option<Entity>; 2],
    look: Option<LookAt>,
    watched: Option<Entity>,
    clasps: [Option<se_ecs::HandGrip>; 2],
    dt: f32,
) {
    let (Some(assets), Ok(e)) = (world.get_resource::<AnimAssets>(), world.get_entity(entity))
    else {
        return;
    };
    let Some(model) = e.get::<Model3d>() else {
        return;
    };
    let Ok(skeleton) = assets.skeleton(&model.model) else {
        return;
    };
    let rig = Rig::new(&skeleton);
    let (origin, root) = crate::system::frame_of(world, entity);
    let globals = base_pose(
        (world, assets),
        &model.model,
        &skeleton,
        &e,
        0.0,
        (origin, root, 1.0),
    )
    .globals(&skeleton, root);
    let inverse = root.inverse();
    let forward = root.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
    // Ragdoll en cours : les mains et le regard sont lâchés.
    let limp = e
        .get::<crate::ActiveRagdoll>()
        .is_some_and(crate::ActiveRagdoll::drives_pose);

    let bend = crate::stoop::Stoop::of(&skeleton, &rig, &globals, &root);
    let scale = root.transform_vector3(Vec3::X).length().max(1e-6);
    let mut stoop = 0.0f32;
    for (i, hand) in state.hands.iter_mut().enumerate() {
        let before = hand_goal(world, hand, None, origin);
        if let Some(target) = wanted[i] {
            let changed = hand.target != Some(target) || hand.entity != targets[i];
            hand.before = hand.target.filter(|old| {
                changed
                    && hand.entity == targets[i]
                    && hand.weight.value > 0.95
                    && follows(old, &target)
            });
            let changed = changed && hand.before.is_none();
            hand.target = Some(target);
            hand.entity = targets[i];
            if changed && hand.weight.value > 0.05 {
                if let (Some(old), Some(new)) = (before, hand_goal(world, hand, None, origin)) {
                    let jump = inverse.transform_vector3(old.at - new.at);
                    for (axis, spring) in hand.slide.iter_mut().enumerate() {
                        spring.value += jump[axis];
                    }
                    if let (Some(old), Some(new)) = (old.turn, new.turn) {
                        let facing = rotation(&root);
                        let seen = facing.inverse() * twist_of(hand, 0.0, facing) * old;
                        let jump = (seen * (facing.inverse() * new).inverse()).normalize();
                        let jump = if jump.w < 0.0 { -jump } else { jump };
                        let jump = jump.to_scaled_axis();
                        for (axis, spring) in hand.twist.iter_mut().enumerate() {
                            spring.value = jump[axis];
                        }
                    }
                }
            } else if changed {
                hand.slide = Default::default();
                hand.twist = Default::default();
            }
        }
        let mut bent = 0.0f32;
        let close = wanted[i].is_some()
            && !limp
            && rig.arms[i].is_some_and(|arm| {
                let (Some(goal), Some(shoulder)) = (
                    hand_goal(world, hand, None, origin),
                    globals.get(arm.chain[0]).map(position),
                ) else {
                    return false;
                };
                // Pour une prise calculée, le corps se baisse autant qu'il faut.
                let low = bend
                    .filter(|_| goal.turn.is_some())
                    .map_or(shoulder, |bend| {
                        let at = inverse.transform_point3(shoulder);
                        let wanted = inverse.transform_point3(goal.at);
                        let part = bend.needed(at, wanted, 0.97 * (arm.length + arm.palm), scale);
                        bent = part;
                        root.transform_point3(bend.moved(at, part, scale))
                    });
                let to = goal.at - low;
                // Une main posée lâche un peu plus loin qu'elle n'attrape.
                let slack = if hand.weight.goal > 0.0 { 0.14 } else { 0.10 };
                // Pour prendre, le buste se penche franchement en avant.
                let slack = slack + if goal.turn.is_some() { 0.07 } else { 0.0 };
                let side = inverse.transform_vector3(to).x * arm.side;
                // Une main qui tend un objet passe devant le corps ; une main posée, non.
                let across = if goal.turn.is_some() { 1.15 } else { 0.75 };
                to.length() <= (arm.length + arm.palm + slack) * scale
                    && to.normalize_or_zero().dot(forward) > -0.35
                    && side > -across * arm.length
            });
        if close {
            stoop = stoop.max(bent);
        }
        hand.weight.goal = if close { 1.0 } else { 0.0 };
        hand.weight = hand.weight.after(HAND_OMEGA, dt);
        for spring in hand.slide.iter_mut().chain(&mut hand.twist) {
            *spring = spring.after(HAND_OMEGA, dt);
        }
        let clasp = if limp { None } else { clasps[i] };
        if let Some(posture) = clasp.map(|g| crate::fingers::posture_of(&g.fingers)) {
            let fresh = hand.clasp.value < 1e-3;
            for (spring, goal) in hand
                .fingers
                .iter_mut()
                .flatten()
                .zip(posture.as_flattened())
            {
                spring.goal = *goal;
                if fresh {
                    // Les doigts quittent l'animation par leur poids, pas par leurs angles.
                    spring.value = *goal;
                    spring.rate = 0.0;
                }
            }
        }
        hand.clasp.goal = f32::from(u8::from(clasp.is_some()));
        hand.clasp = hand.clasp.after(FINGER_OMEGA, dt);
        for spring in hand.fingers.iter_mut().flatten() {
            *spring = spring.after(FINGER_OMEGA, dt);
        }
    }

    state.stoop.goal = if limp { 0.0 } else { stoop };
    state.stoop = state.stoop.after(STOOP_OMEGA, dt);

    let head = rig
        .head
        .and_then(|h| globals.get(h))
        .map(|m| position(m) + Vec3::Y * EYES);
    let goal = look.and_then(|l| Some((l.weight, gaze_goal(world, &l, watched, origin)?)));
    let mut weight = 0.0;
    if let (Some(head), Some((force, goal)), false) = (head, goal, limp)
        && let Some(dir) = inverse.transform_vector3(goal - head).try_normalize()
    {
        let (yaw, pitch) = yaw_pitch(dir);
        let limit = if state.lost {
            GAZE_YAW + 5.0
        } else {
            GAZE_GIVE_UP
        };
        state.lost = yaw.abs() > limit;
        if !state.lost {
            let yaw = yaw.clamp(-GAZE_YAW, GAZE_YAW);
            let pitch = pitch.clamp(-GAZE_DOWN, GAZE_UP);
            // Regard au repos : il part de la bonne direction, seul son poids monte.
            if state.gaze.value < 1e-3 {
                state.yaw.value = yaw;
                state.pitch.value = pitch;
            }
            state.yaw.goal = yaw;
            state.pitch.goal = pitch;
            weight = force.clamp(0.0, 1.0);
        }
    }
    state.gaze.goal = weight;
    state.gaze = state.gaze.after(GAZE_OMEGA, dt);
    state.yaw = state.yaw.after(GAZE_OMEGA, dt);
    state.pitch = state.pitch.after(GAZE_OMEGA, dt);
}

/// Ajoute les gestes à `pose`, `extra` secondes après le dernier pas. `alpha` : place entre les
/// deux derniers ticks à l'affichage, `None` pour l'état exact du tick.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_body(
    world: &World,
    state: &BodyState,
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    (origin, root): (DVec3, Mat4),
    extra: f32,
    alpha: Option<f32>,
) {
    let rig = Rig::new(skeleton);
    let facing = rotation(&root);
    let gaze = state.gaze.after(GAZE_OMEGA, extra).value.clamp(0.0, 1.0);
    let yaw = state.yaw.after(GAZE_OMEGA, extra).value;
    let pitch = state.pitch.after(GAZE_OMEGA, extra).value;

    // 0. Le corps se baisse vers ce qui est au sol.
    let stoop = state.stoop.after(STOOP_OMEGA, extra).value.clamp(0.0, 1.0);
    if stoop > 1e-3 {
        crate::stoop::apply(skeleton, pose, root, &rig, stoop);
    }

    // 1. Buste : il accompagne le regard, puis se penche si un objet est un peu trop loin.
    if let Some(torso) = rig.torso {
        let globals = pose.globals(skeleton, root);
        let mut turn =
            Quat::from_axis_angle(facing * Vec3::Y, (yaw * GAZE_TORSO * gaze).to_radians());
        let pivot = globals.get(torso).map_or(Vec3::ZERO, position);
        let mut lean = Vec3::ZERO;
        for (hand, arm) in state.hands.iter().zip(rig.arms) {
            let weight = hand.weight.after(HAND_OMEGA, extra).value.clamp(0.0, 1.0);
            let (true, Some(arm), Some(Goal { at: goal, .. })) =
                (weight > 1e-3, arm, hand_goal(world, hand, alpha, origin))
            else {
                continue;
            };
            let shoulder = globals.get(arm.chain[0]).map_or(pivot, position);
            let to = goal - shoulder;
            let scale = root.transform_vector3(Vec3::X).length();
            let missing = to.length() - (arm.length * 0.97 + arm.palm) * scale;
            let height = (shoulder.y - pivot.y).max(0.05);
            let flat = Vec3::new(to.x, 0.0, to.z).normalize_or_zero();
            let angle = (missing.max(0.0) / height).atan().min(LEAN) * weight;
            if angle > lean.length() {
                lean = flat * angle;
            }
        }
        if lean != Vec3::ZERO {
            turn = Quat::from_scaled_axis(Vec3::Y.cross(lean)) * turn;
        }
        if turn != Quat::IDENTITY
            && let Some(g) = globals.get(torso)
        {
            set_global_rotation(skeleton, pose, root, torso, turn * rotation(g));
        }
    }

    // 2. Tête : exactement vers la cible quand le poids vaut 1.
    if gaze > 1e-3
        && let Some(head) = rig.head
        && let Some(current) = pose.globals(skeleton, root).get(head).map(rotation)
        && let Some(rest) = rig.rest.get(head).map(rotation)
    {
        let aim = facing
            * Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0)
            * rest;
        set_global_rotation(skeleton, pose, root, head, current.slerp(aim, gaze));
    }

    // 3. Mains.
    for (hand, arm) in state.hands.iter().zip(rig.arms) {
        let weight = hand.weight.after(HAND_OMEGA, extra).value.clamp(0.0, 1.0);
        let (true, Some(arm), Some(mut goal)) =
            (weight > 1e-3, arm, hand_goal(world, hand, alpha, origin))
        else {
            continue;
        };
        let slide = Vec3::from(hand.slide.map(|s| s.after(HAND_OMEGA, extra).value));
        goal.at += root.transform_vector3(slide);
        goal.turn = goal.turn.map(|q| twist_of(hand, extra, facing) * q);
        place_hand(skeleton, pose, root, &rig, &arm, goal, weight);
    }

    // 4. Doigts.
    for (hand, (shape, arm)) in state.hands.iter().zip(skeleton.hands.iter().zip(rig.arms)) {
        let part = hand.clasp.after(FINGER_OMEGA, extra).value.clamp(0.0, 1.0);
        let (true, Some(shape), Some(arm)) = (part > 1e-3, shape, arm) else {
            continue;
        };
        let posture = hand
            .fingers
            .map(|f| f.map(|s| s.after(FINGER_OMEGA, extra).value));
        crate::fingers::apply(skeleton, pose, shape, arm.grip, &rig.rest, &posture, part);
    }
}

/// Écart d'orientation qui reste à refermer, en rotation du monde.
fn twist_of(hand: &HandState, extra: f32, facing: Quat) -> Quat {
    let left = Vec3::from(hand.twist.map(|s| s.after(HAND_OMEGA, extra).value));
    facing * Quat::from_scaled_axis(left) * facing.inverse()
}

/// Amène une main sur `goal`, paume contre la surface ou dans l'orientation demandée.
pub(crate) fn place_hand(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    root: Mat4,
    rig: &Rig,
    arm: &Arm,
    goal: Goal,
    weight: f32,
) {
    let Goal {
        at: goal,
        normal,
        turn,
    } = goal;
    let globals = pose.globals(skeleton, root);
    let scale = root.transform_vector3(Vec3::X).length();
    let shoulder = globals.get(arm.chain[0]).map_or(goal, position);
    let toward = (goal - shoulder).normalize_or(root.transform_vector3(Vec3::NEG_Z));
    // Doigts : dans le prolongement du bras, couchés sur la surface (vers le haut si le bras
    // lui arrive dessus tout droit).
    let given = turn.map(|q| (q * Vec3::NEG_Z, q, Vec3::ZERO));
    let laid = |n: Vec3| {
        let along = toward + Vec3::Y * 0.6;
        let fingers = (along - n * along.dot(n)).try_normalize()?;
        // Droite : paume = pouce × doigts ; gauche : l'inverse. Donc pouce = doigts × paume.
        let thumb = fingers.cross(-n) * arm.side;
        Some((
            fingers,
            Quat::from_mat3(&Mat3::from_cols(thumb.cross(-fingers), thumb, -fingers)),
            n,
        ))
    };
    let palm = given.or_else(|| normal.and_then(laid));
    let wrist = match palm {
        Some((fingers, _, n)) => goal - fingers * (arm.palm * scale) + n * (0.025 * scale),
        None => goal - toward * (arm.palm * scale),
    };
    let right = root.transform_vector3(Vec3::X).normalize_or_zero();
    // Coude vers le bas, un peu vers l'extérieur et l'arrière.
    let pole = shoulder + Vec3::NEG_Y + right * (0.35 * arm.side) - toward * 0.1;
    // Le coude tourne autour de l'axe épaule-poignet, juste assez pour que l'épaule reste dans
    // ses limites.
    let axis = (wrist - shoulder).normalize_or(toward);
    let mut best: Option<(f32, LocalPose)> = None;
    for turn in (0..=18i32).flat_map(|k| [k * 5, -k * 5]) {
        let mut tried = pose.clone();
        let swivel = Quat::from_axis_angle(axis, (turn as f32).to_radians());
        let pole = shoulder + swivel * (pole - shoulder);
        two_bone_ik(skeleton, &mut tried, root, arm.chain, wrist, pole, weight);
        align_hinge(skeleton, &mut tried, root, &rig.rest, arm.chain, 1.0);
        let excess = shoulder_excess(skeleton, &rig.rest, &tried, arm);
        if best.as_ref().is_none_or(|(least, _)| excess < least - 0.5) {
            best = Some((excess, tried));
        }
        if excess <= 0.5 {
            break;
        }
    }
    if let Some((_, tried)) = best {
        *pose = tried;
    }

    let globals = pose.globals(skeleton, root);
    let hand = arm.chain[2];
    let (Some(forearm), Some(now)) = (
        globals.get(arm.chain[1]).map(rotation),
        globals.get(hand).map(rotation),
    ) else {
        return;
    };
    // Poignet droit : la main garde sa place de repos sur l'avant-bras.
    let straight =
        forearm * rotation(&rig.rest[arm.chain[1]]).inverse() * rotation(&rig.rest[hand]);
    let aim = match palm {
        Some((_, axes, _)) => {
            let flat = axes * arm.grip.inverse();
            // Tourner autour de l'avant-bras ne plie pas le poignet : seule la flexion compte.
            let axis = |q: Quat| q * arm.grip * Vec3::NEG_Z;
            let bend = axis(straight).angle_between(axis(flat));
            if bend > WRIST {
                let back = Quat::from_rotation_arc(axis(flat), axis(straight));
                Quat::IDENTITY.slerp(back, 1.0 - WRIST / bend) * flat
            } else {
                flat
            }
        }
        None => straight,
    };
    let turned = now.slerp(aim, weight);
    // Ni l'écartement ni la torsion du poignet ne dépassent ceux d'un humain.
    let below = forearm * rotation(&rig.rest[arm.chain[1]]).inverse();
    let own = rotation(&rig.rest[hand]);
    let angles = crate::joints::joint_angles(below, turned * own.inverse());
    let limits = crate::joints::joint_limits(BodyPart::Hand, position(&rig.rest[hand]).x.signum());
    let kept = limits.and_then(|l| crate::joints::clamp_joint(angles, l, 0.0));
    let Some(kept) = kept else {
        set_global_rotation(skeleton, pose, root, hand, turned);
        return;
    };
    let kept = turned.slerp(below * kept * own, weight);
    set_global_rotation(skeleton, pose, root, hand, kept);
    // La paume a tourné avec la main : le bras la ramène sur la surface.
    let center = |q: Quat| q * arm.grip * Vec3::NEG_Z * (arm.palm * scale);
    let elbow = globals.get(arm.chain[1]).map_or(pole, position);
    let wrist = position(&globals[hand]) + center(turned) - center(kept);
    two_bone_ik(skeleton, pose, root, arm.chain, wrist, elbow, 1.0);
    align_hinge(skeleton, pose, root, &rig.rest, arm.chain, 1.0);
}

/// Dépassement de l'épaule de `arm` au-delà de ses butées (degrés).
fn shoulder_excess(skeleton: &Skeleton, rest: &[Mat4], pose: &LocalPose, arm: &Arm) -> f32 {
    let globals = pose.globals(skeleton, Mat4::IDENTITY);
    let turned = |i: usize| rotation(&globals[i]) * rotation(&rest[i]).inverse();
    let upper = arm.chain[0];
    let Some(chest) = skeleton.nodes[upper].parent else {
        return 0.0;
    };
    let side = position(&rest[upper]).x.signum();
    crate::joints::joint_limits(BodyPart::UpperArm, side).map_or(0.0, |limits| {
        crate::joints::JointReading {
            bone: String::new(),
            part: BodyPart::UpperArm,
            angles: crate::joints::joint_angles(turned(chest), turned(upper)),
            limits,
        }
        .excess()
    })
}

/// Une main d'un personnage telle qu'elle est maintenant, dans le repère du personnage (m, sans
/// son échelle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandPlace {
    /// Creux de la paume.
    pub palm: Vec3,
    /// Orientation de la main ([`BoneSocket`]).
    pub turn: Quat,
    /// Épaule du corps debout, même s'il est baissé.
    pub shoulder: Vec3,
    /// Longueur du bras jusqu'au creux de la paume.
    pub reach: f32,
    /// Échelle du personnage.
    pub scale: f32,
    /// Part de la main dans son but, 0 (animation) à 1.
    pub weight: f32,
    /// Distance entre la paume et son but.
    pub off: f32,
    /// Angle entre la main et l'orientation demandée (radians).
    pub askew: f32,
}

/// Où en est la main droite ou gauche de `entity`.
#[must_use]
pub fn hand_place(world: &World, entity: Entity, right: bool) -> Option<HandPlace> {
    let pose = evaluate_entity(world, entity, 0.0, None)?;
    let rig = Rig::new(&pose.skeleton);
    let index = usize::from(!right);
    let arm = rig.arms[index]?;
    let name = BONE_ALIASES[index];
    let (at, axes) = rig.socket(&pose.skeleton, &pose.globals, name)?;
    let facing = rotation(&pose.root).inverse();
    let own = |p: Vec3| facing * (p - position(&pose.root));
    let state = world.get::<BodyState>(entity).map(|s| s.hands[index]);
    let goal = state.and_then(|s| hand_goal(world, &s, None, pose.origin));
    let scale = pose.root.transform_vector3(Vec3::X).length();
    Some(HandPlace {
        palm: own(at),
        turn: facing * axes,
        shoulder: own(position(&(pose.root * *rig.rest.get(arm.chain[0])?))),
        reach: (arm.length + arm.palm) * scale,
        scale,
        weight: state.map_or(0.0, |s| s.weight.value),
        off: goal.map_or(0.0, |g| g.at.distance(at)),
        askew: goal
            .and_then(|g| g.turn)
            .map_or(0.0, |turn| turn.angle_between(axes)),
    })
}

/// Le buste d'un personnage, dans le repère du personnage (m, sans son échelle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TorsoPlace {
    /// Repère du buste maintenant ([`BoneSocket`] « torse »).
    pub at: Vec3,
    /// Son orientation : identité debout.
    pub turn: Quat,
    /// Place du même os quand le personnage se tient droit.
    pub standing: Vec3,
}

/// Où en est le buste de `entity`.
#[must_use]
pub fn torso_place(world: &World, entity: Entity) -> Option<TorsoPlace> {
    let pose = evaluate_entity(world, entity, 0.0, None)?;
    let rig = Rig::new(&pose.skeleton);
    let name = BONE_ALIASES[3];
    let (at, axes) = rig.socket(&pose.skeleton, &pose.globals, name)?;
    let bone = standard_bone(&pose.skeleton, name)?;
    let facing = rotation(&pose.root).inverse();
    let own = |p: Vec3| facing * (p - position(&pose.root));
    Some(TorsoPlace {
        at: own(at),
        turn: facing * axes,
        standing: own(position(&(pose.root * *rig.rest.get(bone)?))),
    })
}

/// Repère de l'os `bone` de `entity`, relatif à l'entité.
fn socket_frame(
    world: &World,
    entity: Entity,
    bone: &str,
    extra: f32,
    root: Option<Transform3d>,
) -> Option<Transform3d> {
    let pose = evaluate_entity(world, entity, extra, root)?;
    let (at, axes) = Rig::new(&pose.skeleton).socket(&pose.skeleton, &pose.globals, bone)?;
    let local = rotation(&pose.root).inverse() * axes;
    let (y, x, z) = local.to_euler(EulerRot::YXZ);
    Some(Transform3d {
        translation: pose.root.inverse().transform_point3(at),
        rotation: Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees()),
        ..Transform3d::IDENTITY
    })
}

/// Vérifie que l'os `bone` existe dans `skeleton`.
///
/// # Errors
/// Message qui liste les noms acceptés.
pub fn check_bone(skeleton: &Skeleton, bone: &str) -> Result<(), String> {
    let rig = Rig::new(skeleton);
    if rig.socket(skeleton, &rig.rest, bone).is_some() {
        return Ok(());
    }
    Err(format!(
        "os « {bone} » introuvable. Noms acceptés : {} ; os du modèle : {}",
        BONE_ALIASES.join(", "),
        skeleton
            .nodes
            .iter()
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// Place le repère des objets tenus sur leur os, puis les objets eux-mêmes.
pub fn step_sockets(world: &mut World) {
    follow_bones(world, true);
}

/// La même chose dans un tick, qui se termine par `propagate_attachments` : un objet qui dort
/// dans une main y sera de toute façon replacé si le personnage a bougé.
pub(crate) fn tick_sockets(world: &mut World) {
    follow_bones(world, false);
}

fn follow_bones(world: &mut World, refresh: bool) {
    let mut query = world.query::<(Entity, &Parent, &BoneSocket)>();
    let mut held: Vec<Entity> = query.iter(world).map(|(e, ..)| e).collect();
    if held.is_empty() {
        return;
    }
    held.sort_unstable();
    for entity in held {
        let Some(parent) = se_ecs::parent_of(world, entity) else {
            continue;
        };
        let Some(socket) = world.get::<BoneSocket>(entity) else {
            continue;
        };
        let hand = BONE_ALIASES[..2].contains(&socket.bone.as_str());
        if hand && socket.frame != Transform3d::IDENTITY && hands_rest(world, parent) {
            if refresh {
                se_ecs::refresh_attachments(world, entity);
            }
            continue;
        }
        let bone = socket.bone.clone();
        let Some(frame) = socket_frame(world, parent, &bone, 0.0, None) else {
            continue;
        };
        if let Some(mut socket) = world.get_mut::<BoneSocket>(entity)
            && socket.frame != frame
        {
            socket.frame = frame;
        }
        se_ecs::refresh_attachments(world, entity);
    }
}

/// Place, à l'instant affiché, de chaque objet tenu et de ce qui lui est attaché. L'objet suit
/// la pose affichée de la main, pas une moyenne de ses deux dernières places. `alpha` : place
/// entre les deux derniers ticks.
#[must_use]
pub fn held_transforms(world: &mut World, alpha: f32) -> HashMap<Entity, Transform3d> {
    let mut query = world.query_filtered::<Entity, (With<Parent>, With<BoneSocket>)>();
    let held: Vec<Entity> = query.iter(world).collect();
    let mut out = HashMap::new();
    if held.is_empty() {
        return out;
    }
    let step = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    for entity in held {
        let (Some(parent), Some(socket)) = (
            se_ecs::parent_of(world, entity),
            world.get::<BoneSocket>(entity),
        ) else {
            continue;
        };
        let Some(root) = shown_transform(world, parent, Some(alpha)) else {
            continue;
        };
        let Some(frame) = socket_frame(world, parent, &socket.bone, alpha * step, Some(root))
        else {
            continue;
        };
        let hand = se_ecs::LocalTransform::D3(root).compose(&se_ecs::LocalTransform::D3(frame));
        let mut place = |e: Entity, on: se_ecs::LocalTransform| {
            let local = world.get::<Parent>(e)?.local?;
            let se_ecs::LocalTransform::D3(t) = on.compose(&local)? else {
                return None;
            };
            out.insert(e, t);
            Some(())
        };
        if hand.and_then(|hand| place(entity, hand)).is_none() {
            continue;
        }
        for child in se_ecs::descendants_of(world, entity) {
            let on = se_ecs::parent_of(world, child).and_then(|p| out.get(&p).copied());
            let (Some(on), Some(local)) = (on, world.get::<Parent>(child).and_then(|p| p.local))
            else {
                continue;
            };
            if let Some(se_ecs::LocalTransform::D3(t)) =
                se_ecs::LocalTransform::D3(on).compose(&local)
            {
                out.insert(child, t);
            }
        }
    }
    out
}

/// État des gestes, lisible par les outils : poids et distance au but de chaque main, regard.
#[must_use]
pub fn body_report(world: &World, entity: Entity) -> Option<serde_json::Value> {
    let state = world.get::<BodyState>(entity)?;
    let pose = evaluate_entity(world, entity, 0.0, None)?;
    let rig = Rig::new(&pose.skeleton);
    let hand = |i: usize, name: &str| {
        let s = &state.hands[i];
        let goal = hand_goal(world, s, None, pose.origin)?.at;
        let palm = rig.socket(&pose.skeleton, &pose.globals, name)?.0;
        Some(serde_json::json!({
            "weight": s.weight.value,
            "touching": s.weight.value > 0.95 && palm.distance(goal) < 0.05,
            "distance_m": palm.distance(goal),
            "goal": (pose.origin + goal.as_dvec3()).to_array(),
            "palm": (pose.origin + palm.as_dvec3()).to_array(),
        }))
    };
    Some(serde_json::json!({
        "right": hand(0, "main_droite"),
        "left": hand(1, "main_gauche"),
        "gaze": {
            "weight": state.gaze.value,
            "yaw": state.yaw.value,
            "pitch": state.pitch.value,
            "out_of_reach": state.lost,
        },
    }))
}

/// Contrôle anatomique de la pose affichée : centre de masse, articulations au-delà de leur
/// butée (plus d'un degré), membres dans le décor. `None` sans squelette de personnage.
#[must_use]
pub fn anatomy_report(world: &World, entity: Entity) -> Option<serde_json::Value> {
    let pose = evaluate_entity(world, entity, 0.0, None)?;
    let (skeleton, globals) = (&pose.skeleton, &pose.globals);
    let center = crate::joints::mass_center(skeleton, globals)?;
    let joints = crate::joints::read_joints(skeleton, globals);
    let over: Vec<_> = joints
        .iter()
        .filter(|j| j.excess() > 1.0)
        .map(|j| {
            serde_json::json!({
                "bone": j.bone, "excess_deg": j.excess(),
                "angles": j.angles.to_array(), "limits": j.limits,
            })
        })
        .collect();
    let worst = joints.iter().map(|j| j.excess()).fold(0.0, f32::max);
    Some(serde_json::json!({
        "mass_center": (pose.origin + center.as_dvec3()).to_array(),
        "joints": joints.len(),
        "worst_excess_deg": worst,
        "over_limit": over,
        "in_scenery": bones_in_scenery(world, entity, skeleton, (pose.origin, globals)),
    }))
}

/// Os dont l'articulation ou le milieu est dans un solide du décor.
fn bones_in_scenery(
    world: &World,
    entity: Entity,
    skeleton: &Skeleton,
    (origin, globals): (DVec3, &[Mat4]),
) -> Vec<String> {
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return Vec::new();
    };
    let filter = QueryFilter3d::solid_ground()
        .excluding(entity)
        .measured_from(origin);
    let probe = ColliderShape3d::Sphere { radius: 0.005 };
    let known = |i: usize| crate::joints::part_of(&skeleton.nodes[i].name).is_some();
    let mut found = Vec::new();
    for (i, node) in skeleton.nodes.iter().enumerate().filter(|(i, _)| known(*i)) {
        let at = position(&globals[i]);
        let from = node
            .parent
            .filter(|&p| known(p))
            .map_or(at, |p| position(&globals[p]));
        let inside = |p: Vec3| {
            !physics
                .overlap(&probe, p, Quat::IDENTITY, &filter)
                .is_empty()
        };
        if inside(at) || inside(at.midpoint(from)) {
            found.push(node.name.clone());
        }
    }
    found
}

/// Recommence les gestes de zéro (enregistrement et relecture d'une partie).
pub(crate) fn reset_body(world: &mut World, _seed: u64) {
    let mut query = world.query_filtered::<Entity, With<BodyState>>();
    let all: Vec<Entity> = query.iter(world).collect();
    for e in all {
        world.entity_mut(e).remove::<BodyState>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_does_not_depend_on_the_step() {
        let start = Spring {
            value: 0.0,
            rate: 0.0,
            goal: 1.0,
        };
        let once = start.after(9.0, 0.4);
        let mut many = start;
        for _ in 0..40 {
            many = many.after(9.0, 0.01);
        }
        assert!((once.value - many.value).abs() < 1e-4, "{once:?} {many:?}");
        assert!(once.value < 1.0, "pas de dépassement");
    }
}
