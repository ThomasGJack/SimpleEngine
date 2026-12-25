//! Foulée (phase 190) : le composant `Stride` conduit comme en jeu (place à 20 Hz, image à
//! 120 Hz), mesuré par l'analyse de la marche et comparé au tableau de la phase (fiche
//! `docs/references-calculees/docs/15_marche.md`).
#![allow(clippy::unwrap_used)]

use std::f32::consts::PI;
use std::sync::Arc;

use glam::{DVec3, Mat4, Quat, Vec3};
use se_anim::gait::{GaitKind, GaitRecorder, GaitReport, Sole, sole_of_glb};
use se_anim::stride::{ModelGait, Stride, StrideState, stride_pose};
use se_anim::{Skeleton, skeleton_from_glb_bytes};

const TICK: f32 = 0.05;
const FRAMES: usize = 6;
/// Glissement permis par appui (cm).
const SLIP: f32 = 1.0;

struct Person {
    skeleton: Arc<Skeleton>,
    gait: Arc<ModelGait>,
    sole: Option<Sole>,
}

fn person(path: &str) -> Person {
    let bytes = std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let skeleton = Arc::new(skeleton_from_glb_bytes(&bytes).unwrap());
    let sole = sole_of_glb(&bytes, &skeleton).ok().flatten();
    let gait = Arc::new(ModelGait::build(path, &skeleton, sole).unwrap());
    Person {
        skeleton,
        gait,
        sole,
    }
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
    // Un modèle Mixamo regarde vers +Z : l'entité fait demi-tour.
    let back = if who.gait.walker.forward.z > 0.0 {
        PI
    } else {
        0.0
    };
    let drive = |t: f32| {
        let (at, yaw) = drive(t);
        (at, yaw + back)
    };
    let (at, yaw) = drive(0.0);
    let mut state = StrideState::standing(who.gait.clone(), at, yaw, scale);
    let step = TICK / FRAMES as f32;
    let mut recorder = GaitRecorder::new(who.skeleton.clone(), who.sole, step).unwrap();
    let query = |p: DVec3| {
        let y = ground(p.x, p.z);
        (y <= p.y).then_some(y)
    };
    let (mut last, mut last_yaw) = (at, yaw);
    for tick in 1..=(to / TICK) as usize {
        let (next, yaw) = drive(tick as f32 * TICK);
        state.step(&stride, (next, yaw, scale), TICK, &query);
        for i in 0..FRAMES {
            let alpha = i as f32 / FRAMES as f32;
            let time = (tick as f32 - 1.0 + alpha) * TICK;
            if time < from {
                continue;
            }
            let place = last.lerp(next, f64::from(alpha));
            let turn = last_yaw + (yaw - last_yaw) * alpha;
            let root = Mat4::from_scale_rotation_translation(
                Vec3::splat(scale),
                Quat::from_rotation_y(turn),
                place.as_vec3(),
            );
            let pose = stride_pose(&state, &who.skeleton, (DVec3::ZERO, root), alpha);
            let globals = pose.globals(&who.skeleton, root);
            recorder.push(&globals, root, DVec3::ZERO, &|p| {
                ground(f64::from(p.x), f64::from(p.z)) as f32
            });
        }
        (last, last_yaw) = (next, yaw);
    }
    recorder
}

/// Ligne droite vers l'avant (-Z) à vitesse constante.
fn straight(speed: f32) -> impl Fn(f32) -> (DVec3, f32) {
    move |t| (DVec3::Z * f64::from(-speed * t), 0.0)
}

fn flat(_: f64, _: f64) -> f64 {
    0.0
}

fn near(what: &str, value: f32, want: f32, tolerance: f32) {
    assert!(
        (value - want).abs() <= tolerance,
        "{what} : {value:.3}, attendu {want} ± {tolerance:.3}"
    );
}

fn within(what: &str, value: f32, range: std::ops::RangeInclusive<f32>) {
    assert!(
        range.contains(&value),
        "{what} : {value:.3}, attendu {range:?}"
    );
}

/// Les pieds portent sans glisser ni entrer dans le sol, et la force moyenne vaut le poids.
fn sound(what: &str, r: &GaitReport) {
    within(
        &format!("{what}, glissement (cm)"),
        r.worst_slip_cm,
        0.0..=SLIP,
    );
    within(&format!("{what}, enfoncement (cm)"), r.sunk_cm, 0.0..=1.2);
}

