//! Validation phase 15 : 500 objets physiques à 20 Hz, état identique entre deux exécutions.

#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use se_core::scene_to_string;
use se_ecs::Transform;
use se_physics::{Physics, RigidBody};

const OBJECTS: usize = 500;
const TICKS: u64 = 400; // 20 secondes de jeu à 20 Hz

fn run_once() -> (String, Duration) {
    let mut engine = common::engine();
    common::spawn_bin(&mut engine, OBJECTS, 42);
    let start = Instant::now();
    engine.run_ticks(TICKS);
    let elapsed = start.elapsed();
    let physics = engine.world.resource::<Physics>();
    assert_eq!(physics.body_count(), OBJECTS + 3);
    assert!(physics.warnings().is_empty(), "{:?}", physics.warnings());
    (
        scene_to_string(&mut engine.world, &engine.registry).unwrap(),
        elapsed,
    )
}

#[test]
fn five_hundred_bodies_are_deterministic_at_20_hz() {
    let (first, t1) = run_once();
    let (second, t2) = run_once();
    assert!(first == second, "deux exécutions identiques ont divergé");

    // Les objets sont tombés et restent dans le bac.
    let mut engine = common::engine();
    se_core::load_scene_str(&mut engine.world, &engine.registry, &first, "résultat").unwrap();
    let mut query = engine.world.query::<(&Transform, &RigidBody)>();
    let mut dynamic = 0;
    for (t, body) in query.iter(&engine.world) {
        if body.kind != se_physics::BodyKind::Dynamic {
            continue;
        }
        dynamic += 1;
        assert!(t.translation.y > -0.5, "objet passé sous le sol : {t:?}");
        assert!(t.translation.x.abs() < 20.5, "objet sorti du bac : {t:?}");
        assert!(t.translation.y < 30.0, "objet resté en l'air : {t:?}");
    }
    assert_eq!(dynamic, OBJECTS);

    let per_tick = (t1 + t2) / (2 * TICKS as u32);
    eprintln!("{OBJECTS} objets : {per_tick:?} par tick (budget à 20 Hz : 50 ms)");
    // Le budget n'est vérifié qu'en release (le debug de rapier est ~20× plus lent).
    if !cfg!(debug_assertions) {
        assert!(
            per_tick < Duration::from_millis(50),
            "{per_tick:?} par tick"
        );
    }
}
