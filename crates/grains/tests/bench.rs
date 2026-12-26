//! Phase 188 : banc de sol, sans GPU. Réglages refusés, lecture en boucle, mesures d'un essai.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use se_ecs::world::World;
use se_ecs::{SoilBench, SoilKind, SoilTrial};
use se_grains::bench::{Asked, BenchRequest, SoilTest, bench_command, shown_time, trail, wait};
use serde_json::json;

#[test]
fn impossible_settings_are_explained() {
    let test = |trial, load, slope| SoilTest::new(trial, SoilKind::Sand, load, slope);
    let heavy = test(SoilTrial::Step, Some(5000.0), None).unwrap_err();
    assert!(heavy.contains("20 à 250 kg"), "{heavy}");
    assert!(test(SoilTrial::Wheel, Some(f32::NAN), None).is_err());
    assert!(test(SoilTrial::Slope, None, Some(80.0)).is_err());
    // Ce qui ne sert pas à l'essai ne fait pas un autre calcul.
    let plain = test(SoilTrial::Cylinder, None, None).unwrap();
    assert_eq!(
        plain,
        test(SoilTrial::Cylinder, Some(5000.0), Some(80.0)).unwrap()
    );
}

#[test]
fn benches_of_the_same_length_start_together() {
    let bench = SoilBench::new(SoilTrial::Cylinder, SoilKind::Sand);
    let snow = SoilBench::new(SoilTrial::Cylinder, SoilKind::Snow);
    let at = |b: &SoilBench, clock| shown_time(b, &SoilTest::of(b).unwrap(), clock);
    // 0,9 s à demi-vitesse, puis une seconde d'arrêt.
    for clock in [0.0, 0.4, 1.7, 2.5, 2.9, 1e6] {
        assert_eq!(at(&bench, clock), at(&snow, clock));
    }
    assert!((at(&bench, 0.4) - 0.2).abs() < 1e-4);
    assert_eq!(at(&bench, 2.5), 0.9);
    assert!((at(&bench, 2.9) - 0.05).abs() < 1e-3);
    let still = SoilBench {
        at: Some(0.3),
        ..bench
    };
    assert_eq!(at(&still, 100.0), 0.3);
}

#[test]
fn a_bench_is_placed_then_changed() {
    let mut registry = se_ecs::ComponentRegistry::with_base_components();
    let _ = se_physics::register_physics3d_components(&mut registry);
    let mut world = World::new();
    let ask = |v| serde_json::from_value::<BenchRequest>(v).unwrap();
    let new = ask(json!({ "trial": "step", "soil": "neige", "load": 60, "position": [1, 0, 2] }));
    let (plan, bench) = bench_command(&mut world, &new).unwrap();
    assert_eq!((bench.soil, bench.load), (SoilKind::Snow, Some(60.0)));
    plan.command.apply_forward(&mut world, &registry).unwrap();
    // Changer d'essai oublie la masse du marcheur : elle ne vaut rien pour une roue.
    let change = ask(json!({ "id": plan.id, "trial": "wheel" }));
    let (_, bench) = bench_command(&mut world, &change).unwrap();
    assert_eq!((bench.trial, bench.load), (SoilTrial::Wheel, None));
    let error = bench_command(&mut world, &ask(json!({ "of": plan.id }))).unwrap_err();
    assert!(error.contains("CharacterController"), "{error}");
    let error = bench_command(&mut world, &ask(json!({ "soil": "lave" }))).unwrap_err();
    assert!(error.contains("sand"), "{error}");
}

#[test]
fn a_sand_cylinder_is_recorded_and_measured() {
    let bench = SoilBench::default();
    let Asked::Ready(recording) = wait(SoilTest::of(&bench).unwrap(), Duration::from_secs(300))
    else {
        panic!("essai trop long");
    };
    assert_eq!(recording.frames.len(), 109);
    assert!(recording.measures.iter().all(|m| m.holds() != Some(false)));
    let known = recording.measures.iter().filter(|m| m.expected.is_some());
    assert!(known.count() >= 2);
    // Seul un quart est calculé ; le tas entier se voit, aussi large des quatre côtés.
    let last = recording.frames.last().unwrap();
    let whole = recording.places(last);
    let side = |f: fn(&glam::Vec3) -> f32| whole.iter().map(f).fold(0.0, f32::max);
    let sides = [side(|p| p.x), side(|p| -p.x), side(|p| p.z), side(|p| -p.z)];
    assert!(sides.iter().all(|s| (0.2..0.45).contains(s)), "{sides:?}");
    let report = recording.report();
    assert!(report["verdict"].as_str().unwrap().contains("sable"));
}

/// La descente se lit pendant le calcul : le pied n'attend pas la fin de l'essai pour partir.
#[test]
fn the_path_of_the_foot_is_known_before_the_trial_ends() {
    let test = SoilTest::new(SoilTrial::Step, SoilKind::Mud, Some(70.0), None).unwrap();
    let path = trail(test);
    let mut early = 0.0;
    while !path.whole() {
        let known = path.known();
        if known.is_finite() {
            early = known;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(early > 0.3 && early < test.seconds(), "{early} s");
    let Asked::Ready(recording) = wait(test, Duration::from_secs(5)) else {
        panic!("l'essai fini est gardé");
    };
    assert_eq!(path.shapes(), recording.shapes);
    let middle = &recording.frames[30].solids;
    let poses = path.at(30.0 / 120.0);
    assert_eq!(poses.len(), middle.len());
    assert!(poses[0].0.0.distance(middle[0].0) < 1e-3);
    assert!(poses.iter().all(|p| p.1.0.length() < 3.0), "{poses:?}");
}