fn at_speed(who: &Person, scale: f32, speed: f32) -> GaitReport {
    drive(who, scale, &straight(speed), &flat, (3.0, 9.0))
        .report()
        .unwrap()
}

#[test]
fn walk_matches_the_reference() {
    let r = at_speed(&reference(), 1.0, 1.11);
    assert_eq!(r.kind, GaitKind::Walking);
    near("vitesse", r.speed_m_s, 1.11, 1.11 * 0.03);
    near("cadence", r.cadence_steps_min.unwrap(), 102.0, 3.06);
    near("foulée", r.stride_m.unwrap(), 1.31, 1.31 * 0.03);
    near("appui", r.stance_pct.unwrap(), 63.0, 5.0);
    near("double appui", r.double_support_pct.unwrap(), 29.0, 5.0);
    for knee in r.knee_swing_deg {
        within("genou en vol", knee, 60.0..=72.0);
    }
    near("force moyenne", r.mean_force_bw.unwrap(), 1.0, 0.03);
    sound("marche", &r);
}

#[test]
fn run_matches_the_reference() {
    let r = at_speed(&reference(), 1.0, 2.75);
    assert_eq!(r.kind, GaitKind::Running);
    near("vitesse", r.speed_m_s, 2.75, 2.75 * 0.03);
    near("cadence", r.cadence_steps_min.unwrap(), 149.0, 4.47);
    near("foulée", r.stride_m.unwrap(), 2.26, 2.26 * 0.03);
    near("appui", r.stance_pct.unwrap(), 31.0, 3.0);
    within("temps en l'air", r.flight_s, 0.13..=0.18);
    within("pic de force", r.peak_force_bw, 2.1..=3.0);
    for knee in r.knee_swing_deg {
        within("genou en vol", knee, 90.0..=106.0);
    }
    near("force moyenne", r.mean_force_bw.unwrap(), 1.0, 0.03);
    sound("course", &r);
}

#[test]
fn every_size_and_skeleton_walks_and_runs() {
    let mut strides = Vec::new();
    for (name, path, scale) in [
        ("moteur", "../../assets/models/personnage.glb", 1.0),
        ("mixamo", "../../assets/models/mixamo_demo.glb", 1.0),
        ("1,20 m", "tests/data/15_mouvements.glb", 0.684),
        ("2,10 m", "tests/data/15_mouvements.glb", 1.197),
    ] {
        let p = person(path);
        for speed in [0.6, 1.11, 2.75, 5.0] {
            let what = format!("{name} à {speed} m/s");
            let r = at_speed(&p, scale, speed);
            near(
                &format!("{what}, vitesse"),
                r.speed_m_s,
                speed,
                speed * 0.03,
            );
            near(
                &format!("{what}, force"),
                r.mean_force_bw.unwrap(),
                1.0,
                0.03,
            );
            sound(&what, &r);
            if speed == 1.11 {
                strides.push(r.stride_m.unwrap());
            }
        }
    }
    assert!(
        strides[2] + 0.2 < strides[3],
        "la foulée suit la taille : {strides:?}"
    );
}

/// Arrêt de course de la fiche 15d : 2,64 à 0,2 m/s en 1,25 s et 1,60 m.
fn stop(t: f32) -> (DVec3, f32) {
    let (mut v, mut d, mut x) = (2.64f32, 0.0f32, 0.0f32);
    let start = 3.0;
    if t < start {
        return (DVec3::Z * f64::from(-v * t), 0.0);
    }
    while x < t - start && v > 0.0 {
        v = (v - (1.247 + 0.55 * v) * 0.001).max(0.0);
        d += v * 0.001;
        x += 0.001;
    }
    (DVec3::Z * f64::from(-2.64 * start - d), 0.0)
}

#[test]
fn a_run_stops_in_several_steps() {
    let r = drive(&reference(), 1.0, &stop, &flat, (2.0, 6.0))
        .report()
        .unwrap();
    sound("arrêt", &r);
    let braking = r.footfalls.iter().filter(|f| f.start_s > 1.0).count();
    assert!(braking >= 3, "l'arrêt prend plusieurs pas : {braking}");
}

/// Virage de 91°, ralenti à 0,55 m/s.
fn corner(t: f32) -> (DVec3, f32) {
    let (mut yaw, mut at, mut v, mut x) = (0.0f32, DVec3::ZERO, 1.0f32, 0.0f32);
    while x < t {
        let left = if x > 3.0 {
            91f32.to_radians() - yaw
        } else {
            0.0
        };
        yaw += (left * 6.0).min(160f32.to_radians()) * 0.002;
        let want = if left > 0.5 { 0.55 } else { 1.0 };
        v += (want - v).clamp(-0.004, 0.004);
        at += (Quat::from_rotation_y(yaw) * Vec3::NEG_Z * v * 0.002).as_dvec3();
        x += 0.002;
    }
    (at, yaw)
}

