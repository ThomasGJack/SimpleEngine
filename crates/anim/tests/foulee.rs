//! Foulée (phase 190) : le composant `Stride` conduit comme en jeu (place à 20 Hz, image à
//! 120 Hz), mesuré par l'analyse de la marche et comparé au tableau de la phase.
#![allow(clippy::unwrap_used)]

use std::f32::consts::PI;
use std::sync::Arc;

use glam::{DVec3, Mat4, Quat, Vec3};
use se_anim::gait::{GaitKind, GaitRecorder, GaitReport, Sole, sole_of_glb};
use se_anim::stride::{ModelGait, Stride, StrideState, stride_pose};
use se_anim::{Skeleton, skeleton_from_glb_bytes};

const TICK: f32 = 0.05;
const FRAMES: usize = 6;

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
    Person { skeleton, gait, sole }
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
    let back = if who.gait.walker.forward.z > 0.0 { PI } else { 0.0 };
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

#[test]
fn compare() {
    use se_anim::LocalPose;
    let p = reference();
    let w = &p.gait.walker;
    let line = |name: &str, g: &[Mat4], root: Vec3| {
        let at = |i: usize| g[i].w_axis.truncate() - root;
        let pel = at(w.pelvis);
        let mut s = format!("{name} bassin {:.3} {:.3}", pel.y, pel.z);
        for l in &w.legs {
            let [a, b, c] = l.chain.map(at);
            let knee = (b - a).angle_between(c - b).to_degrees();
            let hip = (-(b - a).z).atan2(-(b - a).y).to_degrees();
            s += &format!(" | h{hip:4.0} k{knee:4.0} chev z{:.2} y{:.3}", -(c.z), c.y);
        }
        println!("{s}");
    };
    for (clip, v) in [("marche", 1.6f32), ("course", 4.0)] {
        let c = &p.skeleton.clips[p.skeleton.clip_index(clip).unwrap()];
        println!("clip {clip}");
        for i in 0..20 {
            let g = LocalPose::sample(&p.skeleton, c, c.duration * i as f32 / 20.0, true)
                .globals(&p.skeleton, Mat4::IDENTITY);
            line(&format!("{i:2}"), &g, Vec3::ZERO);
        }
        let stride = Stride::default();
        let mut s = StrideState::standing(p.gait.clone(), DVec3::ZERO, 0.0, 1.0);
        let at = |t: f32| DVec3::Z * f64::from(-v * t);
        let mut seen = 0;
        println!("foulée {clip}");
        for tick in 1..=110 {
            s.step((at(tick as f32 * TICK), 0.0, 1.0), TICK, &|p| (p.y >= 0.0).then_some(0.0));
            if tick < 80 || seen > 28 { continue; }
            for f in 0..2 {
                seen += 1;
                let t = (tick as f32 - 1.0 + f as f32 * 0.5) * TICK;
                let root = Mat4::from_translation(at(t).as_vec3());
                let pose = stride_pose(&stride, &s, &p.skeleton, (DVec3::ZERO, root), f as f32 * 0.5);
                line(&format!("{:.2}", s.phase().0), &pose.globals(&p.skeleton, root), at(t).as_vec3());
            }
        }
    }
}

/// Marches de la fiche 15 : trois montées, un palier, puis trois descentes.
const STEPS: [(f64, f64); 3] = [(0.276, 0.204), (0.518, 0.395), (0.76, 0.618)];

fn stairs(count: i32) -> impl Fn(f64, f64) -> f64 {
    // Marches de 20 cm, giron de 28 cm, à partir de z = -2 ; palier de 3 m, puis descente.
    move |_, z| {
        let d = -z - 2.0;
        let long = f64::from(count) * 0.28;
        let up = ((d / 0.28).floor() + 1.0).clamp(0.0, f64::from(count));
        let down = (((d - long - 3.0) / 0.28).floor() + 1.0).clamp(0.0, f64::from(count));
        (up - down) * 0.2
    }
}

