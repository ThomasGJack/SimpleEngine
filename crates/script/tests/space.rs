//! Phase 170 : la navette de science-fiction se pilote au clavier avec le script prêt à l'emploi.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use se_command::{EntityId, entity_by_id};
use se_core::{Engine, PressedKeys};
use se_script::{ScriptHost, register_script_component, run_scripts};
use se_space::SpaceFlight;
use serde_json::json;

fn hold(engine: &mut Engine, keys: &[&str], ticks: usize) {
    let mut pressed = PressedKeys::default();
    pressed.0.extend(keys.iter().map(|k| (*k).to_owned()));
    engine.world.insert_resource(pressed);
    for _ in 0..ticks {
        engine.tick();
    }
}

fn flight(engine: &mut Engine, ship: EntityId) -> SpaceFlight {
    let entity = entity_by_id(&mut engine.world, ship).unwrap();
    engine.world.get::<SpaceFlight>(entity).unwrap().clone()
}

fn height(engine: &mut Engine, ship: EntityId) -> f64 {
    let entity = entity_by_id(&mut engine.world, ship).unwrap();
    let place = engine.world.get::<se_ecs::Transform3d>(entity).unwrap();
    place.position().y
}

/// Points le plus bas et le plus haut de l'orbite (m d'altitude).
fn heights(flight: &SpaceFlight) -> (f64, f64) {
    let earth = se_space::earth();
    let orbit = se_space::Orbit::of(earth.mu(), &flight.state.motion, 0.0);
    let high = orbit.highest().unwrap_or(f64::INFINITY);
    (orbit.lowest() - earth.radius, high - earth.radius)
}

#[test]
fn a_beginner_flies_the_shuttle_with_the_keyboard() {
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scripts");
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_space::install_space(&mut engine).unwrap();
    se_script::install_matter(&mut engine.world, scripts.parent().unwrap()).unwrap();
    let host = ScriptHost::new(&scripts, engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);

    let asked = serde_json::from_value(json!({ "kind": "shuttle" })).unwrap();
    let plan = se_space::authoring::ship_command(&mut engine.world, asked).unwrap();
    (plan.command)
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
    let ship = plan.id;
    let entity = entity_by_id(&mut engine.world, ship).unwrap();
    (engine.world.entity_mut(entity)).insert(se_script::Script::new("piloter_vaisseau.luau"));

    hold(&mut engine, &[], 20);
    let ground = height(&mut engine, ship);
    hold(&mut engine, &["space"], 100);
    let up = height(&mut engine, ship);
    calm(&mut engine);
    assert!(up > ground + 300.0, "montée de {} m", up - ground);

    // Touches lâchées : la navette s'arrête et reste en l'air.
    hold(&mut engine, &[], 240);
    let still = height(&mut engine, ship);
    hold(&mut engine, &[], 40);
    let drift = height(&mut engine, ship) - still;
    assert!(drift.abs() < 0.01, "dérive de {drift} m en 2 s");

    // Nez baissé, puis en avant : elle part sur le côté.
    let level = flight(&mut engine, ship).state.attitude;
    hold(&mut engine, &["w"], 30);
    let tilted = flight(&mut engine, ship).state.attitude;
    let tilt = level.angle_between(tilted).to_degrees();
    assert!((5.0..120.0).contains(&tilt), "penchée de {tilt}°");

    // Une touche confie le retour à l'ordinateur de bord, qui garde la main ensuite.
    hold(&mut engine, &["g"], 2);
    hold(&mut engine, &[], 20 * 120);
    let end = flight(&mut engine, ship).state;
    assert!(end.landed && end.destroyed.is_none(), "{end:?}");

    // Une autre touche l'envoie en orbite.
    let faster = serde_json::from_value(json!({ "warp": 50 })).unwrap();
    let plan = se_space::authoring::system_command(&mut engine.world, faster).unwrap();
    (plan.command)
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
    hold(&mut engine, &["o"], 2);
    for _ in 0..150 {
        hold(&mut engine, &[], 20);
        if flight(&mut engine, ship).pilot.is_idle() {
            break;
        }
    }
    let there = flight(&mut engine, ship);
    assert!(there.pilot.is_idle(), "{:?}", there.pilot);
    assert!(there.pilot.trouble.is_none(), "{:?}", there.pilot);
    let (low, _) = heights(&there);
    hold(&mut engine, &[], 20 * 12);
    let (later, high) = heights(&flight(&mut engine, ship));
    assert!(
        (later - low).abs() < 1_000.0 && (high - later).abs() < 20_000.0,
        "{low} {later} {high}"
    );

    calm(&mut engine);
}

fn calm(engine: &mut Engine) {
    let host = engine.world.get_non_send_mut::<ScriptHost>().unwrap();
    let errors: Vec<_> = (host.logs.entries())
        .filter(|l| l.level != se_script::LogLevel::Info)
        .map(|l| l.message.clone())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}
