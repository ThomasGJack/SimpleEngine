//! Corps assis dans un véhicule, qui y monte et qui en descend ([`se_ecs::Sitting`]).
//!
//! Aucun clip : la pose est calculée pour le squelette et la place, quelles que soient leurs
//! tailles. Le bassin se pose sur le coussin, le dos s'incline (et le cou plie) jusqu'à ce que
//! le crâne passe sous le toit, les pieds trouvent le plancher ou les repose-pieds, les mains
//! le volant, le guidon ou les cuisses. Monter enchaîne quelques pas, la main au montant, la
//! tête baissée sous le pavillon, une jambe puis l'autre ; descendre fait le chemin inverse, les
//! bras libres.
//!
//! Chaque machine refait le même calcul à partir de la place occupée : rien n'est envoyé.

use std::f32::consts::{FRAC_PI_2, PI};

use glam::{DVec3, Mat4, Quat, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{HandWheel, SeatSpace, SeatStyle, Sitting};
use serde::Serialize;

use crate::body::{Goal, Rig, place_hand, position, rotation, set_global_rotation, standard_bone};
use crate::eval::evaluate_entity;
use crate::ik::{align_hinge, two_bone_ik};
use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

/// Espace gardé entre le crâne et le toit (m).
const HEADROOM: f32 = 0.03;
/// Épaisseur de chair entre l'articulation de la hanche et le coussin, rapportée à la hauteur
/// des hanches.
const FLESH: f32 = 0.095;
/// Hauteur du crâne au-dessus de l'os de la tête, rapportée à la hauteur de cet os.
const SKULL: f32 = 0.2;
/// Buste et bassin les plus couchés pour passer sous un toit bas (rad).
const SLOUCH: f32 = 0.96;
/// Tête la plus baissée (rad).
const NECK: f32 = 0.6;
/// Rotation du volant au-delà de laquelle les mains glissent sur la jante (rad).
const GRIP_TURN: f32 = 1.2;

/// Mesures d'un squelette, à l'échelle du personnage.
pub(crate) struct Body {
    /// Jambes, gauche puis droite : cuisse, tibia, pied.
    pub(crate) legs: [[usize; 3]; 2],
    pub(crate) pelvis: usize,
    pub(crate) torso: usize,
    pub(crate) head: usize,
    pub(crate) scale: f32,
    /// Milieu des hanches dans le repère du bassin au repos.
    pub(crate) hips: Vec3,
    /// Hauteur des hanches, longueur d'une jambe, hauteur de la cheville.
    pub(crate) hip_height: f32,
    pub(crate) leg: f32,
    pub(crate) ankle: f32,
    /// Demi-écart des hanches.
    pub(crate) half: f32,
    /// Bassin → torse, torse → tête, tête → sommet du crâne.
    pub(crate) trunk: [f32; 3],
}

impl Body {
    pub(crate) fn new(skeleton: &Skeleton, rig: &Rig, scale: f32) -> Option<Self> {
        let chain = |side: &str| {
            Some([
                standard_bone(skeleton, &format!("cuisse.{side}"))?,
                standard_bone(skeleton, &format!("tibia.{side}"))?,
                standard_bone(skeleton, &format!("pied.{side}"))?,
            ])
        };
        let mut legs = [chain("G")?, chain("D")?];
        let at = |i: usize| rig.rest.get(i).map_or(Vec3::ZERO, position);
        // Le côté vient de la géométrie : les suffixes changent d'un modèle à l'autre.
        if at(legs[0][0]).x > at(legs[1][0]).x {
            legs.swap(0, 1);
        }
        let pelvis = standard_bone(skeleton, "bassin")?;
        let (torso, head) = (rig.torso?, rig.head?);
        let [hip, knee, ankle] = legs[0].map(at);
        let middle = (hip + at(legs[1][0])) * 0.5;
        let up = |a: Vec3, b: Vec3| (b.y - a.y).max(0.0) * scale;
        Some(Self {
            hips: middle - at(pelvis),
            hip_height: middle.y * scale,
            leg: ((knee - hip).length() + (ankle - knee).length()) * scale,
            ankle: ankle.y * scale,
            half: (hip.x - middle.x).abs() * scale,
            trunk: [
                up(at(pelvis), at(torso)),
                up(at(torso), at(head)),
                at(head).y * SKULL * scale,
            ],
            legs,
            pelvis,
            torso,
            head,
            scale,
        })
    }

    /// Hauteur du sommet du crâne au-dessus des hanches.
    fn sitting_height(&self, s: &Stance) -> f32 {
        self.trunk[0] * s.pelvis.cos()
            + self.trunk[1] * s.torso.cos()
            + self.trunk[2] * s.head.cos()
    }
}

/// But d'une main : point, normale de la surface et poids.
type Grip = Option<(Vec3, Vec3, f32)>;

/// Corps décrit par quelques grandeurs, dans le repère de la place. Les angles (rad) sont
/// comptés depuis la verticale, positifs vers l'arrière.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stance {
    /// Milieu des hanches.
    hips: Vec3,
    yaw: f32,
    /// Penché vers la droite.
    roll: f32,
    pelvis: f32,
    torso: f32,
    head: f32,
    /// Chevilles, gauche puis droite, et pointe levée (rad).
    feet: [(Vec3, f32); 2],
    /// Genoux écartés : 0 droit devant, 1 de côté.
    spread: f32,
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Part écoulée de l'intervalle `from`..`to`, adoucie aux deux bouts.
fn part(u: f32, from: f32, to: f32) -> f32 {
    ease((u - from) / (to - from).max(1e-6))
}

/// Monte puis redescend entre `from` et `to`.
fn bump(u: f32, from: f32, to: f32) -> f32 {
    let x = ((u - from) / (to - from).max(1e-6)).clamp(0.0, 1.0);
    (x * PI).sin()
}

fn mix(a: f32, b: f32, w: f32) -> f32 {
    a + (b - a) * w
}

fn mix_angle(a: f32, b: f32, w: f32) -> f32 {
    let d = (b - a + PI).rem_euclid(2.0 * PI) - PI;
    a + d * w
}

/// Prises gauche et droite sur le volant tourné de `turn`.
fn grips(wheel: &HandWheel, style: SeatStyle, turn: f32) -> [(Vec3, Vec3); 2] {
    [-1.0f32, 1.0].map(|side| {
        if style == SeatStyle::Saddle {
            // Guidon : il pivote autour de la colonne.
            let out = Quat::from_rotation_y(turn.clamp(-0.7, 0.7)) * (Vec3::X * side);
            return (
                wheel.center + out * (wheel.radius * 0.86),
                Vec3::new(0.0, 0.8, 0.6),
            );
        }
        let facing = Vec3::new(0.0, wheel.tilt.sin(), wheel.tilt.cos());
        let up = Vec3::new(0.0, wheel.tilt.cos(), -wheel.tilt.sin());
        let angle = side * 1.35 - turn.clamp(-GRIP_TURN, GRIP_TURN);
        let out = Vec3::X * angle.sin() + up * angle.cos();
        (
            wheel.center + out * wheel.radius,
            (out * 0.8 + facing * 0.6).normalize(),
        )
    })
}

/// Corps assis à sa place.
fn seated(body: &Body, rig: &Rig, space: &SeatSpace) -> Stance {
    let flesh = FLESH * body.hip_height;
    let saddle = space.style == SeatStyle::Saddle;
    let mut s = Stance {
        hips: space.cushion + Vec3::Y * flesh,
        yaw: 0.0,
        roll: 0.0,
        pelvis: space.recline,
        torso: space.recline * 0.9,
        head: space.recline * 0.25,
        feet: [(Vec3::ZERO, 0.0); 2],
        spread: if saddle { 0.75 } else { 0.18 },
    };
    let back = body.trunk[0] + body.trunk[1] * 0.87;
    // Sous un toit bas : on s'enfonce dans le siège, puis on baisse la tête.
    if let Some(roof) = space.roof {
        let start = s;
        for i in 0..=20 {
            let k = i as f32 / 20.0;
            let lying = k.min(0.7) / 0.7;
            s.pelvis = mix(start.pelvis, SLOUCH.max(start.pelvis), lying);
            s.torso = mix(start.torso, (SLOUCH * 0.92).max(start.torso), lying);
            s.head = mix(start.head, -NECK, ((k - 0.4) / 0.6).max(0.0));
            // Les épaules restent contre le dossier : c'est le bassin qui avance.
            s.hips.z = start.hips.z - back * (s.torso.sin() - start.torso.sin());
            if s.hips.y + body.sitting_height(&s) <= roof - HEADROOM {
                break;
            }
        }
        // Un géant : il s'assied plus bas que le coussin, jamais dans la tôle.
        let over = s.hips.y + body.sitting_height(&s) - (roof - HEADROOM);
        if over > 0.0 {
            s.hips.y = (s.hips.y - over).max(space.floor + flesh * 0.5);
        }
    }
    // Un volant un peu loin : on avance son siège, puis le buste vient à lui.
    if let (Some(wheel), Some(arm)) = (&space.wheel, rig.arms[1]) {
        let reach = (arm.length * 0.97 + arm.palm) * body.scale;
        let aside = rig
            .rest
            .get(arm.chain[0])
            .map_or(0.2, |m| position(m).x.abs())
            * body.scale;
        let shoulder = |s: &Stance| {
            let chest = body.trunk[1] * 0.87;
            s.hips
                + Vec3::new(
                    aside,
                    body.trunk[0] * s.pelvis.cos() + chest * s.torso.cos(),
                    body.trunk[0] * s.pelvis.sin() + chest * s.torso.sin(),
                )
        };
        let grip = grips(wheel, space.style, 0.0)[1].0;
        for i in 0..32 {
            if (grip - shoulder(&s)).length() <= reach {
                break;
            }
            let before = s;
            if !saddle && i < 9 {
                s.hips.z -= 0.02;
                continue;
            }
            s.torso -= 0.04;
            s.pelvis -= 0.03;
            let top = s.hips.y + body.sitting_height(&s);
            if space.roof.is_some_and(|roof| top > roof - HEADROOM) {
                s = before;
                s.hips.z -= 0.02;
            }
        }
    }
    let ankle = space.floor + body.ankle;
    let drop = s.hips.y - ankle;
    for (side, foot) in [-1.0f32, 1.0].into_iter().zip(&mut s.feet) {
        *foot = if saddle {
            let out = space.cushion.x + side * (body.half + 0.09 * body.scale);
            let low = ankle.max(s.hips.y - body.leg * 0.97);
            (Vec3::new(out, low, s.hips.z + 0.02), 0.1)
        } else {
            let toes = 0.17 * body.scale;
            let far = ((body.leg * 0.93).powi(2) - drop * drop).max(0.0).sqrt();
            let room = s.hips.z - (space.cushion.z - space.legroom + toes);
            let ahead = far.min(room).max(0.12 * body.scale);
            let pedal = if space.wheel.is_some() { 0.35 } else { 0.0 };
            let x = s.hips.x + side * body.half * 1.15;
            (Vec3::new(x, ankle, s.hips.z - ahead), pedal)
        };
    }
    s
}

/// Debout, les pieds en `at`.
fn standing(body: &Body, at: Vec3, yaw: f32) -> Stance {
    let across = Quat::from_rotation_y(yaw) * Vec3::X;
    let foot = |side: f32| (at + across * (side * body.half) + Vec3::Y * body.ankle, 0.0);
    Stance {
        hips: at + Vec3::Y * (body.hip_height * 0.985),
        yaw,
        roll: 0.0,
        pelvis: 0.0,
        torso: 0.0,
        head: 0.0,
        feet: [foot(-1.0), foot(1.0)],
        spread: 0.0,
    }
}

/// Quelques pas de `from` à `to` (pieds et lacet), à la part `w` du trajet.
fn walking(body: &Body, from: (Vec3, f32), to: (Vec3, f32), w: f32) -> Stance {
    let way = to.0 - from.0;
    let length = Vec3::new(way.x, 0.0, way.z).length();
    let heading = if length > 0.4 {
        (-way.x).atan2(-way.z)
    } else {
        to.1
    };
    let yaw = mix_angle(from.1, heading, part(w, 0.0, 0.3));
    let yaw = mix_angle(yaw, to.1, part(w, 0.65, 1.0));
    let mut s = standing(body, from.0 + way * w, yaw);
    s.torso = -0.05 * bump(w, 0.0, 1.0);
    let steps = (length / (0.68 * body.scale)).round().max(1.0);
    let phase = w.clamp(0.0, 1.0) * (steps + 1.0);
    let done = phase.floor();
    let across = Quat::from_rotation_y(yaw) * Vec3::X;
    for (index, foot) in s.feet.iter_mut().enumerate() {
        // Les pieds avancent chacun leur tour ; le dernier pas les réunit.
        let landed = |step: f32| ((step + 1.0) / steps).clamp(0.0, 1.0);
        let mine = done as usize % 2 == index;
        let last = if mine { done - 2.0 } else { done - 1.0 };
        let before = if last < 0.0 { 0.0 } else { landed(last) };
        let (along, lift) = if mine {
            let t = phase - done;
            (mix(before, landed(done), ease(t)), bump(t, 0.0, 1.0))
        } else {
            (before, 0.0)
        };
        let side = if index == 0 { -1.0 } else { 1.0 };
        foot.0 = from.0
            + way * along
            + across * (side * body.half)
            + Vec3::Y * (body.ankle + 0.07 * lift * body.scale);
        foot.1 = -0.25 * lift;
    }
    // Hanches plus basses quand les pieds sont écartés.
    let gap = (s.feet[0].0 - s.feet[1].0).length();
    s.hips.y -= (gap - 2.0 * body.half).max(0.0).powi(2) * 0.18;
    s
}

/// Du sol (`u` = 0) à la place (`u` = 1).
fn boarding(body: &Body, space: &SeatSpace, end: &Stance, stand: (Vec3, f32), u: f32) -> Stance {
    let start = standing(body, stand.0, stand.1);
    // Côté d'où l'on monte : −1 à gauche du siège.
    let side = if stand.0.x < end.hips.x { -1.0 } else { 1.0 };
    let saddle = space.style == SeatStyle::Saddle;
    let mut s = *end;
    s.spread = mix(0.0, end.spread, u);
    s.yaw = mix_angle(stand.1, 0.0, part(u, 0.3, 0.9));
    let across = part(u, 0.12, 0.72);
    s.hips = Vec3::new(
        mix(start.hips.x, end.hips.x, across),
        mix(start.hips.y, end.hips.y, part(u, 0.1, 0.75)),
        mix(start.hips.z, end.hips.z, part(u, 0.0, 0.7)),
    );
    // Le pied côté véhicule passe d'abord, l'autre pousse puis suit.
    let first = if side < 0.0 { 1 } else { 0 };
    let settle = part(u, 0.45, 1.0);
    if saddle {
        s.pelvis = mix(0.0, end.pelvis, settle);
        s.torso = mix(0.0, end.torso, settle) - 0.45 * bump(u, 0.05, 0.75);
        s.head = mix(0.0, end.head, settle);
        s.roll = side * 0.18 * bump(u, 0.05, 0.7);
        // Hanches assez hautes pour enjamber.
        s.hips.y += 0.05 * bump(u, 0.1, 0.8) * body.scale;
    } else {
        // Tête et épaules passent sous le pavillon avant de se redresser.
        let duck = bump(u, 0.02, 0.85);
        s.pelvis = mix(0.0, end.pelvis, settle) - 0.25 * duck;
        s.torso = mix(0.0, end.torso, settle) - 0.85 * duck;
        s.head = mix(0.0, end.head, settle) - 0.2 * duck;
        s.roll = -side * 0.2 * duck;
    }
    for (index, foot) in s.feet.iter_mut().enumerate() {
        let (from, to) = (start.feet[index], end.feet[index]);
        let span = if index == first {
            (0.08, 0.5)
        } else {
            (0.5, 0.97)
        };
        let t = part(u, span.0, span.1);
        let arc = bump(u, span.0, span.1);
        foot.0 = from.0.lerp(to.0, t);
        foot.1 = mix(from.1, to.1, t);
        if saddle && index == first {
            // La jambe passe par-dessus l'arrière de la selle.
            foot.0.y += arc * (end.hips.y - to.0.y + 0.12 * body.scale).max(0.2);
            foot.0.z += arc * 0.5 * body.scale;
            foot.1 -= 0.6 * arc;
        } else {
            foot.0.y += arc * (0.14 + (to.0.y - from.0.y).max(0.0) * 0.4) * body.scale;
        }
        // Une jambe n'est pas élastique.
        let hip = s.hips + Vec3::X * ((index as f32 * 2.0 - 1.0) * body.half);
        let reach = foot.0 - hip;
        foot.0 = hip + reach.clamp_length_max(body.leg * 0.995);
    }
    s
}

/// Place l'os `i` en `at` avec la rotation `turn` (repère de calcul).
fn set_global(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    root: Mat4,
    i: usize,
    at: Vec3,
    turn: Quat,
) {
    set_global_rotation(skeleton, pose, root, i, turn);
    let globals = pose.globals(skeleton, root);
    let parent = skeleton
        .nodes
        .get(i)
        .and_then(|n| n.parent)
        .and_then(|p| globals.get(p))
        .copied()
        .unwrap_or(root);
    if let Some(n) = pose.nodes.get_mut(i) {
        n.translation = parent.inverse().transform_point3(at);
    }
}

/// Place le bassin, le buste et la tête : hanches, lacet et roulis dans `frame`, puis les trois
/// inclinaisons depuis la verticale.
#[allow(clippy::too_many_arguments)]
pub(crate) fn trunk(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    rig: &Rig,
    body: &Body,
    (hips, yaw, roll): (Vec3, f32, f32),
    pitches: [f32; 3],
    root: Mat4,
    frame: Mat4,
) {
    let rest = |i: usize| rig.rest.get(i).map_or(Quat::IDENTITY, rotation);
    let turn = rotation(&frame) * Quat::from_rotation_y(yaw) * Quat::from_rotation_z(-roll);
    let [pelvis, torso, head] = pitches.map(|angle| turn * Quat::from_rotation_x(angle));
    set_global(
        skeleton,
        pose,
        root,
        body.pelvis,
        frame.transform_point3(hips) - pelvis * (body.hips * body.scale),
        pelvis * rest(body.pelvis),
    );
    set_global_rotation(skeleton, pose, root, body.torso, torso * rest(body.torso));
    set_global_rotation(skeleton, pose, root, body.head, head * rest(body.head));
}

/// Pose d'un corps : `frame` est le repère de la place.
fn build(
    skeleton: &Skeleton,
    rig: &Rig,
    body: &Body,
    s: &Stance,
    root: Mat4,
    frame: Mat4,
) -> LocalPose {
    let mut pose = LocalPose::rest(skeleton);
    let axes = rotation(&frame);
    let rest = |i: usize| rig.rest.get(i).map_or(Quat::IDENTITY, rotation);
    let hips = frame.transform_point3(s.hips);
    trunk(
        skeleton,
        &mut pose,
        rig,
        body,
        (s.hips, s.yaw, s.roll),
        [s.pelvis, s.torso, s.head],
        root,
        frame,
    );
    let flat = axes * Quat::from_rotation_y(s.yaw);
    for (index, chain) in body.legs.into_iter().enumerate() {
        let side = index as f32 * 2.0 - 1.0;
        let (ankle, toes) = s.feet[index];
        let target = frame.transform_point3(ankle);
        // Genou devant et un peu dehors ; assis, il monte.
        let pole = hips
            + flat
                * Vec3::new(side * (0.1 + s.spread * 1.4), 0.35, -1.0 + 0.2 * s.spread)
                * (body.leg * 2.0);
        two_bone_ik(skeleton, &mut pose, root, chain, target, pole, 1.0);
        align_hinge(skeleton, &mut pose, root, &rig.rest, chain, -1.0);
        let sole = flat * Quat::from_rotation_x(toes) * rest(chain[2]);
        set_global_rotation(skeleton, &mut pose, root, chain[2], sole);
    }
    pose
}

/// Mains gauche puis droite : volant, cuisses ou montant de la portière.
#[allow(clippy::too_many_arguments)]
fn hands(
    skeleton: &Skeleton,
    body: &Body,
    pose: &LocalPose,
    space: &SeatSpace,
    root: Mat4,
    frame: Mat4,
    u: f32,
    turn: f32,
    from_left: bool,
    leaving: bool,
) -> [Grip; 2] {
    let axes = rotation(&frame);
    let globals = pose.globals(skeleton, root);
    let hold = part(u, 0.62, 0.97);
    let mut out: [Grip; 2] = [None; 2];
    let on_wheel = space.wheel.map(|w| grips(&w, space.style, turn));
    for (index, grip) in out.iter_mut().enumerate() {
        let inner = (index == 1) == from_left;
        // Montant, puis toit : la main côté véhicule aide à descendre dans le siège.
        let help = if leaving { 0.0 } else { bump(u, 0.02, 0.62) };
        if hold <= 0.0 {
            if inner && help > 0.0 {
                let side = if from_left { -1.0 } else { 1.0 };
                let (y, x) = match (space.roof, space.style) {
                    (Some(roof), _) => (roof + 0.02, space.cushion.x + side * 0.3),
                    // Une main sur la selle ou le dossier.
                    _ => (space.cushion.y + 0.05, space.cushion.x),
                };
                let at = Vec3::new(x, y, space.cushion.z - 0.25);
                *grip = Some((frame.transform_point3(at), axes * Vec3::Y, ease(help)));
            }
            continue;
        }
        let (point, normal) = if let Some(points) = &on_wheel {
            let (p, n) = points[index];
            (frame.transform_point3(p), axes * n)
        } else {
            let [hip, knee, _] =
                body.legs[index].map(|i| globals.get(i).map_or(Vec3::ZERO, position));
            let along = (knee - hip).normalize_or(axes * Vec3::NEG_Z);
            let up = axes * Vec3::Y;
            let up = (up - along * up.dot(along)).normalize_or(up);
            (hip.lerp(knee, 0.72) + up * (0.075 * body.scale), up)
        };
        *grip = Some((point, normal, hold));
    }
    out
}

/// Doigts fermés sur la jante d'un volant ou un guidon (3 cm de diamètre), radians.
const WHEEL_GRIP: crate::fingers::Posture = [
    [0.5, 0.15, 0.35, 0.4],
    [0.0, 0.95, 1.25, 0.55],
    [0.0, 1.0, 1.25, 0.6],
    [0.0, 1.0, 1.25, 0.6],
    [0.0, 1.05, 1.2, 0.6],
];

/// Ferme les doigts d'une main sur le volant, si le modèle en a.
pub(crate) fn curl(
    skeleton: &Skeleton,
    rig: &Rig,
    pose: &mut LocalPose,
    root: Mat4,
    index: usize,
    w: f32,
) {
    // `rig.arms` : droite puis gauche.
    let Some(arm) = rig.arms[1 - index] else {
        return;
    };
    if let Some(hand) = &skeleton.hands[1 - index] {
        let posture = hand.shape.clamp(&WHEEL_GRIP);
        crate::fingers::apply(skeleton, pose, hand, arm.grip, &rig.rest, &posture, w);
        return;
    }
    let hand = arm.chain[2];
    let globals = pose.globals(skeleton, root);
    let Some(palm) = globals.get(hand).map(rotation) else {
        return;
    };
    let thumb = palm * arm.grip * Vec3::Y;
    let bend = Quat::from_axis_angle(thumb, 1.25 * arm.side * w);
    for (i, node) in skeleton.nodes.iter().enumerate() {
        if node.parent == Some(hand)
            && let Some(now) = globals.get(i).map(rotation)
        {
            set_global_rotation(skeleton, pose, root, i, bend * now);
        }
    }
}

/// Repère de la place, sans l'échelle du personnage.
fn seat_frame(sitting: &Sitting, root: &Mat4, origin: DVec3) -> Mat4 {
    let placed = sitting.frame.map(|f| f.seen_from(origin).matrix());
    let m = placed.unwrap_or(*root);
    Mat4::from_rotation_translation(rotation(&m), position(&m))
}

/// Remplace `pose` par celle du corps assis, `extra` secondes après le dernier calcul.
pub(crate) fn apply_sitting(
    sitting: &Sitting,
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    (origin, root): (DVec3, Mat4),
    extra: f32,
) {
    let space = &sitting.space;
    if space.style == SeatStyle::Free {
        return;
    }
    let rig = Rig::new(skeleton);
    let scale = root.transform_vector3(Vec3::X).length();
    let Some(body) = Body::new(skeleton, &rig, scale) else {
        return;
    };
    let frame = seat_frame(sitting, &root, origin);
    let progress = (sitting.progress + sitting.rate * extra).clamp(0.0, 1.0);
    let end = seated(&body, &rig, space);
    let leaving = sitting.frame.is_some();
    // En descendant, il rejoint l'endroit où il est vraiment, même s'il s'éloigne déjà.
    let from = if leaving {
        let inverse = frame.inverse();
        let ahead = inverse.transform_vector3(root.transform_vector3(Vec3::NEG_Z));
        (
            inverse.transform_point3(position(&root)),
            (-ahead.x).atan2(-ahead.z),
        )
    } else {
        sitting.from
    };
    let door = {
        let side = if space.door.x < end.hips.x { -1.0 } else { 1.0 };
        (space.door, side * 0.5)
    };
    let approach = sitting.approach.clamp(0.0, 0.9);
    let (stance, u) = if progress >= 1.0 {
        (end, 1.0)
    } else if progress < approach {
        (walking(&body, from, door, progress / approach), 0.0)
    } else {
        let u = (progress - approach) / (1.0 - approach);
        let stand = if leaving { from } else { door };
        (boarding(&body, space, &end, stand, u), u)
    };
    let mut made = build(skeleton, &rig, &body, &stance, root, frame);
    let turn = sitting.turn.0 + sitting.turn.1 * extra;
    let from_left = (if leaving { from.0.x } else { space.door.x }) < end.hips.x;
    let wanted = hands(
        skeleton, &body, &made, space, root, frame, u, turn, from_left, leaving,
    );
    for (index, grip) in wanted.into_iter().enumerate() {
        let (Some((goal, normal, weight)), Some(arm)) = (grip, rig.arms[1 - index]) else {
            continue;
        };
        // Le geste complet, puis un mélange : le coude ne saute pas quand la main se lève.
        let mut held = made.clone();
        place_hand(
            skeleton,
            &mut held,
            root,
            &rig,
            &arm,
            Goal {
                at: goal,
                normal: Some(normal),
                turn: None,
            },
            1.0,
        );
        if space.wheel.is_some() {
            curl(skeleton, &rig, &mut held, root, index, 1.0);
        }
        made.blend(&held, weight);
    }
    // Du geste en cours au calcul, et retour à la marche.
    let own = if leaving {
        part(progress, 0.0, 0.3)
    } else {
        part(progress, 0.0, 0.12)
    };
    if own < 1.0 {
        if !leaving {
            // L'animation se joue là d'où il vient.
            let stood = frame
                * Mat4::from_scale_rotation_translation(
                    Vec3::splat(scale),
                    Quat::from_rotation_y(from.1),
                    from.0,
                );
            if let Some(m) = pose.globals(skeleton, stood).get(body.pelvis) {
                let (at, turn) = (position(m), rotation(m));
                set_global(skeleton, pose, root, body.pelvis, at, turn);
            }
        }
        pose.blend(&made, own);
    } else {
        *pose = made;
    }
}

/// Ce que mesure un corps assis, en mètres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SittingReport {
    /// 0 : au sol ; 1 : assis.
    pub progress: f32,
    /// Du sommet du crâne au toit (négatif : il le traverse). Absent sans toit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_clearance: Option<f32>,
    /// De la paume gauche, puis droite, à la jante du volant ou à la poignée du guidon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hands_to_wheel: Option<[f32; 2]>,
    /// Des semelles, gauche puis droite, au plancher.
    pub feet_to_floor: [f32; 2],
    /// De l'assise du corps au coussin.
    pub hips_to_cushion: f32,
    /// Inclinaison du buste (degrés, positive vers l'arrière).
    pub recline: f32,
}

