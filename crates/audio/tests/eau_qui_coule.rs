//! Phase 161 : l'eau qui coule étouffe les sons comme un lac.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::{AudioEmitter, collect_acoustics};
use se_ecs::Transform3d;
use se_physics::{CharacterWater, Physics3d};

#[test]
fn a_sound_under_running_water_is_muffled() {
    let mut world = World::new();
    let mut physics = Physics3d::default();
    // Une rivière qui descend vers +X : 2 m d'eau en x = 0, 1 m en x = 10.
    physics.set_waters(Some(Arc::new(|p: Vec3| {
        (p.z.abs() < 5.0).then_some(CharacterWater {
            surface: 2.0 - 0.1 * p.x,
            velocity: Vec3::X,
            density: 998.0,
        })
    })));
    world.insert_resource(physics);
    let mut emitter = |at: Vec3| {
        world.spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            AudioEmitter::new("audio/moteur.ogg"),
        ));
    };
    let (deep, above, bank) = (
        Vec3::new(10.0, 0.5, 0.0),
        Vec3::new(10.0, 1.5, 0.0),
        Vec3::new(10.0, 0.5, 8.0),
    );
    for at in [deep, above, bank] {
        emitter(at);
    }
    let (acoustics, _) = collect_acoustics(&world);
    assert!(acoustics.under_water(deep));
    assert!(
        !acoustics.under_water(above),
        "au-dessus de la surface d'ici"
    );
    assert!(!acoustics.under_water(bank), "sur la rive");
}
