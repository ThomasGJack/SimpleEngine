//! Phase 181 : la tension des muscles suit l'effort, debout comme pendant une chute.

#![allow(clippy::unwrap_used, dead_code)]

mod chute;

use chute::{DT, model, play};
use glam::Mat4;
use se_anim::flesh::muscles::{MUSCLES, tensions};
use se_anim::flesh::{Build, FleshBody};
use se_anim::{LocalPose, ReferenceFall, palette};

const MASS: f32 = 80.0;

fn strongest(tension: &[[f32; MUSCLES.len()]; 2]) -> Vec<(f32, &'static str)> {
    let mut all: Vec<_> = (0..MUSCLES.len())
        .map(|i| (tension[0][i].max(tension[1][i]), MUSCLES[i].name))
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all
}

fn mean(tension: &[[f32; MUSCLES.len()]; 2]) -> f32 {
    tension.iter().flatten().sum::<f32>() / (2 * MUSCLES.len()) as f32
}

/// Debout, les muscles tiennent le corps sans effort ; genoux pliés, les cuisses travaillent.
#[test]
fn bent_knees_tighten_the_thighs() {
    let skeleton = model();
    let body = skeleton.body.clone().unwrap();
    let mut flesh = FleshBody::new(&skeleton, Build::default()).unwrap();
    let mut settle = |bend: f32| {
        let mut pose = LocalPose::rest(&skeleton);
        for (i, node) in skeleton.nodes.iter().enumerate() {
            let turn = match node.name.split('.').next().unwrap() {
                "cuisse" => bend,
                "tibia" => -2.0 * bend,
                "pied" => bend,
                _ => continue,
            };
            pose.nodes[i].rotation *= glam::Quat::from_rotation_x(turn.to_radians());
        }
        let mut out = Vec::new();
        palette(
            &skeleton,
            &pose.globals(&skeleton, Mat4::IDENTITY),
            &mut out,
        );
        for _ in 0..60 {
            flesh.pull(Err(0.0), &body, &Mat4::IDENTITY, &out, MASS, 1.0 / 60.0);
        }
        *flesh.tension()
    };
    let standing = settle(0.0);
    println!("debout : {:.2?}", &strongest(&standing)[..6]);
    let squat = settle(45.0);
    println!("genoux pliés : {:.2?}", &strongest(&squat)[..8]);
    assert!(mean(&standing) < 0.08, "{standing:?}");
    let of = |t: &[[f32; MUSCLES.len()]; 2], key| {
        let i = MUSCLES.iter().position(|m| m.key == key).unwrap();
        (t[0][i] + t[1][i]) * 0.5
    };
    let (before, after) = (
        of(&standing, "vastus_lateralis"),
        of(&squat, "vastus_lateralis"),
    );
    assert!(
        after > 0.25 && after > before + 0.2,
        "{before} puis {after}"
    );
}

/// Un corps qui se protège tend ses muscles ; un corps sans tonus reste mou.
#[test]
fn a_faint_leaves_the_muscles_loose() {
    let skeleton = model();
    let peak = |fall: ReferenceFall| {
        let run = play(&fall.scene(), &skeleton);
        let of = |t: &Vec<_>| tensions(t, MASS / 75.0);
        let means: Vec<f32> = run.torques.iter().map(|t| mean(&of(t))).collect();
        let k = (0..means.len())
            .max_by(|a, b| means[*a].total_cmp(&means[*b]))
            .unwrap();
        println!(
            "{} : tension moyenne au plus {:.3} à {:.2} s, {:.3} à la fin ; {:.2?}",
            fall.label(),
            means[k],
            k as f32 * DT - 0.1,
            means.last().unwrap(),
            &strongest(&of(&run.torques[k]))[..6],
        );
        // Le départ est au tick 2.
        (means[2 + (0.7 / DT) as usize], *means.last().unwrap())
    };
    let (push, _) = peak(ReferenceFall::Push);
    let (faint, end) = peak(ReferenceFall::Faint);
    peak(ReferenceFall::JumpRoll);
    assert!(push > 2.0 * faint, "{push} contre {faint}");
    assert!(end < 0.03, "{end}");
}
