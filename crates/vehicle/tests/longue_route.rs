//! Tous les véhicules conduits par des bots pendant des heures de jeu : aucune valeur
//! impossible, personne ne sort du monde ni ne s'arrête pour toujours.
//!
//! `SE_ROUTE_TICKS=72000` conduit une heure ; `SE_ROUTE_BAVARD=1` affiche les mesures,
//! `SE_ROUTE_ETAT=<nom>` l'état complet d'un véhicule.

#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Environment, Transform3d};
use se_vehicle::ground::{Lake, SimpleGround};
use se_vehicle::workshop::{EXAMPLES, example};
use se_vehicle::{
    GroundResource, RailTrack, VehicleAi, VehicleKind, VehicleParams, VehicleState, VehicleType,
};

/// Ceux qui demandent de l'eau, puis ceux qui demandent des rails : essayés à part.
const BOATS: [&str; 5] = ["bateau", "voilier", "sous-marin", "cargo", "petrolier"];
const TRAINS: [&str; 2] = ["train", "train-marchandises"];
/// Sans moteur ni altitude, ceux-là restent posés.
const STILL: [&str; 2] = ["planeur", "parachute"];

fn built(name: &str) -> VehicleType {
    let family = EXAMPLES.iter().find(|e| e.name == name).unwrap().family;
    VehicleType {
        cabin: Default::default(),
        name: name.to_owned(),
        params: VehicleParams::Built(std::sync::Arc::new(
            example(name).unwrap().assemble().unwrap(),
        )),
        ..VehicleType::builtin(family)
    }
}

/// Chacun chez soi, loin des autres.
fn home(i: usize) -> Vec2 {
    Vec2::new((i % 8) as f32, (i / 8) as f32) * 3000.0
}

#[test]
fn every_vehicle_drives_for_hours() {
    let mut types: Vec<VehicleType> = [
        VehicleKind::Car,
        VehicleKind::Moto,
        VehicleKind::Plane,
        VehicleKind::Horse,
    ]
    .map(VehicleType::builtin)
    .into();
    types.extend(se_vehicle::PRESETS.map(|(name, _)| VehicleType::preset(name).unwrap()));
    let elsewhere = [&BOATS[..], &TRAINS, &STILL].concat();
    let moving = EXAMPLES.iter().filter(|e| !elsewhere.contains(&e.name));
    types.extend(moving.map(|e| built(e.name)));
    drive(&types, SimpleGround::flat(), |_| ());
}

/// Bateaux et sous-marin sur un lac, le voilier avec 7 m/s de vent.
#[test]
fn every_boat_sails_for_hours() {
    let types = BOATS.map(built);
    let lakes = (0..types.len()).fold(SimpleGround::flat(), |ground, i| {
        let (at, half) = (home(i), Vec2::splat(1400.0));
        ground.with_lake(Lake {
            min: at - half,
            max: at + half,
            level: 0.0,
            depth: 40.0,
        })
    });
    drive(&types, lakes, |world| {
        world.spawn(Environment {
            wind: [7.0, 0.0],
            ..Environment::default()
        });
    });
}

/// Trains sur une voie en boucle de 300 m de rayon.
#[test]
fn every_train_runs_for_hours() {
    let types = TRAINS.map(built);
    drive(&types, SimpleGround::flat(), |world| {
        for i in 0..TRAINS.len() {
            // La boucle passe par la place de départ du train, dans son axe.
            let centre = home(i) + Vec2::X * 300.0;
            let points = (0..72)
                .map(|k| {
                    let (sin, cos) = (k as f32 * std::f32::consts::TAU / 72.0).sin_cos();
                    Vec3::new(centre.x - 300.0 * cos, 0.2, centre.y + 300.0 * sin)
                })
                .collect();
            world.spawn(RailTrack::new(points, true, 1.435).unwrap());
        }
    });
}

/// Conduit `types` par des bots, chacun chez soi : tous bougent, tout le temps.
fn drive(types: &[VehicleType], ground: SimpleGround, prepare: impl FnOnce(&mut World)) {
    let ticks: usize = std::env::var("SE_ROUTE_TICKS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(6_000);
    let talk = std::env::var_os("SE_ROUTE_BAVARD").is_some();
    let mut engine = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut engine).unwrap();
    engine
        .world
        .insert_resource(GroundResource::new(ground.clone()));
    prepare(&mut engine.world);
    let all: Vec<(String, Entity)> = types
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let home = home(i);
            let state = se_vehicle::physics::initial_state(&t.params, &ground, home, None, 0.0);
            let area = Vec2::splat(400.0);
            let e = engine
                .world
                .spawn((
                    t.component(),
                    state,
                    state.transform(&Transform3d::IDENTITY),
                    VehicleAi::new(i as u64 + 1, home - area, home + area),
                ))
                .id();
            (t.name.clone(), e)
        })
        .collect();
    let parts = 10;
    let mut problems = Vec::new();
    for part in 0..parts {
        let mut seen: Vec<(Vec3, Vec3)> = vec![(Vec3::MAX, Vec3::MIN); all.len()];
        let begin = std::time::Instant::now();
        for tick in 0..ticks / parts {
            se_wind::refresh_field(&mut engine.world);
            engine.tick();
            if tick % 20 == 0 {
                for ((_, e), (low, high)) in all.iter().zip(&mut seen) {
                    let p = engine.world.get::<VehicleState>(*e).unwrap().position;
                    *low = low.min(p);
                    *high = high.max(p);
                }
            }
        }
        let faults = engine.take_new_faults();
        assert!(faults.is_empty(), "{faults:?}");
        if talk {
            println!("== {part} {:?}", begin.elapsed());
        }
        for (i, ((name, e), (low, high))) in all.iter().zip(&seen).enumerate() {
            let s = engine.world.get::<VehicleState>(*e).unwrap();
            let text = serde_json::to_string(s).unwrap();
            let moved = (*high - *low).length();
            if talk {
                println!(
                    "{name} : {moved:.0} m, {:?}, {:.1} m/s",
                    s.position, s.speed
                );
                if std::env::var("SE_ROUTE_ETAT").is_ok_and(|n| n == *name) {
                    println!("{text}");
                }
            }
            if text.contains("null") {
                problems.push(format!("{name} (partie {part}) : {text}"));
            }
            // Un pétrolier de 300 000 tonnes met plusieurs minutes à prendre son erre.
            let heavy = types[i].params.mass() > 1.0e6;
            if moved < if heavy { 0.5 } else { 5.0 } {
                problems.push(format!("{name} (partie {part}) : immobile"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
