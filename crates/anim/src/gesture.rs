//! Gestes du corps entier (phase 202) : grimper, nager, prendre son élan, porter, souffler.
//!
//! Aucun clip : la pose vient de ce que fait le personnage ([`se_ecs::Gesture`]), de sa vitesse et
//! du décor. Contre une paroi, chaque main et chaque pied cherche sa prise dans le vrai décor et
//! y reste pendant que le corps monte ; un seul membre bouge à la fois, les trois autres tiennent.
//! Dans l'eau, les bras et les jambes suivent le crawl ou la brasse, à la cadence qui donne cette
//! vitesse. Chaque machine refait le même calcul : rien d'autre que le geste n'est envoyé.

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{DVec3, Mat4, Quat, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With};
use se_ecs::world::World;
use se_ecs::{Gesture, GestureKind, Model3d, Sitting, Transform3d};
use se_physics::{Physics3d, float::CHIN};
use serde::Serialize;

use crate::assets::AnimAssets;
use crate::body::{Goal, Rig, place_hand, rotation, set_global_rotation};
use crate::ik::{align_hinge, two_bone_ik};
use crate::pose::LocalPose;
use crate::sitting::{Body, curl, trunk};
use crate::skeleton::Skeleton;

/// Personnages avancés par morceau de travail.
const PER_JOB: usize = 8;
/// Durée du passage de la marche à un geste, et d'un geste à l'autre (s).
const BLEND: f32 = 0.35;
/// Vitesse lissée sur cette durée (s).
const SMOOTH: f32 = 0.2;
/// Écart entre un membre et sa place au repos qui le fait repartir (m, corps de 1,80 m).
const STEP: f32 = 0.17;
/// Au-delà, la prise n'est plus tenable : il la lâche sans attendre son tour.
const TOO_FAR: f32 = 0.55;
/// Distance parcourue par cycle de crawl et de brasse (m) : nageurs entraînés, à ces allures.
const PER_STROKE: (f32, f32) = (1.9, 1.5);
/// Souffle : cycles par seconde au repos, puis épuisé (15 et 50 par minute).
const BREATH: (f32, f32) = (0.25, 0.83);
/// Penché en avant, les épaules basses, quand il n'en peut plus (rad).
const SLUMP: f32 = 0.22;
/// Un corps qui prend son élan plie les jambes de cette part d'un accroupi complet.
const DIP: f32 = 0.42;

/// Une main ou un pied sur la paroi.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Limb {
    from: DVec3,
    to: DVec3,
    normal: Vec3,
    /// Part du mouvement faite ; 1 : il tient.
    done: f32,
    /// Mouvements par seconde.
    rate: f32,
}

impl Limb {
    fn holds(&self) -> bool {
        self.done >= 1.0
    }

    /// Place `extra` secondes après le dernier calcul : il s'écarte de la paroi pour passer.
    fn at(&self, extra: f32, size: f32) -> DVec3 {
        let t = (self.done + self.rate * extra).clamp(0.0, 1.0);
        let eased = f64::from(t * t * (3.0 - 2.0 * t));
        let off = self.normal * ((t * std::f32::consts::PI).sin() * 0.09 * size);
        self.from.lerp(self.to, eased) + off.as_dvec3()
    }
}

/// État local des gestes. Jamais sauvegardé ni envoyé.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct GestureState {
    kind: GestureKind,
    /// Geste précédent, qui s'efface.
    before: GestureKind,
    mix: f32,
    /// Part du geste dans la pose : 0, il marche.
    weight: f32,
    place: Option<DVec3>,
    velocity: Vec3,
    /// Cycle de nage, et cycles par seconde.
    phase: f32,
    rate: f32,
    /// Main droite, main gauche, pied droit, pied gauche.
    limbs: [Option<Limb>; 4],
    /// Dernier membre parti.
    last: usize,
    lean: f32,
    tired: f32,
    breath: f32,
    /// Élan : part de la poussée faite, puis temps depuis le départ du sol.
    push: Option<f32>,
    push_rate: f32,
    flung: f32,
}

/// Une nage, une prise ou une course finit de s'effacer : le geste compte encore.
fn whole(kind: GestureKind) -> bool {
    let g = Gesture {
        kind,
        ..Gesture::default()
    };
    g.climbs() || g.swims()
}

/// Souffles par seconde.
fn breathing(tired: f32) -> f32 {
    BREATH.0 + (BREATH.1 - BREATH.0) * tired
}

