//! Phase 179 : lois que les essais de référence demandent au moteur : vol exact, frottement de
//! départ et de glissement, objets creux.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::bevy_ecs::entity::Entity;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, ExternalForce3d, Physics3dConfig, RigidBody3d,
    add_physics3d_systems, register_physics3d_components,
};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn cube(side: f32) -> ColliderShape3d {
    ColliderShape3d::Box {
        half_extents: Vec3::splat(0.5 * side),
    }
}

/// Sol de 200 m, dessus à la hauteur 0, incliné de `degrees` vers +X.
fn ground(engine: &mut Engine, degrees: f32, surface: Collider3d) {
    let turn = degrees.to_radians();
    let mut place = Transform3d::from_xyz(-turn.sin(), -turn.cos(), 0.0);
    place.rotation.z = -degrees;
    engine.world.spawn((
        place,
        RigidBody3d::new(BodyKind::Fixed),
        Collider3d {
            shape: ColliderShape3d::Box {
                half_extents: Vec3::new(100.0, 1.0, 100.0),
            },
            ..surface
        },
    ));
}

fn body(engine: &mut Engine, place: Transform3d, velocity: Vec3, collider: Collider3d) -> Entity {
    let mut body = RigidBody3d::new(BodyKind::Dynamic);
    body.velocity = velocity;
    engine.world.spawn((place, body, collider)).id()
}

fn at(engine: &Engine, entity: Entity) -> Vec3 {
    engine.world.get::<Transform3d>(entity).unwrap().translation
}

#[test]
fn a_flight_follows_the_exact_parabola() {
    let mut e = engine();
    let speed = Vec3::new(6.0, 9.0, -2.0);
    let ball = Collider3d::new(ColliderShape3d::Sphere { radius: 0.1 });
    let start = Transform3d::from_xyz(0.0, 50.0, 0.0);
    let ball = body(&mut e, start, speed, ball);
    for tick in 1..=60 {
        e.tick();
        let t = tick as f32 * 0.05;
        let expected = Vec3::Y * (50.0 - 0.5 * 9.81 * t * t) + speed * t;
        let gap = at(&e, ball).distance(expected);
        assert!(gap < 1e-4, "{gap} m à {t} s");
    }
}

#[test]
fn a_rolling_ball_stays_on_the_ground() {
    let mut e = engine();
    ground(&mut e, 0.0, Collider3d::new(cube(1.0)));
    let ball = Collider3d::new(ColliderShape3d::Sphere { radius: 0.4 });
    let start = Transform3d::from_xyz(0.0, 0.4, 0.0);
    let ball = body(&mut e, start, Vec3::X * 2.0, ball);
    for _ in 0..200 {
        e.tick();
        let y = at(&e, ball).y;
        assert!((y - 0.4).abs() < 1e-3, "{y}");
    }
}

#[test]
fn a_crate_starts_later_than_it_slides() {
    // Départ à 0,5, glissement à 0,3, sur une masse de 100 kg : il faut 491 N pour partir.
    let surface = Collider3d {
        density: 800.0,
        friction: 0.5,
        sliding_friction: Some(0.3),
        ..Collider3d::new(cube(0.5))
    };
    let run = |force: f32| {
        let mut e = engine();
        ground(&mut e, 0.0, surface.clone());
        let start = Transform3d::from_xyz(0.0, 0.25, 0.0);
        let crate_ = body(&mut e, start, Vec3::ZERO, surface.clone());
        e.run_ticks(5);
        for _ in 0..20 {
            let mut push = ExternalForce3d::default();
            push.set(Vec3::X * force, Vec3::ZERO);
            e.world.entity_mut(crate_).insert(push);
            e.tick();
        }
        e.world.get::<RigidBody3d>(crate_).unwrap().velocity.x
    };
    // 480 N ne suffisent pas, alors qu'ils entretiendraient le glissement (294 N).
    assert!(run(480.0).abs() < 0.01);
    // 510 N : la caisse part, puis gagne (510 - 294) / 100 m/s chaque seconde.
    let speed = run(510.0);
    assert!((speed - 2.157).abs() < 0.12, "{speed}");
}

#[test]
fn a_hollow_ball_rolls_down_later_than_a_full_one() {
    // d = g·sin(10°)·t² / (2·(1 + I / m·r²)) : 2/5 pleine, 2/3 pour une paroi mince.
    for (hollow, inertia) in [(0.0, 0.4), (1.0, 2.0 / 3.0)] {
        let mut e = engine();
        ground(
            &mut e,
            10.0,
            Collider3d {
                friction: 0.9,
                ..Collider3d::new(cube(1.0))
            },
        );
        let turn = 10f32.to_radians();
        let start = Transform3d::from_xyz(0.2 * turn.sin(), 0.2 * turn.cos(), 0.0);
        let ball = Collider3d {
            friction: 0.9,
            hollow,
            ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.2 })
        };
        let ball = body(&mut e, start, Vec3::ZERO, ball);
        e.run_ticks(60);
        let run = at(&e, ball).distance(start.translation);
        let expected = 9.81 * turn.sin() * 9.0 / (2.0 * (1.0 + inertia));
        assert!(
            (run / expected - 1.0).abs() < 0.01,
            "{run} au lieu de {expected}"
        );
    }
}
