//! La loi de tenue comparée au moteur physique : un objet pressé contre une paroi tient ou glisse
//! au même serrage des deux côtés, à 10 % près.

#![allow(clippy::unwrap_used, clippy::field_reassign_with_default)]

use glam::Vec3;
use se_core::Engine;
use se_ecs::Transform3d;
use se_hands::Touch;
use se_hands::force::{Squeeze, skin_friction, support};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, ExternalForce3d, Physics3dConfig, RigidBody3d,
};

const G: f32 = 9.81;

fn block(half: Vec3, friction: f32) -> Collider3d {
    let mut c = Collider3d::new(ColliderShape3d::Box { half_extents: half });
    c.friction = friction;
    c
}

/// L'objet de `mass` kg, pressé de `force` N, tient-il une seconde dans le moteur physique ?
fn holds(mass: f32, friction: f32, force: f32) -> bool {
    let mut engine = Engine::new(20.0).unwrap();
    let config = Physics3dConfig {
        gravity: Vec3::NEG_Y * G,
        ..Physics3dConfig::default()
    };
    se_physics::add_physics3d_systems(&mut engine, config);
    engine.world.spawn((
        Transform3d::from_xyz(-0.12, 0.0, 0.0),
        block(Vec3::new(0.1, 5.0, 0.5), friction),
    ));
    let mut body = block(Vec3::splat(0.02), friction);
    body.density = mass / 0.04f32.powi(3);
    let rigid = RigidBody3d {
        lock_rotation: true,
        ..RigidBody3d::new(BodyKind::Dynamic)
    };
    let item = engine
        .world
        .spawn((Transform3d::IDENTITY, body, rigid))
        .id();
    for _ in 0..20 {
        let mut push = ExternalForce3d::default();
        push.force = Vec3::NEG_X * force;
        push.settling = true;
        engine.world.entity_mut(item).insert(push);
        engine.tick();
    }
    // Rien ne retient : il serait tombé de 4,9 m.
    engine.world.get::<Transform3d>(item).unwrap().translation.y > -0.05
}

/// Le plus petit serrage qui retient l'objet, au moteur physique puis selon la loi de la main.
fn thresholds(mass: f32, friction: f32) -> (f32, f32) {
    let search = |holds: &dyn Fn(f32) -> bool| {
        let (mut low, mut high) = (0.0, 40.0 * mass * G);
        for _ in 0..12 {
            let middle = 0.5 * (low + high);
            if holds(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        high
    };
    let touch = [Touch {
        digit: 1,
        at: Vec3::ZERO,
        normal: Vec3::X,
    }];
    let k = support(&touch, friction, Vec3::NEG_Y);
    let law = search(&|most| {
        let load = mass * G;
        let mut hand = Squeeze::ready(load, k, most);
        for _ in 0..20 {
            hand.step(load, k, mass, most, 0.05);
        }
        hand.slid < 0.05
    });
    (search(&|force| holds(mass, friction, force)), law)
}

#[test]
fn the_hand_lets_go_when_the_physics_engine_does() {
    for (family, wet) in [
        ("glass", false),
        ("glass", true),
        ("wood", false),
        ("metal", false),
    ] {
        let mu = skin_friction(Some(family), wet);
        for mass in [0.05, 0.4, 3.0] {
            let (engine, law) = thresholds(mass, mu);
            let gap = law / engine - 1.0;
            println!("{family} mouillé {wet}, {mass} kg : moteur {engine:.2} N, main {law:.2} N");
            assert!(
                gap.abs() < 0.10,
                "{family} {mass} kg : {engine} N et {law} N"
            );
        }
    }
}
