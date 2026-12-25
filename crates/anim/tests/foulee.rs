//! Foulée (phase 190) : le composant `Stride` conduit comme en jeu (place à 20 Hz, image à
//! 120 Hz), mesuré par l'analyse de la marche et comparé au tableau de la phase.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{DVec3, Mat4, Quat, Vec3};
use se_anim::gait::{GaitKind, GaitRecorder, GaitReport, sole_of_glb};
use se_anim::stride::{ModelGait, Stride, StrideState, stride_pose};
use se_anim::{Skeleton, skeleton_from_glb_bytes};

const TICK: f32 = 0.05;
const FRAMES: usize = 6;

struct Person {
    skeleton: Arc<Skeleton>,
    gait: Arc<ModelGait>,
}

fn person(path: &str) -> Person {
    let bytes = std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let skeleton = Arc::new(skeleton_from_glb_bytes(&bytes).unwrap());
    let sole = sole_of_glb(&bytes, &skeleton).ok().flatten();
    let gait = Arc::new(ModelGait::build(path, &skeleton, sole).unwrap());
    Person { skeleton, gait }
}

fn reference() -> Person {
    person("tests/data/15_mouvements.glb")
}

type Ground<'a> = &'a dyn Fn(f64, f64) -> f64;

/// Conduit le personnage : `drive(t)` donne sa place et sa direction à chaque tick. Mesure
/// entre `from` et `to` secondes.
fn drive(
    who: &Person,
    scale: f32,
    drive: &dyn Fn(f32) -> (DVec3, f32),
    ground: Ground,
    (from, to): (f32, f32),
) -> GaitRecorder {
    let stride = Stride::default();
    let (at, yaw) = drive(0.0);
    let mut state = StrideState::standing(who.gait.clone(), at, yaw, scale);
    let step = TICK / FRAMES as f32;
    let mut recorder = GaitRecorder::new(who.skeleton.clone(), None, step).unwrap();
    let query = |p: DVec3| {
        let y = ground(p.x, p.z);
        (y <= p.y).then_some(y)
    };
    let (mut last, mut last_yaw) = (at, yaw);
    for tick in 1..=(to / TICK) as usize {
        let (next, yaw) = drive(tick as f32 * TICK);
        state.step((next, yaw, scale), TICK, &query);
        for i in 0..FRAMES {
            let alpha = i as f32 / FRAMES as f32;
            let time = (tick as f32 - 1.0 + alpha) * TICK;
            let place = last.lerp(next, f64::from(alpha));
            let turn = last_yaw + (yaw - last_yaw) * alpha;
            let root = Mat4::from_scale_rotation_translation(
                Vec3::splat(scale),
                Quat::from_rotation_y(turn),
                place.as_vec3(),
            );
            let pose = stride_pose(&stride, &state, &who.skeleton, (DVec3::ZERO, root), alpha);
            if time >= from {
                let globals = pose.globals(&who.skeleton, root);
                recorder.push(&globals, root, DVec3::ZERO, &|p| {
                    ground(f64::from(p.x), f64::from(p.z)) as f32
                });
            }
        }
        (last, last_yaw) = (next, yaw);
    }
    recorder
}

/// Ligne droite vers l'avant (-Z) à vitesse constante.
fn straight(speed: f32) -> impl Fn(f32) -> (DVec3, f32) {
    move |t| (DVec3::Z * f64::from(-speed * t), 0.0)
}

fn show(name: &str, r: &GaitReport) {
    println!(
        "{name}: {:?} v={:.2} cad={:?} foulée={:?} appui={:?} double={:?} vol={:.3} genou={:.0?} hanche={:.0} tronc={:.1} tour={:.0} moy={:?} pic={:.2} gliss={:.2} enf={:.2} pire={:?}\n   {:?}",
        r.kind, r.speed_m_s, r.cadence_steps_min, r.stride_m, r.stance_pct, r.double_support_pct,
        r.flight_s, r.knee_swing_deg, r.hip_range_deg, r.trunk_lean_deg, r.turn_rate_deg_s,
        r.mean_force_bw, r.peak_force_bw, r.worst_slip_cm, r.sunk_cm, r.worst_joint, r.problems
    );
}

fn flat(_: f64, _: f64) -> f64 {
    0.0
}

#[test]
fn explore() {
    let _ = GaitKind::Walking;
    let p = reference();
    for v in [0.5, 1.11, 1.6, 2.75, 4.0, 6.0] {
        let r = drive(&p, 1.0, &straight(v), &flat, (3.0, 9.0)).report().unwrap();
        show(&format!("{v} m/s"), &r);
    }
}
