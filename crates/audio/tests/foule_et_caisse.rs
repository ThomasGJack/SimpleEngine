//! Une foule qui bouge ne rend pas muets les objets qui tombent à côté d'elle.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_audio::contact::{WorldSounds, install_world_sounds};
use se_core::Engine;
use se_ecs::{Name, Transform3d};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, CollisionLayer, RigidBody3d};

fn body(kind: BodyKind) -> RigidBody3d {
    RigidBody3d::new(kind)
}

fn collider(shape: ColliderShape3d, layer: CollisionLayer) -> Collider3d {
    Collider3d {
        layer,
        ..Collider3d::new(shape)
    }
}

#[test]
fn a_crate_falling_beside_a_crowd_is_heard() {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
    install_world_sounds(&mut engine).unwrap();
    let block = |half: Vec3| ColliderShape3d::Box { half_extents: half };
    engine.world.spawn((
        Name("Sol".to_owned()),
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        collider(block(Vec3::new(40.0, 0.5, 40.0)), CollisionLayer::default()),
        body(BodyKind::Fixed),
    ));
    // Trente personnes de 80 kg retombent d'un saut pendant que la caisse touche le sol.
    for i in 0..30 {
        let capsule = ColliderShape3d::Capsule {
            half_height: 0.6,
            radius: 0.3,
        };
        engine.world.spawn((
            Transform3d::from_xyz(i as f32 * 1.2 - 18.0, 1.9, 4.0),
            collider(capsule, CollisionLayer::Character),
            body(BodyKind::Dynamic),
        ));
    }
    engine.world.spawn((
        Name("Caisse".to_owned()),
        Transform3d::from_xyz(0.0, 1.15, 0.0),
        collider(block(Vec3::splat(0.15)), CollisionLayer::default()),
        body(BodyKind::Dynamic),
    ));
    let mut heard = 0;
    for _ in 0..20 {
        engine.run_ticks(1);
        heard += engine.world.resource::<WorldSounds>().this_tick().len();
    }
    assert!(heard > 0, "la caisse est tombée sans bruit");
}
