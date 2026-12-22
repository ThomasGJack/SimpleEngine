//! Phase 130 : chocs et frottements relevés pour le son.

#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_core::Engine;
use se_ecs::Transform3d;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, ContactKnocks, Knock, Physics3dConfig, RigidBody3d,
    install_physics3d,
};

fn scene(tilt: f32) -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    install_physics3d(&mut e, Physics3dConfig::default()).unwrap();
    let ground = ColliderShape3d::Box {
        half_extents: Vec3::new(50.0, 0.5, 50.0),
    };
    e.world.spawn((
        Transform3d {
            translation: Vec3::new(0.0, -0.5, 0.0),
            rotation: Vec3::new(0.0, 0.0, tilt),
            ..Transform3d::default()
        },
        Collider3d {
            friction: 0.1,
            ..Collider3d::new(ground)
        },
    ));
    e.world.insert_resource(ContactKnocks::default());
    e
}

fn crate_at(e: &mut Engine, p: Vec3, tilt: f32) -> Entity {
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::splat(0.5),
    };
    e.world
        .spawn((
            Transform3d {
                translation: p,
                rotation: Vec3::new(0.0, 0.0, tilt),
                ..Transform3d::default()
            },
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d {
                density: 100.0,
                friction: 0.1,
                ..Collider3d::new(shape)
            },
        ))
        .id()
}

fn knocks(e: &mut Engine) -> Vec<Knock> {
    e.world.resource_mut::<ContactKnocks>().take()
}

#[test]
fn a_fallen_crate_knocks_once_at_the_right_speed_then_rests() {
    let mut e = scene(0.0);
    let c = crate_at(&mut e, Vec3::new(0.0, 2.5, 0.0), 0.0);
    e.run_ticks(20);
    let heard = knocks(&mut e);
    let hardest = heard.iter().map(|k| k.speed).fold(0.0, f32::max);
    // 2 m de chute : √(2·g·h) = 6,26 m/s.
    assert!((hardest - 6.26).abs() < 0.5, "{heard:?}");
    let first = heard[0];
    assert!(first.between.contains(&c));
    assert!((first.mass - 100.0).abs() < 1.0, "{first:?}");
    assert!(first.position.y.abs() < 0.1, "{first:?}");
    e.run_ticks(20);
    knocks(&mut e);
    e.run_ticks(40);
    assert_eq!(knocks(&mut e), [], "posée, elle se tait");
    assert!(e.world.resource::<ContactKnocks>().rubs().is_empty());
}

#[test]
fn a_heavy_stack_at_rest_is_silent() {
    let mut e = scene(0.0);
    for i in 0..6_u8 {
        crate_at(&mut e, Vec3::new(0.0, 0.5 + f32::from(i), 0.0), 0.0);
    }
    e.run_ticks(20);
    knocks(&mut e);
    e.run_ticks(60);
    assert_eq!(knocks(&mut e), []);
}

#[test]
fn a_crate_that_slides_rubs_and_a_ball_rolls() {
    let mut e = scene(-20.0);
    let up = Vec3::new(20_f32.to_radians().sin(), 20_f32.to_radians().cos(), 0.0);
    let top = Vec3::new(0.0, -0.5, 0.0) + up * 1.02;
    let c = crate_at(&mut e, top, -20.0);
    let ball = e
        .world
        .spawn((
            Transform3d {
                translation: top + Vec3::Z * 5.0,
                ..Transform3d::default()
            },
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d {
                density: 100.0,
                friction: 1.0,
                ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 })
            },
        ))
        .id();
    e.run_ticks(30);
    let rubs = e.world.resource::<ContactKnocks>().rubs().to_vec();
    let of = |who: Entity| *rubs.iter().find(|r| r.between.contains(&who)).unwrap();
    let slide = of(c);
    // 1,5 s à g·(sin 20° − µ·cos 20°), au moins µ = 0,1.
    assert!(slide.slip > 2.0 && slide.roll < 0.2, "{slide:?}");
    let weight = 100.0 * 9.81 * 20_f32.to_radians().cos();
    assert!((slide.force / weight - 1.0).abs() < 0.4, "{slide:?}");
    let rolling = of(ball);
    assert!(
        rolling.roll > 1.0 && rolling.slip < rolling.roll * 0.3,
        "{rolling:?}"
    );
}

/// Personne n'écoute : rien n'est relevé.
#[test]
fn nothing_is_recorded_without_a_listener() {
    let mut e = scene(0.0);
    e.world.remove_resource::<ContactKnocks>();
    crate_at(&mut e, Vec3::new(0.0, 2.5, 0.0), 0.0);
    e.run_ticks(20);
    e.world.insert_resource(ContactKnocks::default());
    assert!(e.world.resource::<ContactKnocks>().knocks().is_empty());
}