fn climbing(kind: GestureKind) -> bool {
    Gesture {
        kind,
        ..Gesture::default()
    }
    .climbs()
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Le corps est porté par ses bras ou par l'eau, pas par ses jambes.
pub(crate) fn off_its_feet(gesture: Option<&Gesture>) -> bool {
    gesture.is_some_and(|g| g.climbs() || g.swims())
}

/// Mesures du corps, à l'échelle du personnage.
#[derive(Debug, Clone, Copy)]
struct Size {
    /// Rapport à un corps de 1,80 m.
    k: f32,
    height: f32,
    hips: f32,
    shoulder: f32,
}

impl Size {
    fn of(body: &Body) -> Self {
        let height = body.hip_height + body.trunk.iter().sum::<f32>();
        Self {
            k: height / 1.8,
            height,
            hips: body.hip_height,
            shoulder: body.hip_height + body.trunk[0] + body.trunk[1] * 0.87,
        }
    }

    /// Place au repos d'un membre sur la paroi (repère du corps, −Z devant).
    fn rest(&self, limb: usize, kind: GestureKind) -> Vec3 {
        let side = if limb.is_multiple_of(2) { 1.0 } else { -1.0 };
        let wide = match kind {
            GestureKind::ClimbPole => 0.015,
            GestureKind::ClimbLadder => 0.19,
            _ => 0.23,
        };
        let y = if limb < 2 {
            self.shoulder + 0.16 * self.k
        } else {
            0.17 * self.k
        };
        // Sur une corde, une main au-dessus de l'autre.
        let stagger = if kind == GestureKind::ClimbPole {
            side * 0.09 * self.k
        } else {
            0.0
        };
        Vec3::new(side * wide * self.k, y + stagger, 0.0)
    }
}

/// Avance les gestes de tous les personnages, sur tous les cœurs.
pub(crate) fn step_gestures(world: &mut World, dt: f32) {
    if dt <= 0.0 || world.component_id::<Gesture>().is_none() {
        return;
    }
    let mut query =
        world.query_filtered::<Entity, (With<Model3d>, Or<(With<Gesture>, With<GestureState>)>)>();
    let entities: Vec<Entity> = query.iter(world).collect();
    if entities.is_empty() {
        return;
    }
    let shared: &World = world;
    let done = se_core::par_map(&entities, PER_JOB, |_, &e| step_one(shared, e, dt));
    for (e, state) in entities.into_iter().zip(done) {
        let Ok(mut entity) = world.get_entity_mut(e) else {
            continue;
        };
        match state {
            Some(next) => match entity.get_mut::<GestureState>() {
                Some(mut state) => *state = next,
                None => {
                    entity.insert(next);
                }
            },
            None => {
                entity.remove::<GestureState>();
            }
        }
    }
}

fn step_one(world: &World, e: Entity, dt: f32) -> Option<GestureState> {
    let entity = world.get_entity(e).ok()?;
    let gesture = entity.get::<Gesture>().copied().unwrap_or_default();
    let mut s = entity.get::<GestureState>().cloned().unwrap_or_default();
    if entity.contains::<Sitting>() {
        return None;
    }
    let t = entity.get::<Transform3d>().copied()?;
    let place = t.position();
    let moved = s
        .place
        .map_or(Vec3::ZERO, |was| (place - was).as_vec3() / dt);
    // Une téléportation n'est pas une vitesse.
    let moved = if moved.length() > 30.0 {
        Vec3::ZERO
    } else {
        moved
    };
    s.place = Some(place);
    let blend = 1.0 - (-dt / SMOOTH).exp();
    s.velocity += (moved - s.velocity) * blend;
    s.lean += (gesture.lean.to_radians() - s.lean) * blend;
    s.tired += (gesture.tired.clamp(0.0, 1.0) - s.tired) * (blend * 0.3);
    s.breath = (s.breath + dt * breathing(s.tired)).fract();

    if whole(gesture.kind) {
        if gesture.kind != s.kind {
            s.before = if whole(s.kind) && s.weight > 0.0 {
                s.kind
            } else {
                gesture.kind
            };
            s.mix = if s.before == gesture.kind { 1.0 } else { 0.0 };
            // L'eau quittée, ou un rebord à saisir : les prises se cherchent à nouveau.
            if !climbing(s.kind) || gesture.kind == GestureKind::Hoist {
                s.limbs = [None; 4];
            }
            s.kind = gesture.kind;
        }
        s.weight = (s.weight + dt / BLEND).min(1.0);
    } else {
        s.weight = (s.weight - dt / BLEND).max(0.0);
        if s.weight <= 0.0 {
            s.kind = GestureKind::None;
            s.limbs = [None; 4];
        }
    }
    s.mix = (s.mix + dt / BLEND).min(1.0);

    // Élan, puis bras lancés vers le haut le temps de quitter le sol.
    if gesture.kind == GestureKind::Push && gesture.push > 0.0 {
        s.push_rate = 1.0 / gesture.push;
        s.push = Some(
            s.push
                .map_or(dt * s.push_rate, |p| (p + dt * s.push_rate).min(1.0)),
        );
        s.flung = 0.0;
    } else if s.push.is_some() {
        s.flung += dt;
        if s.flung > 0.6 {
            s.push = None;
        }
    }

    let speed = s.velocity.length();
    s.rate = match s.kind {
        GestureKind::Crawl => (speed / PER_STROKE.0).clamp(0.35, 1.0),
        GestureKind::Breaststroke | GestureKind::Dive => (speed / PER_STROKE.1).clamp(0.3, 0.9),
        GestureKind::Tread => 0.9,
        GestureKind::Drift => 0.15,
        _ => 0.0,
    };
    s.phase = (s.phase + dt * s.rate).fract();

    if climbing(s.kind) && climbing(gesture.kind) {
        let assets = world.get_resource::<AnimAssets>()?;
        let skeleton = assets.skeleton(&entity.get::<Model3d>()?.model).ok()?;
        let body = Body::new(&skeleton, &Rig::new(&skeleton), t.scale.y)?;
        climb(
            world,
            e,
            &mut s,
            Size::of(&body),
            (place, gesture.normal),
            dt,
        );
    }
    let idle = !whole(gesture.kind)
        && s.weight <= 0.0
        && s.push.is_none()
        && gesture.is_plain()
        && s.lean.abs() < 1e-3
        && s.tired < 5e-3;
    (!idle).then_some(s)
}

/// Fait avancer les membres sur la paroi.
fn climb(
    world: &World,
    e: Entity,
    s: &mut GestureState,
    size: Size,
    (place, normal): (DVec3, Vec3),
    dt: f32,
) {
    let ahead = -Vec3::new(normal.x, 0.0, normal.z).normalize_or(Vec3::Z);
    let facing = Quat::from_rotation_arc(Vec3::NEG_Z, ahead);
    let facing = if ahead.z > 0.999 {
        Quat::from_rotation_y(std::f32::consts::PI)
    } else {
        facing
    };
    let physics = world.get_resource::<Physics3d>();
    let pole = s.kind == GestureKind::ClimbPole;
    let hoist = s.kind == GestureKind::Hoist;
    let grab = |near: DVec3| -> (DVec3, Vec3) {
        // Le sol sous ses pieds n'est pas une prise : elle est devant lui.
        let hold = |down: f32, rough: bool| {
            let near = near - DVec3::Y * f64::from(down * size.k);
            physics?
                .hold_near(near, ahead, rough, Some(e))
                .filter(|(at, _)| (*at - place).as_vec3().dot(ahead) > 0.12 * size.k)
        };
        let found = if hoist {
            // Le rebord est quelque part entre ses yeux et sa taille : les mains à plat dessus.
            [0.0, 0.4, 0.8]
                .into_iter()
                .find_map(|down| hold(down, false))
                .map(|(at, _)| (at, Vec3::Y))
        } else {
            hold(0.0, pole).or_else(|| hold(0.0, true))
        };
        found.unwrap_or_else(|| (near + (ahead * (0.33 * size.k)).as_dvec3(), -ahead))
    };
    let rest = |i: usize| place + (facing * size.rest(i, s.kind)).as_dvec3();
    for limb in s.limbs.iter_mut().flatten() {
        limb.done = (limb.done + limb.rate * dt).min(1.0);
    }
    // Les prises du début, toutes d'un coup : c'est le fondu qui y amène les membres.
    for (i, limb) in s.limbs.iter_mut().enumerate() {
        if limb.is_none() {
            let (to, normal) = grab(rest(i));
            *limb = Some(Limb {
                from: to,
                to,
                normal,
                done: 1.0,
                rate: 0.0,
            });
        }
    }
    if hoist {
        return;
    }
    let across = |v: Vec3| v - ahead * v.dot(ahead);
    let speed = across(s.velocity).length();
    let way = across(s.velocity).normalize_or_zero();
    let step = STEP * size.k;
    let ladder = s.kind == GestureKind::ClimbLadder;
    let at_once = if ladder { 2 } else { 1 };
    // Temps d'un membre : à lui quatre, ou à deux paires, ils suivent le corps.
    let turn = 0.8 * 2.0 * step / speed.max(0.05) * at_once as f32 / 4.0;
    let rate = 1.0 / turn.clamp(0.1, 0.6);
    let off = |limb: &Option<Limb>, i: usize| {
        limb.map_or(0.0, |l| across((l.to - rest(i)).as_vec3()).length())
    };
    loop {
        let moving: Vec<usize> = (0..4)
            .filter(|&i| s.limbs[i].is_some_and(|l| !l.holds()))
            .collect();
        // Sur une échelle, le bras et la jambe opposée partent ensemble.
        let may = |i: usize| match moving[..] {
            [] => true,
            [m] => ladder && m + i == 3,
            _ => false,
        };
        let next = (0..4)
            .filter(|&i| s.limbs[i].is_some_and(|l| l.holds()))
            .filter(|&i| {
                let d = off(&s.limbs[i], i);
                (d > step && may(i)) || d > TOO_FAR * size.k
            })
            // Le plus en retard ; à égalité, pas deux fois le même.
            .max_by(|&a, &b| {
                let late = |i: usize| off(&s.limbs[i], i) - if i == s.last { 0.01 } else { 0.0 };
                late(a).total_cmp(&late(b))
            });
        let Some(i) = next else { break };
        let near = rest(i) + (way * step).as_dvec3();
        let (to, normal) = grab(near);
        s.last = i;
        let Some(limb) = &mut s.limbs[i] else { break };
        let gone = to.distance(limb.to) as f32;
        if gone < 0.02 {
            // La même prise : elle tient encore.
            limb.done = 1.0;
            break;
        }
        *limb = Limb {
            from: limb.to,
            to,
            normal,
            done: 0.0,
            rate,
        };
    }
}

/// Une main : point, normale de la surface, doigts fermés (0 à 1).
type Hand = (Vec3, Vec3, f32);

/// Corps décrit dans le repère du personnage : origine à ses pieds, −Z devant.
#[derive(Debug, Clone, Copy)]
struct Shape {
    hips: Vec3,
    roll: f32,
    pelvis: f32,
    torso: f32,
    head: f32,
    /// Droite, puis gauche.
    hands: [Hand; 2],
    /// Cheville, semelle (rad), direction du genou.
    feet: [(Vec3, f32, Vec3); 2],
}

impl Shape {
    fn mix(self, to: Self, w: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * w;
        let hand = |a: Hand, b: Hand| {
            (
                a.0.lerp(b.0, w),
                a.1.lerp(b.1, w).normalize_or(b.1),
                m(a.2, b.2),
            )
        };
        let foot = |a: (Vec3, f32, Vec3), b: (Vec3, f32, Vec3)| {
            (a.0.lerp(b.0, w), m(a.1, b.1), a.2.lerp(b.2, w))
        };
        Self {
            hips: self.hips.lerp(to.hips, w),
            roll: m(self.roll, to.roll),
            pelvis: m(self.pelvis, to.pelvis),
            torso: m(self.torso, to.torso),
            head: m(self.head, to.head),
            hands: [
                hand(self.hands[0], to.hands[0]),
                hand(self.hands[1], to.hands[1]),
            ],
            feet: [
                foot(self.feet[0], to.feet[0]),
                foot(self.feet[1], to.feet[1]),
            ],
        }
    }
}

/// Courbe fermée passant par des points datés (0 à 1).
fn cycle<const N: usize>(at: f32, keys: &[(f32, Vec3); N]) -> Vec3 {
    let at = at.rem_euclid(1.0);
    let next = keys.iter().position(|k| k.0 > at).unwrap_or(0);
    let (a, b) = (keys[(next + N - 1) % N], keys[next]);
    let span = (b.0 - a.0).rem_euclid(1.0).max(1e-4);
    a.1.lerp(b.1, ease((at - a.0).rem_euclid(1.0) / span))
}

/// Vecteur d'une longueur du corps incliné de `pitch` (rad, positif vers l'arrière).
fn along(pitch: f32) -> Vec3 {
    Quat::from_rotation_x(pitch) * Vec3::Y
}

fn swim(kind: GestureKind, phase: f32, velocity: Vec3, body: &Body, size: Size) -> Shape {
    let k = size.k;
    let surface = CHIN * size.height;
    let sides = [1.0f32, -1.0];
    let (hips, roll, pelvis, torso, head) = match kind {
        GestureKind::Crawl => (
            Vec3::new(0.0, surface - 0.13 * k, 0.4 * k),
            0.55 * (TAU * phase).cos(),
            -1.47,
            -1.45,
            -1.0,
        ),
        GestureKind::Breaststroke => {
            // Le buste se redresse quand les bras tirent, pour respirer.
            let up = (TAU * (phase - 0.08)).sin().max(0.0);
            (
                Vec3::new(0.0, surface - 0.24 * k, 0.4 * k),
                0.0,
                -1.25 + 0.1 * up,
                -1.2 + 0.35 * up,
                -0.45 + 0.25 * up,
            )
        }
        GestureKind::Dive => {
            // Dans la direction où il nage.
            let flat = Vec3::new(velocity.x, 0.0, velocity.z).length();
            let slope = if velocity.length() > 0.15 {
                velocity.y.atan2(flat.max(0.05)).clamp(-1.0, 1.0)
            } else {
                0.0
            };
            let lying = -FRAC_PI_2 + slope;
            let middle = Vec3::new(0.0, 0.52 * size.height, 0.0);
            (
                middle - along(lying) * (0.3 * k),
                0.0,
                lying,
                lying + 0.04,
                lying + 0.35,
            )
        }
        GestureKind::Drift => (Vec3::Y * (size.hips * 0.96), 0.0, -0.1, -0.2, -0.5),
        _ => (Vec3::Y * (size.hips * 0.985), 0.0, -0.08, -0.1, 0.0),
    };
    let lying = Quat::from_rotation_z(-roll) * Quat::from_rotation_x(pelvis);
    let chest = Quat::from_rotation_z(-roll) * Quat::from_rotation_x(torso);
    let shoulders =
        hips + lying * Vec3::Y * body.trunk[0] + chest * Vec3::Y * (body.trunk[1] * 0.87);
    let leg = body.leg;
    // Repère du nageur : +Y vers la tête, −Z du côté du ventre.
    let hands = sides.map(|side| {
        let (local, normal, curled) = match kind {
            GestureKind::Crawl => {
                let p = (phase + if side > 0.0 { 0.0 } else { 0.5 }).fract();
                // Traction sous l'eau jusqu'à la hanche, retour coude haut au-dessus.
                let at = cycle(
                    p,
                    &[
                        (0.0, Vec3::new(0.10, 0.58, -0.10)),
                        (0.2, Vec3::new(0.16, 0.42, -0.36)),
                        (0.4, Vec3::new(0.08, -0.05, -0.46)),
                        (0.6, Vec3::new(0.12, -0.52, -0.12)),
                        (0.75, Vec3::new(0.30, -0.2, 0.20)),
                        (0.88, Vec3::new(0.22, 0.28, 0.24)),
                    ],
                );
                let pulls = p < 0.62;
                let n = if pulls {
                    Vec3::new(0.0, 0.8, 0.45)
                } else {
                    Vec3::new(0.0, -0.2, 1.0)
                };
                (at, n, 0.1)
            }
            GestureKind::Breaststroke | GestureKind::Dive => {
                let at = cycle(
                    phase,
                    &[
                        (0.0, Vec3::new(0.07, 0.6, -0.12)),
                        (0.18, Vec3::new(0.42, 0.38, -0.2)),
                        (0.33, Vec3::new(0.24, 0.02, -0.34)),
                        (0.42, Vec3::new(0.07, 0.12, -0.3)),
                        (0.6, Vec3::new(0.06, 0.6, -0.12)),
                    ],
                );
                (at, Vec3::new(0.0, 0.35, 1.0), 0.1)
            }
            GestureKind::Drift => (Vec3::new(0.42, 0.0, -0.28), Vec3::Z, 0.35),
            _ => {
                // Il godille : les mains vont et viennent à plat.
                let (sin, cos) = (TAU * phase).sin_cos();
                let at = Vec3::new(0.34 + 0.14 * cos, -0.24 + 0.03 * sin, -0.3);
                (at, Vec3::new(-0.35 * sin, 1.0, 0.0), 0.1)
            }
        };
        // À la brasse, les bras restent sous la surface quand le buste se redresse.
        let arms = if kind == GestureKind::Breaststroke {
            Quat::from_rotation_x(-FRAC_PI_2 - 0.12)
        } else {
            chest
        };
        let turned = |v: Vec3| arms * Vec3::new(v.x * side, v.y, v.z);
        (
            shoulders + turned(local) * k,
            turned(normal).normalize_or(Vec3::Y),
            curled,
        )
    });
    let feet = sides.map(|side| {
        let (local, flex, knee) = match kind {
            GestureKind::Crawl => {
                // Six battements par cycle, depuis les hanches.
                let beat = (TAU * 3.0 * phase).sin() * side;
                let at = Vec3::new(0.1, -0.97 + 0.03 * beat.abs(), -0.15 * beat);
                (at, 1.0, Vec3::new(0.05, 0.0, -1.0))
            }
            GestureKind::Breaststroke | GestureKind::Dive => {
                let at = cycle(
                    phase,
                    &[
                        (0.0, Vec3::new(0.1, -0.98, 0.0)),
                        (0.3, Vec3::new(0.1, -0.96, 0.02)),
                        (0.5, Vec3::new(0.24, -0.46, 0.2)),
                        (0.62, Vec3::new(0.46, -0.66, 0.12)),
                        (0.76, Vec3::new(0.12, -0.97, 0.0)),
                    ],
                );
                // Pieds fléchis pour pousser l'eau, tendus en glissant.
                let flex = if (0.4..0.68).contains(&phase) {
                    0.0
                } else {
                    1.0
                };
                (at, flex, Vec3::new(0.7, 0.0, -1.0))
            }
            GestureKind::Drift => (Vec3::new(0.14, -0.93, 0.06), 0.7, Vec3::NEG_Z),
            _ => {
                let p = phase * TAU + if side > 0.0 { 0.0 } else { 0.5 * TAU };
                let at = Vec3::new(0.2 + 0.1 * p.cos(), -0.78, -0.12 + 0.13 * p.sin());
                (at, 0.35, Vec3::new(0.6, 0.0, -1.0))
            }
        };
        let turned = |v: Vec3| lying * Vec3::new(v.x * side, v.y, v.z);
        (
            hips + turned(Vec3::new(local.x * k, local.y * leg, local.z * k)),
            pelvis - flex,
            turned(knee),
        )
    });
    Shape {
        hips,
        roll,
        pelvis,
        torso,
        head,
        hands,
        feet,
    }
}

fn hang(
    kind: GestureKind,
    s: &GestureState,
    body: &Body,
    size: Size,
    to_local: Mat4,
    origin: DVec3,
    extra: f32,
) -> Shape {
    let k = size.k;
    let point = |limb: &Limb| {
        let at = (limb.at(extra, k) - origin).as_vec3();
        (
            to_local.transform_point3(at),
            to_local.transform_vector3(limb.normal),
        )
    };
    let on = |i: usize| {
        s.limbs[i]
            .as_ref()
            .map_or_else(|| (size.rest(i, kind), Vec3::Z), point)
    };
    // Le poids passe au-dessus des appuis qui tiennent.
    let (mut sum, mut count) = (0.0, 0.0);
    for limb in s.limbs.iter().flatten().filter(|l| l.holds()) {
        sum += point(limb).0.x;
        count += 1.0;
    }
    let sway = if count > 0.0 { 0.35 * sum / count } else { 0.0 };
    let hoist = kind == GestureKind::Hoist;
    let mut hips = Vec3::new(sway.clamp(-0.12, 0.12) * k, size.hips * 0.93, 0.02 * k);
    // Rebord où il se hisse : milieu de ses mains.
    let edge = (on(0).0 + on(1).0) * 0.5;
    let over = ((1.15 - edge.y / k) / 1.15).clamp(0.0, 1.0) * std::f32::consts::PI;
    let bent = if hoist { over.sin() } else { 0.0 };
    let feet = [2usize, 3].map(|i| {
        let side = if i == 2 { 1.0 } else { -1.0 };
        if hoist {
            // Les bras poussent, un pied passe sur le rebord, puis l'autre.
            let start = if i == 2 { 0.62 } else { 0.24 };
            let up = ease((start - edge.y / k + 0.3) / 0.3);
            let hung = Vec3::new(side * 0.12 * k, 0.1 * k, 0.1 * k);
            let on = Vec3::new(side * 0.13 * k, edge.y + body.ankle, edge.z - 0.06 * k);
            let knee = Vec3::new(0.5 * side, 0.2, -1.0);
            return (hung.lerp(on, up), -0.6 * (1.0 - up), knee);
        }
        let (at, normal) = on(i);
        // La pointe du pied est sur la prise, la cheville en retrait.
        let ankle = at + normal * (0.15 * k) + Vec3::Y * (body.ankle * 0.8);
        let wide = if kind == GestureKind::ClimbLadder {
            0.35
        } else {
            0.9
        };
        (ankle, 0.1, Vec3::new(wide * side, 0.2, -1.0))
    });
    let hands = [0usize, 1].map(|i| {
        let side = if i == 0 { 1.0 } else { -1.0 };
        let (mut at, normal) = on(i);
        // Rebord passé : les bras poussent dessus, puis le laissent en se relevant.
        let low = 0.42 * k;
        if hoist && at.y < low {
            let free = Vec3::new(side * 0.27 * k, size.hips * 0.95, -0.12 * k);
            at = at.lerp(free, ease((low - at.y) / (0.3 * k)));
        }
        let open = s.limbs[i].is_some_and(|l| !l.holds());
        (at, normal, if open { 0.3 } else { 0.9 })
    });
    // Jambes trop courtes pour cet appui : le bassin descend.
    for (index, foot) in feet.iter().enumerate() {
        let side = if index == 0 { 1.0 } else { -1.0 };
        let hip = hips + Vec3::X * (side * body.half);
        let reach = foot.0 - hip;
        if reach.length() > body.leg * 0.98 {
            hips += reach * (1.0 - body.leg * 0.98 / reach.length());
        }
    }
    Shape {
        hips,
        roll: 0.0,
        pelvis: if hoist { -0.1 - 0.6 * bent } else { 0.05 },
        torso: if hoist { -0.1 - 0.95 * bent } else { -0.06 },
        head: if hoist { -0.2 * bent } else { 0.22 },
        hands,
        feet,
    }
}

/// Pose complète du corps décrit par `shape`.
fn build(
    skeleton: &Skeleton,
    rig: &Rig,
    body: &Body,
    shape: &Shape,
    root: Mat4,
    frame: Mat4,
) -> LocalPose {
    let mut pose = LocalPose::rest(skeleton);
    let axes = rotation(&frame);
    trunk(
        skeleton,
        &mut pose,
        rig,
        body,
        (shape.hips, 0.0, shape.roll),
        [shape.pelvis, shape.torso, shape.head],
        root,
        frame,
    );
    let hips = frame.transform_point3(shape.hips);
    for (index, chain) in body.legs.into_iter().enumerate() {
        // `body.legs` : gauche puis droite.
        let (ankle, sole, knee) = shape.feet[1 - index];
        let target = frame.transform_point3(ankle);
        let pole = hips + axes * knee * (body.leg * 2.0);
        two_bone_ik(skeleton, &mut pose, root, chain, target, pole, 1.0);
        align_hinge(skeleton, &mut pose, root, &rig.rest, chain, -1.0);
        let rest = rig.rest.get(chain[2]).map_or(Quat::IDENTITY, rotation);
        let turn = axes * Quat::from_rotation_x(sole) * rest;
        set_global_rotation(skeleton, &mut pose, root, chain[2], turn);
    }
    for (index, (at, normal, curled)) in shape.hands.into_iter().enumerate() {
        let Some(arm) = rig.arms[index] else { continue };
        let goal = Goal {
            at: frame.transform_point3(at),
            normal: Some(axes * normal),
            turn: None,
        };
        place_hand(skeleton, &mut pose, root, rig, &arm, goal, 1.0);
        curl(skeleton, rig, &mut pose, root, 1 - index, curled);
    }
    pose
}

/// Penche le buste de `angle` (rad, positif vers l'arrière), la tête reste droite aux deux tiers.
fn bow(skeleton: &Skeleton, pose: &mut LocalPose, root: Mat4, rig: &Rig, angle: f32) {
    if angle.abs() < 1e-4 {
        return;
    }
    let globals = pose.globals(skeleton, root);
    let facing = rotation(&root);
    for (bone, part) in [(rig.torso, 1.0), (rig.head, 0.35)] {
        let Some((i, m)) = bone.and_then(|i| Some((i, globals.get(i)?))) else {
            continue;
        };
        let turn = facing * Quat::from_rotation_x(angle * part) * facing.inverse();
        set_global_rotation(skeleton, pose, root, i, turn * rotation(m));
    }
}

/// Applique le geste à `pose`, `extra` secondes après le dernier calcul.
pub(crate) fn apply_gesture(
    s: &GestureState,
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    (origin, root): (DVec3, Mat4),
    extra: f32,
) {
    let rig = Rig::new(skeleton);
    let scale = root.transform_vector3(Vec3::X).length();
    if let Some(p) = s.push {
        push_off(s, p, skeleton, pose, &rig, root, extra);
    }
    let breath = (TAU * (s.breath + breathing(s.tired) * extra)).sin() * 0.055 * s.tired;
    let still = 1.0 - (s.velocity.length() / 3.0).min(1.0);
    let posture = -s.lean - s.tired * SLUMP * still + breath;
    if s.weight < 1.0 {
        bow(skeleton, pose, root, &rig, posture * (1.0 - s.weight));
    }
    if s.weight <= 0.0 {
        return;
    }
    let Some(body) = Body::new(skeleton, &rig, scale) else {
        return;
    };
    let size = Size::of(&body);
    let frame = Mat4::from_rotation_translation(rotation(&root), root.w_axis.truncate());
    let inverse = frame.inverse();
    let phase = (s.phase + s.rate * extra).fract();
    let shape = |kind: GestureKind| {
        if climbing(kind) {
            hang(kind, s, &body, size, inverse, origin, extra)
        } else {
            let velocity = inverse.transform_vector3(s.velocity);
            swim(kind, phase, velocity, &body, size)
        }
    };
    let mut shown = shape(s.kind);
    if s.mix < 1.0 && whole(s.before) {
        shown = shape(s.before).mix(shown, ease(s.mix));
    }
    shown.torso += breath;
    let made = build(skeleton, &rig, &body, &shown, root, frame);
    if s.weight >= 1.0 {
        *pose = made;
    } else {
        pose.blend(&made, ease(s.weight));
    }
}

/// Élan d'un saut : les jambes se plient puis poussent, les bras partent de derrière vers le haut.
fn push_off(
    s: &GestureState,
    p: f32,
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    rig: &Rig,
    root: Mat4,
    extra: f32,
) {
    let (dip, swing) = if s.flung > 0.0 {
        // En l'air : les bras retombent.
        let t = (s.flung + extra) / 0.6;
        (0.0, 1.0 - ease(t))
    } else {
        let p = (p + s.push_rate * extra).min(1.0);
        let down = ease(p / 0.4);
        let up = ease((p - 0.4) / 0.6);
        (down * (1.0 - up), -0.6 * down * (1.0 - up) + up)
    };
    if dip > 0.0 {
        crate::stoop::apply(skeleton, pose, root, rig, DIP * dip);
    }
    if swing.abs() < 0.02 {
        return;
    }
    let globals = pose.globals(skeleton, root);
    let facing = rotation(&root);
    let scale = root.transform_vector3(Vec3::X).length();
    for arm in rig.arms.iter().flatten() {
        let Some(shoulder) = globals.get(arm.chain[0]).map(|m| m.w_axis.truncate()) else {
            continue;
        };
        // Angle depuis la verticale, vers l'avant.
        let angle = swing * if swing > 0.0 { 2.1 } else { 1.1 };
        let reach = (arm.length * 0.9 + arm.palm) * scale;
        let way = Vec3::new(0.12 * arm.side, -angle.cos(), -angle.sin()).normalize();
        let goal = Goal {
            at: shoulder + facing * way * reach,
            normal: None,
            turn: None,
        };
        let mut swung = pose.clone();
        place_hand(skeleton, &mut swung, root, rig, arm, goal, 1.0);
        pose.blend(&swung, swing.abs().min(1.0));
    }
}

/// Ce que mesure un corps accroché à une paroi.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GestureReport {
    /// Ce qu'il fait.
    pub kind: GestureKind,
    /// Mains et pieds qui tiennent (sur quatre).
    pub supports: usize,
    /// Écart le plus grand entre une main qui tient et sa prise (m).
    pub hand_gap: f32,
    /// Écart le plus grand entre un pied qui tient et sa prise (m).
    pub foot_gap: f32,
    /// Cycles de nage par minute.
    pub strokes: f32,
}

