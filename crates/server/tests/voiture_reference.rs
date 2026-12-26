//! Les huit scènes de `demos/voiture-reference` (phase 182) : la berline du catalogue, conduite
//! comme au clavier dans une vraie scène, tient les valeurs de la vidéo.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_net::ServerConfig;
use se_script::{LogLevel, ScriptHost};
use se_vehicle::{BlackBox, VehicleParams, VehicleState, VehicleType, Wheels, real::WheelReading};
use server::GameServer;

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/voiture-reference/assets")
}

/// L'état et les quatre roues à la fin d'un tick.
type Moment = (VehicleState, [WheelReading; 4]);

struct Trial {
    server: GameServer,
    car: Entity,
}

impl Trial {
    fn new(scene: &str) -> Self {
        let config = ServerConfig {
            port: 0,
            scene: Some(assets().join(format!("scenes/{scene}.sescene"))),
            ..ServerConfig::default()
        };
        let mut server = GameServer::new(&config).unwrap();
        let world = &mut server.engine.world;
        if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
            host.set_budget(std::time::Duration::from_secs(10));
        }
        let mut cars = world.query_filtered::<Entity, With<VehicleState>>();
        let car = cars.single(world).unwrap();
        Self { server, car }
    }

    /// Joue `seconds` secondes et rend, à chaque tick, l'état et les roues.
    fn play(&mut self, seconds: f32) -> Vec<Moment> {
        let mut out = Vec::new();
        for _ in 0..(seconds * 20.0) as usize {
            self.server.tick();
            let read = Wheels::read(&self.server.engine.world, self.car).unwrap();
            out.push((read.state, read.wheels));
        }
        let host = self
            .server
            .engine
            .world
            .get_non_send::<ScriptHost>()
            .unwrap();
        let errors: Vec<String> = host
            .logs
            .entries()
            .filter(|l| l.level == LogLevel::Error)
            .map(ToString::to_string)
            .collect();
        assert!(errors.is_empty(), "{}", errors.join("\n"));
        out
    }
}

#[track_caller]
fn near(what: &str, measured: f32, expected: f32, tolerance: f32) {
    assert!(
        (measured - expected).abs() <= tolerance,
        "{what} : {measured} au lieu de {expected} (± {tolerance})"
    );
}

#[test]
fn the_demo_car_is_the_one_of_the_catalogue() {
    let text = std::fs::read_to_string(assets().join("berline.json")).unwrap();
    let demo = VehicleParams::RealCar(serde_json::from_str(&text).unwrap());
    let sold = VehicleType::preset("propulsion").unwrap().params;
    assert_eq!(demo, sold, "relancer demos/voiture-reference/scenes.py");
}

#[test]
fn full_throttle_reaches_100_as_in_the_video() {
    let run = Trial::new("acceleration").play(11.0);
    for (i, expected) in [3300.0, 3300.0, 2850.0, 2850.0].into_iter().enumerate() {
        near(
            "charge à l'arrêt",
            run[15].1[i].load,
            expected,
            0.03 * expected,
        );
        near(
            "débattement à l'arrêt (mm)",
            run[15].1[i].travel * 1000.0,
            0.0,
            1.0,
        );
    }
    // Instant exact, entre deux ticks.
    let kmh = |k: usize| run[k].0.speed * 3.6;
    let reach = |wanted: f32| {
        let k = (1..run.len()).find(|k| kmh(*k) >= wanted).unwrap();
        (k as f32 - (kmh(k) - wanted) / (kmh(k) - kmh(k - 1))) * 0.05
    };
    near("0 à 100", reach(100.0) - reach(0.26), 8.0, 0.3);
}

#[test]
fn braking_dives_and_eases_the_rear() {
    let run = Trial::new("freinage").play(2.4);
    let (state, wheels) = &run[40];
    near("plongée", -state.pitch.to_degrees(), 2.7, 0.4);
    near("charge avant", wheels[0].load, 4300.0, 645.0);
    near("charge arrière", wheels[2].load, 1800.0, 270.0);
}

