//! Une mini IA qui se dirige elle-même avance aussi très loin du centre du monde.

#![allow(clippy::unwrap_used)]

use glam::DVec3;
use se_brain::{BrainMotor, install_brains};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::Transform3d;

#[test]
fn a_slow_creature_moves_a_hundred_kilometres_away() {
    let mut engine = Engine::new(20.0).unwrap();
    install_brains(&mut engine, std::env::temp_dir()).unwrap();
    let start = DVec3::new(98_304.0, 0.0, -98_304.0);
    let creature = engine
        .world
        .spawn((
            EntityId(1),
            BrainMotor {
                velocity: [0.05, 0.03],
                blocked: 0,
            },
            Transform3d::at(start),
        ))
        .id();
    for _ in 0..200 {
        engine.tick();
    }
    let moved = engine
        .world
        .get::<Transform3d>(creature)
        .unwrap()
        .position()
        - start;
    assert!(
        (moved - DVec3::new(0.5, 0.0, 0.3)).length() < 0.001,
        "{moved}"
    );
    assert_eq!(engine.world.get::<BrainMotor>(creature).unwrap().blocked, 0);
}
