//! Tous les véhicules conduits par des bots pendant des heures de jeu : aucune valeur
//! impossible, personne ne sort du monde ni ne s'arrête pour toujours.
//!
//! `SE_ROUTE_TICKS=72000` conduit une heure ; `SE_ROUTE_BAVARD=1` affiche les mesures,
//! `SE_ROUTE_ETAT=<nom>` l'état complet d'un véhicule.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use se_core::Engine;
use se_ecs::Transform3d;
use se_vehicle::workshop::{EXAMPLES, example};
use se_vehicle::{VehicleAi, VehicleKind, VehicleParams, VehicleState, VehicleType};

#[test]
fn every_vehicle_drives_for_hours() {
    let ticks: usize = std::env::var("SE_ROUTE_TICKS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(6_000);
    let talk = std::env::var_os("SE_ROUTE_BAVARD").is_some();
    let mut engine = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut engine).unwrap();
    let mut types: Vec<VehicleType> = [
        VehicleKind::Car,
        VehicleKind::Moto,
        VehicleKind::Plane,
        VehicleKind::Horse,
    ]
    .map(VehicleType::builtin)
    .into();
    types.extend(se_vehicle::PRESETS.map(|(name, _)| VehicleType::preset(name).unwrap()));
    // Sans eau, sans rails ou sans moteur, ceux-là restent posés.
    let still = [
        "bateau",
        "voilier",
        "sous-marin",
        "train",
        "train-marchandises",
        "planeur",
        "parachute",
    ];
    let moving = EXAMPLES.iter().filter(|e| !still.contains(&e.name));
    types.extend(moving.map(|e| VehicleType {
        cabin: Default::default(),
        name: e.name.to_owned(),
        params: VehicleParams::Built(std::sync::Arc::new(
            example(e.name).unwrap().assemble().unwrap(),
        )),
        ..VehicleType::builtin(e.family)
    }));
    let ground = se_vehicle::ground::SimpleGround::flat();
    let all: Vec<(String, Entity)> = types
        .iter()
        .enumerate()
        .map(|(i, t)| {
            // Chacun chez soi, loin des autres.
            let home = Vec2::new((i % 8) as f32, (i / 8) as f32) * 3000.0;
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
        for ((name, e), (low, high)) in all.iter().zip(&seen) {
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
            if moved < 5.0 {
                problems.push(format!("{name} (partie {part}) : immobile"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
