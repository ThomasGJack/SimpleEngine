//! Foulée (phase 190) : le composant `Stride` conduit comme en jeu (place à 20 Hz, image à
//! 120 Hz), mesuré par l'analyse de la marche et comparé au tableau de la phase (fiche
//! `docs/references-calculees/docs/15_marche.md`).
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{DVec3, Quat, Vec3};
use se_anim::anatomy::BodyPart;
use se_anim::gait::{GaitKind, GaitReport, MOST_SLIP, Subject, Trial, Walker, sole_of_glb};
use se_anim::joints::read_joints;
use se_anim::skeleton_from_glb_bytes;
use se_anim::stride::ModelGait;

fn person(path: &str, scale: f32) -> Subject {
    let bytes = std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let skeleton = Arc::new(skeleton_from_glb_bytes(&bytes).unwrap());
    let sole = sole_of_glb(&bytes, &skeleton).ok().flatten();
    let gait = Arc::new(ModelGait::build(path, &skeleton, sole).unwrap());
    Subject {
        skeleton,
        gait,
        sole,
        scale,
    }
}

fn reference() -> Subject {
    person("tests/data/15_mouvements.glb", 1.0)
}

/// Tout le monde : personnage du moteur, modèle Mixamo, un enfant et un géant.
fn everyone() -> [(&'static str, Subject); 4] {
    [
        ("moteur", person("../../assets/models/personnage.glb", 1.0)),
        ("mixamo", person("../../assets/models/mixamo_demo.glb", 1.0)),
        ("1,20 m", person("tests/data/15_mouvements.glb", 0.684)),
        ("2,10 m", person("tests/data/15_mouvements.glb", 1.197)),
    ]
}

fn drive(
    who: &Subject,
    path: &dyn Fn(f32) -> (DVec3, f32),
    ground: &dyn Fn(f64, f64) -> f64,
    span: (f32, f32),
) -> GaitReport {
    who.drive(path, ground, span, &mut |_, _, _| {})
        .unwrap()
        .report()
        .unwrap()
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
        0.0..=MOST_SLIP,
    );
    within(&format!("{what}, enfoncement (cm)"), r.sunk_cm, 0.0..=1.2);
}

/// Tous les essais du tableau de la phase, avec leurs tolérances.
#[test]
fn the_reference_person_passes_every_trial() {
    let who = reference();
    for trial in Trial::ALL {
        let r = who.run(trial, &mut |_, _, _| {}).unwrap();
        let bad: Vec<_> = r.checks.iter().filter(|c| !c.ok).collect();
        assert!(bad.is_empty(), "{} : {bad:#?}", trial.label());
        sound(trial.label(), &r.report);
        assert_eq!(
            r.report.kind == GaitKind::Running,
            matches!(trial, Trial::Run | Trial::Stop),
            "{}",
            trial.label()
        );
    }
}

#[test]
fn a_run_stops_in_several_steps() {
    let r = reference().run(Trial::Stop, &mut |_, _, _| {}).unwrap();
    let braking = r.report.footfalls.iter().filter(|f| f.start_s > 1.0);
    let braking = braking.count();
    assert!(braking >= 3, "l'arrêt prend plusieurs pas : {braking}");
}