#[test]
fn the_front_wheels_turn_around_one_point() {
    let mut trial = Trial::new("braquage");
    let run = trial.play(12.0);
    let (_, wheels) = run.last().unwrap();
    near("roue intérieure", wheels[0].steer.to_degrees(), 34.4, 0.5);
    near("roue extérieure", wheels[1].steer.to_degrees(), 26.2, 0.5);
    let read = Wheels::read(&trial.server.engine.world, trial.car).unwrap();
    let [a, b] = read.turn_centers().unwrap();
    assert!(a.distance(b) < 0.1, "{a} et {b}");
    let around = (a + b) * 0.5;
    let rear = read.contact(2).lerp(read.contact(3), 0.5);
    near(
        "rayon",
        around.distance(glam::Vec2::new(rear.x, rear.z)),
        4.5,
        0.1,
    );
}

#[test]
fn a_left_turn_loads_the_right_wheels() {
    let run = Trial::new("virages").play(3.2);
    let settled = &run[46..62];
    let mean =
        |f: &dyn Fn(&Moment) -> f32| settled.iter().map(f).sum::<f32>() / settled.len() as f32;
    near("roulis", mean(&|m| m.0.roll.to_degrees().abs()), 4.3, 0.5);
    for (i, expected) in [2000.0, 4600.0, 1700.0, 3950.0].into_iter().enumerate() {
        near("charge", mean(&|m| m.1[i].load), expected, 0.15 * expected);
    }
    near(
        "dérive",
        mean(&|m| m.1[0].slip_angle.abs().to_degrees()),
        5.4,
        1.0,
    );
}

#[test]
fn speed_bumps_lift_the_rear_wheels() {
    let run = Trial::new("dos_dane").play(9.0);
    let split = run.iter().position(|(s, _)| s.position.z < -20.0).unwrap();
    let (both, one) = run.split_at(split);
    // À vingt mesures par seconde, le sommet du choc passe entre deux ; le décollage se voit.
    let least = |part: &[(VehicleState, [WheelReading; 4])], i: usize| {
        part.iter().map(|m| m.1[i].load).fold(f32::MAX, f32::min)
    };
    assert!(least(&both[20..], 2) < 200.0, "{}", least(&both[20..], 2));
    let squash = |i: usize| one.iter().map(|m| m.1[i].travel).fold(0.0, f32::max);
    assert!(
        squash(1) > 0.02 && squash(1) > 2.0 * squash(0),
        "{} {}",
        squash(1),
        squash(0)
    );
}

/// Les trois chocs normalisés, joués par la démo (phase 187) : la boîte noire de la berline
/// tient les valeurs de vraies voitures, et l'essai recommence avec une voiture neuve.
#[test]
fn the_three_crashes_match_real_cars() {
    for (scene, peak, at_ms, kmh) in [
        ("mur", 28.0..48.0, 40.0..62.0, 47.0..53.0),
        ("poteau", 14.0..26.0, 60.0..110.0, 38.0..42.0),
        ("poteau_lateral", 13.1..21.9, 25.5..42.5, 29.0..34.0),
    ] {
        let mut trial = Trial::new(scene);
        trial.play(1.6);
        let read = trial.server.engine.world.get::<BlackBox>(trial.car);
        let shock = read
            .unwrap_or_else(|| panic!("{scene} : pas de choc"))
            .shocks[0]
            .clone();
        println!(
            "{scene} : {} km/h, {} g à {} ms, {} cm",
            shock.speed_kmh, shock.peak_g, shock.peak_ms, shock.depth_cm[1]
        );
        assert!(peak.contains(&shock.peak_g), "{scene} : {shock:?}");
        assert!(at_ms.contains(&shock.peak_ms), "{scene} : {shock:?}");
        assert!(kmh.contains(&shock.speed_kmh), "{scene} : {shock:?}");
        // Fin de l'essai, réparation, second choc : le même.
        trial.play(3.4);
        let read = trial.server.engine.world.get::<BlackBox>(trial.car);
        let again = &read
            .unwrap_or_else(|| panic!("{scene} : pas de second choc"))
            .shocks;
        assert!((again[0].peak_g - shock.peak_g).abs() < 2.0, "{scene}");
        assert!(again[0].tick > shock.tick, "{scene}");
    }
}