/// Mesure la pose assise de `entity` : `None` si elle n'est pas dans un véhicule ou si son
/// modèle n'a pas de squelette humain.
#[must_use]
pub fn sitting_report(world: &World, entity: Entity) -> Option<SittingReport> {
    let sitting = world.get::<Sitting>(entity).copied()?;
    let space = sitting.space;
    let shown = evaluate_entity(world, entity, 0.0, None)?;
    let rig = Rig::new(&shown.skeleton);
    let scale = shown.root.transform_vector3(Vec3::X).length();
    let body = Body::new(&shown.skeleton, &rig, scale)?;
    let inverse = seat_frame(&sitting, &shown.root, shown.origin).inverse();
    let global = |i: usize| shown.globals.get(i).copied().unwrap_or_default();
    let at = |i: usize| inverse.transform_point3(position(&global(i)));
    let turned = |i: usize| {
        rotation(&inverse)
            * rotation(&global(i))
            * rig.rest.get(i).map_or(Quat::IDENTITY, rotation).inverse()
    };
    let crown = at(body.head) + turned(body.head) * Vec3::Y * body.trunk[2];
    let palm = |right: bool| {
        let arm = rig.arms[usize::from(!right)]?;
        let axes = rotation(&inverse) * rotation(&global(arm.chain[2])) * arm.grip;
        Some(at(arm.chain[2]) + axes * Vec3::NEG_Z * (arm.palm * scale))
    };
    let hands = space.wheel.and_then(|wheel| {
        let to = |p: Vec3| {
            if space.style == SeatStyle::Saddle {
                return grips(&wheel, space.style, sitting.turn.0)
                    .iter()
                    .map(|g| g.0.distance(p))
                    .fold(f32::MAX, f32::min);
            }
            let axis = Vec3::new(0.0, wheel.tilt.sin(), wheel.tilt.cos());
            let from = p - wheel.center;
            let high = from.dot(axis);
            ((from - axis * high).length() - wheel.radius).hypot(high)
        };
        Some([to(palm(false)?), to(palm(true)?)])
    });
    let hips = (at(body.legs[0][0]) + at(body.legs[1][0])) * 0.5;
    let up = turned(body.torso) * Vec3::Y;
    Some(SittingReport {
        progress: sitting.progress,
        head_clearance: space.roof.map(|roof| roof - crown.y),
        hands_to_wheel: hands,
        feet_to_floor: body.legs.map(|leg| at(leg[2]).y - body.ankle - space.floor),
        hips_to_cushion: hips.y - FLESH * body.hip_height - space.cushion.y,
        recline: (FRAC_PI_2 - up.y.atan2(up.z)).to_degrees(),
    })
}