#[test]
fn a_corner_pivots_without_sliding() {
    let p = reference();
    let r = drive(&p, 1.0, &corner, &flat, (2.0, 6.0)).report().unwrap();
    sound("virage", &r);
    within("vitesse de rotation", r.turn_rate_deg_s, 100.0..=220.0);
    let spin = |t: f32| (DVec3::ZERO, ((t - 1.0).max(0.0) * 2.0).min(3.1));
    let r = drive(&p, 1.0, &spin, &flat, (0.0, 4.0)).report().unwrap();
    sound("demi-tour sur place", &r);
}

/// Marches de 20 cm, giron de 28 cm, à partir de z = -2 ; palier de 3 m, puis descente.
fn stairs(count: i32) -> impl Fn(f64, f64) -> f64 {
    move |_, z| {
        let d = -z - 2.0;
        let long = f64::from(count) * 0.28;
        let up = ((d / 0.28).floor() + 1.0).clamp(0.0, f64::from(count));
        let down = (((d - long - 3.0) / 0.28).floor() + 1.0).clamp(0.0, f64::from(count));
        (up - down) * 0.2
    }
}

/// Marche à 0,9 m/s à plat et 0,31 m/s dans les marches.
fn climbing(g: &dyn Fn(f64, f64) -> f64) -> impl Fn(f32) -> (DVec3, f32) {
    move |t: f32| {
        let (mut z, mut x) = (0.0f64, 0.0);
        while x < t {
            let here = g(0.0, z);
            let slope = (g(0.0, z - 0.3) - here)
                .abs()
                .max((g(0.0, z + 0.1) - here).abs());
            z -= if slope > 0.05 { 0.31 } else { 0.9 } * 0.01;
            x += 0.01;
        }
        (DVec3::new(0.0, g(0.0, z), z), 0.0)
    }
}

#[test]
fn stairs_are_climbed_and_descended_on_the_treads() {
    let p = reference();
    let g = stairs(8);
    let climb = climbing(&g);
    let recorder = drive(&p, 1.0, &climb, &g, (2.0, 22.0));
    let r = recorder.report().unwrap();
    sound("escalier", &r);
    near("force moyenne", r.mean_force_bw.unwrap(), 1.0, 0.03);
    // Réception : le plus fort de la force à chaque pose de pied de la descente.
    let (forces, step) = (recorder.forces(), TICK / FRAMES as f32);
    let start = r.footfalls.iter().map(|f| f.start_s).fold(0.0, f32::max);
    let landings: Vec<f32> = r
        .footfalls
        .iter()
        .filter(|f| f.start_s > 14.0 - 2.0 && f.at[1] < 1.5 && f.at[1] > 0.1)
        .map(|f| {
            let i = (f.start_s / step) as usize;
            forces[i..(i + 24).min(forces.len())]
                .iter()
                .map(|f| f.0)
                .fold(0.0, f32::max)
        })
        .collect();
    assert!(
        landings.len() >= 4,
        "descente jusqu'à {start:.1} s : {landings:?}"
    );
    let mean = landings.iter().sum::<f32>() / landings.len() as f32;
    near(&format!("réception {landings:?}"), mean, 1.57, 0.3);
    within("pic", r.peak_force_bw, 1.0..=2.3);
}

#[test]
fn slopes_and_every_direction_hold_the_feet() {
    let p = reference();
    for deg in [15.0f64, -15.0, 25.0, -25.0] {
        let k = deg.to_radians().tan();
        let g = move |_: f64, z: f64| -z * k;
        let up = move |t: f32| (DVec3::new(0.0, f64::from(t) * k, f64::from(-t)), 0.0);
        let r = drive(&p, 1.0, &up, &g, (3.0, 8.0)).report().unwrap();
        sound(&format!("pente de {deg}°"), &r);
    }
    for (name, way) in [
        ("recul", Vec3::Z),
        ("pas de côté", Vec3::X),
        ("diagonale", Vec3::new(0.7, 0.0, -0.7)),
    ] {
        let f = move |t: f32| ((way * t).as_dvec3(), 0.0);
        let r = drive(&p, 1.0, &f, &flat, (3.0, 8.0)).report().unwrap();
        sound(name, &r);
    }
}