#[test]
fn scenes() {
    let _ = STEPS;
    let p = reference();
    // Arrêt.
    let stop = |t: f32| {
        let (mut v, mut d, mut x) = (2.64f32, 0.0f32, 0.0f32);
        let start = 3.0;
        if t < start { return (DVec3::Z * f64::from(-v * t), 0.0); }
        while x < t - start && v > 0.0 { v = (v - (1.247 + 0.55 * v) * 0.001).max(0.0); d += v * 0.001; x += 0.001; }
        (DVec3::Z * f64::from(-2.64 * start - d), 0.0)
    };
    show("arrêt", &drive(&p, 1.0, &stop, &flat, (2.0, 6.0)).report().unwrap());
    // Virage de 91° à 200°/s, ralenti à 0,55 m/s.
    let turn = |t: f32| {
        let (mut yaw, mut at, mut v, mut x) = (0.0f32, DVec3::ZERO, 1.0f32, 0.0f32);
        while x < t {
            let on = x > 3.0;
            let left = if on { 91f32.to_radians() - yaw } else { 0.0 };
            let rate = (left * 6.0).min(200f32.to_radians());
            yaw += rate * 0.002;
            let want = if left > 0.5 { 0.55 } else { 1.0 };
            v += (want - v).clamp(-2.0 * 0.002, 2.0 * 0.002);
            at += (Quat::from_rotation_y(yaw) * Vec3::NEG_Z * v * 0.002).as_dvec3();
            x += 0.002;
        }
        (at, yaw)
    };
    show("virage", &drive(&p, 1.0, &turn, &flat, (2.0, 6.0)).report().unwrap());
    // Demi-tour sur place.
    let spin = |t: f32| (DVec3::ZERO, ((t - 1.0).max(0.0) * 2.0).min(3.1));
    show("demi-tour sur place", &drive(&p, 1.0, &spin, &flat, (0.0, 4.0)).report().unwrap());
    // Escalier.
    let g = stairs(8);
    let climb = climbing(&g);
    show("montée", &drive(&p, 1.0, &climb, &g, (2.5, 7.0)).report().unwrap());
    show("escalier", &drive(&p, 1.0, &climb, &g, (2.5, 17.0)).report().unwrap());
    let r = drive(&p, 1.0, &climb, &g, (2.0, 17.0)).report().unwrap();
    for f in &r.footfalls {
        println!("   {} {:.2}-{:.2?} z={:.2} y={:.2} gliss={:.2}", f.foot, f.start_s, f.end_s, f.at[2], f.at[1], f.slip_cm);
    }
    // Pentes.
    for deg in [15.0f64, -15.0, 25.0] {
        let k = deg.to_radians().tan();
        let g = move |_: f64, z: f64| -z * k;
        let up = move |t: f32| (DVec3::new(0.0, f64::from(t) * k, f64::from(-t)), 0.0);
        show(&format!("pente {deg}"), &drive(&p, 1.0, &up, &g, (3.0, 8.0)).report().unwrap());
    }
    // Reculer, de côté, en diagonale.
    for (n, d) in [("recul", Vec3::Z), ("côté", Vec3::X), ("diagonale", Vec3::new(0.7, 0.0, -0.7))] {
        let f = move |t: f32| ((d * t).as_dvec3(), 0.0);
        show(n, &drive(&p, 1.0, &f, &flat, (3.0, 8.0)).report().unwrap());
    }
}

#[test]
fn others() {
    for (n, path, scale) in [
        ("moteur", "../../assets/models/personnage.glb", 1.0),
        ("mixamo", "../../assets/models/mixamo_demo.glb", 1.0),
        ("enfant 1,20", "tests/data/15_mouvements.glb", 0.684),
        ("grand 2,10", "tests/data/15_mouvements.glb", 1.197),
    ] {
        let p = person(path);
        for v in [1.11, 2.75, 5.0] {
            show(&format!("{n} {v}"), &drive(&p, scale, &straight(v), &flat, (3.0, 8.0)).report().unwrap());
        }
    }
}

#[test]
fn zoom() {
    let p = reference();
    let what = std::env::var("ZOOM").unwrap_or_default();
    let d = match what.as_str() { "recul" => Vec3::Z, "vite" => Vec3::NEG_Z * 4.0, "marche" => Vec3::NEG_Z * 1.6, _ => Vec3::X };
    let k = if what == "pente" { 0.268 } else { 0.0 };
    let d = if what == "pente" { Vec3::NEG_Z } else { d };
    let f = move |t: f32| ((d * t).as_dvec3() + DVec3::Y * f64::from(t) * k, 0.0);
    let g = move |_: f64, z: f64| -z * k;
    let r = drive(&p, 1.0, &f, &g, (3.0, 4.6));
    for ((i, (f, c)), h) in r.forces().iter().enumerate().zip(r.heights()) {
        println!("{:.3} {f:.2} {c:?} {h:.3}", 3.0 + i as f32 / 120.0);
    }
}

#[test]
fn zoom_stairs() {
    let p = reference();
    let g = stairs(8);
    let climb = climbing(&g);
    let r = drive(&p, 1.0, &climb, &g, (2.0, 16.0));
    for ((i, (f, c)), h) in r.forces().iter().enumerate().zip(r.heights()) {
        println!("{:.3} {f:.2} {c:?} {h:.3}", 4.0 + i as f32 / 120.0);
    }
}

fn climbing(g: &dyn Fn(f64, f64) -> f64) -> impl Fn(f32) -> (DVec3, f32) {
    move |t: f32| {
        let (mut z, mut x) = (0.0f64, 0.0);
        while x < t {
            let here = g(0.0, z);
            let slope = (g(0.0, z - 0.3) - here).abs().max((g(0.0, z + 0.1) - here).abs());
            z -= if slope > 0.05 { 0.40 } else { 0.9 } * 0.01;
            x += 0.01;
        }
        (DVec3::new(0.0, g(0.0, z), z), 0.0)
    }
}
