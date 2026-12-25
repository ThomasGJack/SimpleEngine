//! Chocs normalisés d'une voiture du catalogue, comparés à de vrais essais (phase 187).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_command::EntityId;
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_physics::{BodyKind, Collider3d, ColliderShape3d, CollisionLayer, RigidBody3d};
use se_vehicle::damage::tools::{CrashReport, CrashWish, crash_command};
use se_vehicle::damage::trials::{POLE, Trial};
use se_vehicle::{
    BlackBox, RealCarParams, Vehicle, VehicleDamage, VehicleKind, VehicleParams, VehicleState,
};

fn game() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut e).unwrap();
    e
}

/// Voiture du catalogue à `at`, qui va vers `way` (son repère, lacet nul) à `kmh`.
fn car(e: &mut Engine, preset: &str, at: Vec3, way: Vec3, kmh: f32) -> Entity {
    let params = VehicleParams::RealCar(RealCarParams::preset(preset).unwrap());
    let velocity = way * kmh / 3.6;
    let state = VehicleState {
        position: at + Vec3::Y * params.standing_height(),
        velocity,
        speed: -velocity.z,
        ..VehicleState::default()
    };
    e.world
        .spawn((
            EntityId(1),
            Vehicle {
                params,
                ..Vehicle::new(VehicleKind::Car)
            },
            state.transform(&Transform3d::IDENTITY),
            state,
        ))
        .id()
}

fn try_out(preset: &str, trial: Trial) -> CrashReport {
    let mut e = game();
    car(&mut e, preset, Vec3::ZERO, Vec3::NEG_Z, 0.0);
    let wish = CrashWish {
        trial: Some(trial.name().into()),
        ..CrashWish::default()
    };
    crash_command(&mut e.world, EntityId(1), &wish).unwrap().1
}

fn table(report: &CrashReport) -> String {
    let t = report.trial.as_ref().unwrap();
    let rows = t.rows.iter().map(|r| {
        let mark = if r.ok { "  " } else { "✗ " };
        format!(
            "{mark}{:<24}{:>9} {:<5} attendu {} ({} à {})\n",
            r.name, r.value, r.unit, r.expected, r.range[0], r.range[1]
        )
    });
    format!("{}\n{}", t.about, rows.collect::<String>())
}

/// Critère de la phase : la berline du catalogue, sans aucun réglage, passe les essais.
#[test]
fn the_catalogue_saloon_crashes_like_real_cars() {
    let reports = Trial::ALL.map(|t| try_out("berline", t));
    let all: String = reports.iter().map(table).collect();
    println!("{all}");
    for r in &reports {
        let b = r.black_box.as_ref().unwrap();
        println!(
            "{} : {} g à {} ms, durée {} ms, arrêt {} ms, {} cm puis {} cm, {} kJ",
            r.trial.as_ref().unwrap().trial,
            b.peak_g,
            b.peak_ms,
            b.pulse_ms,
            b.stop_ms,
            b.depth_cm[0],
            b.depth_cm[1],
            b.lost_kj
        );
    }
    assert!(
        reports.iter().all(|r| r.trial.as_ref().unwrap().ok),
        "{all}"
    );
}

fn obstacle(e: &mut Engine, at: Vec3, shape: ColliderShape3d) {
    e.world.spawn((
        Transform3d {
            translation: at,
            ..Transform3d::IDENTITY
        },
        Collider3d::new(shape).in_layer(CollisionLayer::Building),
        RigidBody3d::new(BodyKind::Fixed),
    ));
}

/// La même voiture lancée pour de vrai dans une partie, au pas de 50 ms, donne le même choc
/// que l'essai.
#[test]
fn a_car_driven_into_an_obstacle_gives_the_same_shock() {
    for trial in Trial::ALL {
        let tried = try_out("berline", trial).black_box.unwrap();
        let mut e = game();
        let wall = ColliderShape3d::Box {
            half_extents: Vec3::new(5.0, 1.5, 0.5),
        };
        let pole = ColliderShape3d::Cylinder {
            half_height: 1.5,
            radius: 0.5 * POLE,
        };
        let (at, way, shape) = match trial {
            Trial::Wall50 | Trial::Wall56 => (Vec3::new(0.0, 1.5, -5.5), Vec3::NEG_Z, wall),
            Trial::FrontPole => (Vec3::new(0.0, 1.5, -5.0), Vec3::NEG_Z, pole),
            // Sans roues motrices ni frein, une voiture poussée de côté glisse peu sur 10 cm.
            Trial::SidePole => (Vec3::new(-1.2, 1.5, -0.2), Vec3::NEG_X, pole),
        };
        obstacle(&mut e, at, shape);
        let c = car(&mut e, "berline", Vec3::ZERO, way, trial.speed_kmh());
        e.run_ticks(20);
        let found = e.world.get::<BlackBox>(c).expect("une boîte noire").clone();
        let s = found.worst().unwrap();
        println!(
            "{} : {} km/h, {} g à {} ms (essai {} g), {} cm (essai {})",
            trial.name(),
            s.speed_kmh,
            s.peak_g,
            s.peak_ms,
            tried.peak_g,
            s.depth_cm[1],
            tried.depth_cm[1]
        );
        let near = |a: f32, b: f32| (a / b - 1.0).abs() < 0.12;
        assert!(near(s.peak_g, tried.peak_g), "{s:?}");
        assert!(near(s.depth_cm[1], tried.depth_cm[1]), "{s:?}");
        assert!(e.world.get::<VehicleDamage>(c).is_some());
    }
}

/// Réglage par type : la masse et la longueur de l'avant suffisent. Un avant court s'écrase
/// sur moins de longueur et freine plus fort ; personne ne se plie jusqu'à l'habitacle.
#[test]
fn each_kind_of_vehicle_crashes_its_own_way() {
    let shock = |preset| try_out(preset, Trial::Wall50).black_box.unwrap();
    let (saloon, small) = (shock("berline"), shock("citadine"));
    println!("berline {} g, {} cm", saloon.peak_g, saloon.depth_cm[1]);
    for name in [
        "citadine",
        "sportive",
        "tout_terrain",
        "propulsion",
        "camion",
    ] {
        let s = shock(name);
        println!(
            "{name} : {} g à {} ms, {} cm",
            s.peak_g, s.peak_ms, s.depth_cm[1]
        );
        assert!((20.0..75.0).contains(&s.peak_g), "{name} : {}", s.peak_g);
        assert!((15.0..60.0).contains(&s.depth_cm[1]), "{name}");
    }
    assert!(small.peak_g > saloon.peak_g && small.depth_cm[1] < saloon.depth_cm[1]);
}
