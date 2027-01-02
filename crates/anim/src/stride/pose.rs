//! Pose du corps au-dessus des pieds : cycles captés, équilibre, puis jambes posées.

use std::f32::consts::PI;

use glam::{DVec3, Mat4, Quat, Vec3};

use super::cycle::{ModelGait, STRAIGHT};
use super::smoothstep;
use super::state::{Body, Moment, Placed, StrideState};
use crate::body::rotation;
use crate::gait::Leg;
use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

/// Amplitude d'une cheville en l'air, de part et d'autre du repos (rad) : flexion plantaire de
/// 45° environ (Boone et Azen 1979 : 56° ± 6).
const ANKLE: f32 = 0.75;

/// Pose de la foulée à la part `alpha` (0 à 1) du dernier pas de temps. `root` : place affichée
/// du modèle, mesurée depuis `origin`.
#[must_use]
pub fn stride_pose(
    state: &StrideState,
    skeleton: &Skeleton,
    (origin, root): (DVec3, Mat4),
    alpha: f32,
) -> LocalPose {
    let gait: &ModelGait = state.gait();
    let scale = root.to_scale_rotation_translation().0.y;
    let body = Body { gait, scale };
    let m = state.at(&body, alpha);
    let size = body.size();
    let step = 60.0 / m.cadence.max(1.0) / scale.max(1e-3).sqrt();
    let pace = m.velocity.with_y(0.0).length() / size.sqrt();
    let (phase, strength) = m.captured();
    let (mut pose, mut pelvis) = gait.body(phase, strength, m.run, pace, (step, m.duty));
    if m.air {
        // Les bras s'ouvrent un peu, les jambes se posent plus bas.
        pelvis.y -= 0.02 * gait.walker.leg;
    }
    let up = root.inverse();
    // Les pieds sont dans le monde. Affiché ailleurs que là où il marche (tir jugé dans le
    // passé, corps porté), le personnage emmène ses pieds.
    let here = origin + root.w_axis.truncate().as_dvec3();
    let place = state.shown(m.place, alpha);
    let ahead = root.transform_vector3(Vec3::NEG_Z);
    let from = Placed {
        at: place,
        yaw: m.yaw,
    };
    let to = Placed {
        at: here,
        yaw: (-ahead.x).atan2(-ahead.z),
    };
    let away = state.loose || (here - place).with_y(0.0).length() > f64::from(0.5 * size);
    let near = |p: DVec3| {
        let p = state.shown(p, alpha);
        let p = if away { from.bring(&to, p) } else { p };
        up.transform_point3((p - origin).as_vec3())
    };
    // Hauteur du corps : celle de ses appuis plutôt que celle de l'entité, qui saute de marche
    // en marche.
    let lift = (m.base - m.place.y) as f32 + m.squash.max(-0.35 * size) - m.low;
    pelvis.y += lift / scale.max(1e-6);
    let (lean, tilt) = m.posture(&body);
    gait.put_pelvis(&mut pose, lean * pelvis, lean * tilt);
    stand_on(&m, &body, skeleton, &mut pose, root, &near);
    pose
}