/// Mesure le geste de `entity` ; `None` s'il marche ou n'a pas de squelette humain.
#[must_use]
pub fn gesture_report(world: &World, entity: Entity) -> Option<GestureReport> {
    let s = world.get::<GestureState>(entity)?;
    if !whole(s.kind) {
        return None;
    }
    let mut out = GestureReport {
        kind: s.kind,
        supports: 0,
        hand_gap: 0.0,
        foot_gap: 0.0,
        strokes: s.rate * 60.0,
    };
    if !climbing(s.kind) {
        return Some(out);
    }
    let shown = crate::eval::evaluate_entity(world, entity, 0.0, None)?;
    let rig = Rig::new(&shown.skeleton);
    let scale = shown.root.transform_vector3(Vec3::X).length();
    let body = Body::new(&shown.skeleton, &rig, scale)?;
    let k = Size::of(&body).k;
    for (i, limb) in s.limbs.iter().enumerate() {
        let Some(limb) = limb.filter(Limb::holds) else {
            continue;
        };
        out.supports += 1;
        let hold = (limb.to - shown.origin).as_vec3();
        if i < 2 {
            let arm = rig.arms[i]?;
            let hand = shown.globals.get(arm.chain[2])?;
            let axes = rotation(hand) * arm.grip;
            let palm = hand.w_axis.truncate() + axes * Vec3::NEG_Z * (arm.palm * scale);
            // La paume garde l'épaisseur de la main devant la prise.
            out.hand_gap = out
                .hand_gap
                .max(palm.distance(hold + limb.normal * (0.025 * scale)));
        } else {
            let foot = shown.globals.get(body.legs[3 - i][2])?.w_axis.truncate();
            let ankle = hold + limb.normal * (0.15 * k) + Vec3::Y * (body.ankle * 0.8);
            out.foot_gap = out.foot_gap.max(foot.distance(ankle));
        }
    }
    Some(out)
}