#[test]
fn every_size_and_skeleton_walks_and_runs() {
    let mut strides = Vec::new();
    for (name, who) in everyone() {
        for speed in [0.6, 1.11, 2.75, 5.0] {
            let what = format!("{name} à {speed} m/s");
            let r = drive(&who, &straight(speed), &flat, (3.0, 9.0));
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
        for trial in [Trial::Stop, Trial::Corner, Trial::Stairs] {
            let r = who.run(trial, &mut |_, _, _| {}).unwrap();
            sound(&format!("{name}, {}", trial.label()), &r.report);
        }
    }
    assert!(
        strides[2] + 0.2 < strides[3],
        "la foulée suit la taille : {strides:?}"
    );
}

#[test]
fn slopes_and_every_direction_hold_the_feet() {
    let who = reference();
    for deg in [15.0f64, -15.0, 25.0, -25.0] {
        let k = deg.to_radians().tan();
        let slope = move |_: f64, z: f64| -z * k;
        let up = move |t: f32| (DVec3::new(0.0, f64::from(t) * k, f64::from(-t)), 0.0);
        let r = drive(&who, &up, &slope, (3.0, 8.0));
        sound(&format!("pente de {deg}°"), &r);
    }
    for (name, way) in [
        ("recul", Vec3::Z),
        ("pas de côté", Vec3::X),
        ("diagonale", Vec3::new(0.7, 0.0, -0.7)),
    ] {
        let path = move |t: f32| ((way * t).as_dvec3(), 0.0);
        sound(name, &drive(&who, &path, &flat, (3.0, 8.0)));
    }
    let spin = |t: f32| (DVec3::ZERO, ((t - 1.0).max(0.0) * 2.0).min(3.1));
    sound(
        "demi-tour sur place",
        &drive(&who, &spin, &flat, (0.0, 4.0)),
    );
}

/// Le joueur ne choisit pas sur quel pied il s'arrête, tourne ou aborde un escalier : chaque
/// essai tient à douze moments du pas, pour tout le monde, sans qu'une jambe se plie ou se
/// croise comme aucune jambe.
#[test]
fn trials_hold_at_any_moment_of_the_step() {
    let one = |name: &str, who: &Subject, trial: Trial, moment: u8| {
        let what = format!("{name}, {}, moment {moment}", trial.label());
        let mut worst = (0.0f32, String::new());
        let r = who
            .run_from(trial, f32::from(moment) * 0.1, &mut |t, pose, _| {
                for joint in read_joints(&who.skeleton, pose) {
                    let leg = matches!(
                        joint.part,
                        BodyPart::Thigh | BodyPart::Shank | BodyPart::Foot
                    );
                    if leg && joint.excess() > worst.0 {
                        worst = (joint.excess(), format!("{t:.2} s, {joint:?}"));
                    }
                }
            })
            .unwrap();
        let bad: Vec<_> = r.checks.iter().filter(|c| !c.ok).collect();
        assert!(bad.is_empty(), "{what} : {bad:#?}");
        sound(&what, &r.report);
        // Un appui peut dépasser un instant l'amplitude moyenne publiée, pas davantage.
        assert!(
            worst.0 < 30.0,
            "{what} : {:.0}° de trop, {}",
            worst.0,
            worst.1
        );
    };
    std::thread::scope(|scope| {
        for (name, who) in everyone().into_iter().chain([("référence", reference())]) {
            let one = &one;
            scope.spawn(move || {
                for trial in [Trial::Stop, Trial::Corner, Trial::Stairs] {
                    for moment in 0..12 {
                        one(name, &who, trial, moment);
                    }
                }
            });
        }
    });
}

/// Mode nerveux : l'entité change de cap d'un coup, en marchant ou en courant. Le corps suit d'un
/// bloc et la foulée continue, sans jambes croisées.
#[test]
fn a_sudden_turn_does_not_tangle_the_legs() {
    let mut tangled = 0.0f32;
    let mut turns = 0.0f32;
    for (_, who) in everyone() {
        for (degrees, speed) in [(90f32, 1.5f32), (90.0, 4.0), (178.0, 1.5), (178.0, 4.0)] {
            let turn = degrees.to_radians();
            let way = Quat::from_rotation_y(turn) * Vec3::NEG_Z;
            for moment in 0..8u8 {
                let when = 3.0 + f32::from(moment) * 0.1;
                let path = move |t: f32| {
                    let at = Vec3::NEG_Z * t.min(when) + way * (t - when).max(0.0);
                    ((at * speed).as_dvec3(), if t > when { turn } else { 0.0 })
                };
                who.drive(&path, &flat, (when, when + 1.5), &mut |_, pose, _| {
                    let bad = read_joints(&who.skeleton, pose)
                        .iter()
                        .any(|j| j.part == BodyPart::Thigh && j.excess() > 20.0);
                    tangled += f32::from(u8::from(bad)) / 120.0;
                })
                .unwrap();
                turns += 1.0;
            }
        }
    }
    let mean = tangled / turns;
    assert!(mean < 0.05, "jambes croisées {mean:.3} s par demi-tour");
}

/// Mode nerveux, touche pressée à l'arrêt : le corps se tourne en un tick vers sa course. Ses
/// appuis se lèvent pour suivre, au lieu de pivoter au ras du sol, quel que soit l'instant.
#[test]
fn a_sudden_turn_from_rest_does_not_drag_the_feet() {
    for (name, who) in everyone() {
        for angle in [-90.0_f32, 60.0, 90.0, 180.0] {
            for speed in [0.0, 1.4, 3.0] {
                for at in 0..5 {
                    let start = 1.0 + at as f32 * 0.01;
                    let path = |t: f32| {
                        if t <= start {
                            return (DVec3::ZERO, 0.0);
                        }
                        let yaw = angle.to_radians();
                        let way = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
                        ((way * speed * (t - start)).as_dvec3(), yaw)
                    };
                    let r = drive(&who, &path, &flat, (0.0, 3.0));
                    let what = format!("{name}, {angle}° à {speed} m/s, départ {start} s");
                    sound(&what, &r);
                }
            }
        }
    }
}

/// Modèle abîmé, le genou sur la cheville : pas de foulée, et surtout pas de plantage.
#[test]
fn a_crushed_shin_gives_no_stride() {
    let path = format!(
        "{}/../../assets/models/personnage.glb",
        env!("CARGO_MANIFEST_DIR")
    );
    let skeleton = skeleton_from_glb_bytes(&std::fs::read(path).unwrap()).unwrap();
    let ankle = Walker::of(&skeleton, None).unwrap().legs[0].chain[2];
    for length in [0.0, 1e-6, f32::NAN] {
        let mut crushed = skeleton.clone();
        crushed.nodes[ankle].translation *= length;
        assert!(Walker::of(&crushed, None).is_none(), "tibia × {length}");
    }
}