/// Pose les jambes : bassin abaissé si un pied est trop loin, puis cuisse, tibia, pied, orteils.
fn stand_on(
    m: &Moment,
    body: &Body<'_>,
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    root: Mat4,
    near: &dyn Fn(DVec3) -> Vec3,
) {
    let walker = &body.gait.walker;
    let mut above = Mat4::IDENTITY;
    let mut chain = Vec::with_capacity(6);
    let mut node = Some(walker.pelvis);
    while let Some(i) = node {
        chain.push(i);
        node = skeleton.nodes[i].parent;
    }
    for &i in chain.iter().skip(1).rev() {
        above *= pose.nodes[i].matrix();
    }
    let to_model = rotation(&root).inverse();
    let hips = |pose: &LocalPose| {
        let pelvis = above * pose.nodes[walker.pelvis].matrix();
        let at = [0, 1]
            .map(|s| pelvis.transform_point3(pose.nodes[walker.legs[s].chain[0]].translation));
        (pelvis, at)
    };
    let (_, at) = hips(pose);
    let long = walker
        .legs
        .each_ref()
        .map(|l| l.bones.iter().sum::<f32>() * STRAIGHT);
    // Une jambe n'atteint pas son pied : le talon se lève d'abord, puis le bassin descend. Un
    // pied en l'air vient à la jambe.
    let mut drop = 0.0f32;
    let mut feet = [0, 1].map(|side| {
        let foot = |more: f32| {
            let (at, turn, pitch) = m.ankle(body, side, more);
            (near(at), to_model * turn, pitch)
        };
        let short = |f: &(Vec3, Quat, f32)| (at[side] - f.0).length() > long[side];
        let mut now = foot(0.0);
        // Se lever sur l'avant du pied ne sert que si le corps est parti devant lui : parti de
        // côté, dans un virage serré, il plie l'autre genou et se penche.
        let gone = (at[side] - now.0).dot((now.1 * walker.forward).with_y(0.0));
        let room = m.heel_room(body, side) * smoothstep(gone / (0.15 * walker.leg));
        if room > 0.0 && short(&now) {
            let (mut low, mut high) = (0.0, room);
            for _ in 0..8 {
                let half = (low + high) * 0.5;
                if short(&foot(half)) {
                    low = half;
                } else {
                    high = half;
                }
            }
            now = foot(high);
        }
        now
    });
    for side in 0..2 {
        let to = at[side] - feet[side].0;
        let height = (long[side].powi(2) - to.with_y(0.0).length_squared())
            .max(0.0)
            .sqrt();
        drop = drop.max((to.y - height) * m.holds(side));
    }
    if drop > 0.0 {
        let local = rotation(&above).inverse() * (Vec3::NEG_Y * drop.min(0.35 * walker.leg))
            / above.to_scale_rotation_translation().0;
        pose.nodes[walker.pelvis].translation += local;
    }
    let (_, at) = hips(pose);
    for side in 0..2 {
        if m.holds(side) < 1.0 {
            // Trop loin, il s'élève sans reculer : son talon reste au-delà du nez de la marche.
            let to = feet[side].0 - at[side];
            let wide = to.with_y(0.0).length();
            feet[side].0 = at[side]
                + if to.length() <= long[side] {
                    to
                } else if wide < 0.8 * long[side] {
                    to.with_y(-(long[side].powi(2) - wide * wide).sqrt())
                } else {
                    to.clamp_length_max(long[side])
                };
        }
    }
    let (pelvis, at) = hips(pose);
    let ahead = rotation(&pelvis) * walker.pelvis_rest.inverse() * walker.forward;
    for side in 0..2 {
        let (ankle, turn, pitch) = feet[side];
        let toes = turn * walker.forward;
        // Le genou plie entre la direction du bassin et celle du pied.
        let bend = (ahead.with_y(0.0).normalize_or_zero() * 0.35
            + toes.with_y(0.0).normalize_or_zero())
        .normalize_or(walker.forward);
        let leg = &walker.legs[side];
        let free = 1.0 - m.holds(side);
        let mut set = |ankle: Vec3| {
            let shank = place_leg(
                pose,
                rotation(&pelvis),
                leg,
                at[side],
                ankle,
                bend,
                walker.forward,
            );
            let foot = shank.inverse() * turn * leg.foot_rest;
            // En l'air, la cheville garde l'amplitude d'une cheville.
            let rest = leg.shank_rest.inverse() * leg.foot_rest;
            let (axis, angle) = (foot * rest.inverse()).normalize().to_axis_angle();
            let angle = if angle > PI { angle - 2.0 * PI } else { angle };
            let most = angle.clamp(-ANKLE, ANKLE);
            let foot = Quat::from_axis_angle(axis, angle + (most - angle) * free) * rest;
            pose.nodes[leg.chain[2]].rotation = foot.normalize();
            let turned = shank * foot * leg.foot_rest.inverse();
            let lowest = |q: Quat| (q * leg.heel).y.min((q * leg.tip).y);
            lowest(turn) - lowest(turned)
        };
        // Retenue par sa cheville, la semelle pend plus bas que prévu : le pied monte d'autant.
        let sunk = set(ankle);
        if sunk > 1e-3 {
            set(ankle + Vec3::Y * sunk);
        }
        // Le pied se lève sur ses orteils, qui restent à plat.
        if let Some(toe) = leg.toe {
            let hold = if m.feet[side].planted {
                1.0
            } else {
                (1.0 - m.swing(side) * 3.0)
                    .max(m.swing(side) * 3.0 - 2.0)
                    .max(0.0)
            };
            let flex = (-pitch).clamp(0.0, 1.1) * hold;
            let across = walker.forward.cross(Vec3::Y);
            let local =
                leg.foot_rest.inverse() * Quat::from_axis_angle(across, flex) * leg.toe_rest;
            pose.nodes[toe].rotation = local.normalize();
        }
    }
}

/// Cuisse et tibia vers `ankle` (repère du modèle), genou vers `bend`. Le genou est une
/// charnière : son axe reste celui du repos. Renvoie la rotation du tibia.
fn place_leg(
    pose: &mut LocalPose,
    pelvis: Quat,
    leg: &Leg,
    hip: Vec3,
    ankle: Vec3,
    bend: Vec3,
    forward: Vec3,
) -> Quat {
    let [a, b] = leg.bones;
    let to = ankle - hip;
    let far = to.length().min(a + b - 1e-4).max((a - b).abs() + 1e-4);
    let along = to.normalize_or(Vec3::NEG_Y);
    let right = forward.cross(Vec3::Y);
    let side = bend.cross(-along).normalize_or(right);
    let out = (-along).cross(side);
    let cos = ((a * a + far * far - b * b) / (2.0 * a * far)).clamp(-1.0, 1.0);
    let knee = hip + along * (a * cos) + out * (a * (1.0 - cos * cos).max(0.0).sqrt());
    let thigh = leg.thigh_turn(knee - hip, right, side) * leg.thigh_rest;
    let shank = leg.shank_turn(hip + along * far - knee, right, side) * leg.shank_rest;
    pose.nodes[leg.chain[0]].rotation = (pelvis.inverse() * thigh).normalize();
    pose.nodes[leg.chain[1]].rotation = (thigh.inverse() * shank).normalize();
    shank
}
