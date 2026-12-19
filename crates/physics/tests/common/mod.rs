//! Scène de test partagée : une boîte fermée remplie d'objets.

#![allow(dead_code, clippy::unwrap_used)]

use se_command::assign_ids;
use se_core::Engine;
use se_ecs::{Name, Sprite, Transform};
use se_physics::{Collider, PhysicsConfig, RigidBody, install_physics};

/// Moteur 20 Hz avec la physique installée.
pub fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics(&mut engine, PhysicsConfig::default()).unwrap();
    engine
}

/// Générateur pseudo-aléatoire déterministe (LCG), sans dépendance.
pub struct Lcg(pub u64);

impl Lcg {
    pub fn next_f32(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

/// Bac de 40 m × 30 m (sol + deux murs) et `count` objets (boîtes et disques) au-dessus.
pub fn spawn_bin(engine: &mut Engine, count: usize, seed: u64) {
    let wall = |name: &str, x: f32, y: f32, hx: f32, hy: f32| {
        (
            Name(name.to_owned()),
            Transform::from_xy(x, y),
            RigidBody::fixed(),
            Collider::cuboid(hx, hy),
            Sprite {
                size: glam::Vec2::new(hx * 2.0, hy * 2.0),
                color: [0.35, 0.37, 0.42, 1.0],
                ..Sprite::new("test/box_16.png")
            },
        )
    };
    engine.world.spawn(wall("sol", 0.0, -1.0, 20.0, 1.0));
    engine
        .world
        .spawn(wall("mur_gauche", -21.0, 14.0, 1.0, 16.0));
    engine.world.spawn(wall("mur_droit", 21.0, 14.0, 1.0, 16.0));

    let mut rng = Lcg(seed);
    let columns = 25;
    for i in 0..count {
        let col = (i % columns) as f32;
        let row = (i / columns) as f32;
        let x = -18.0 + col * 1.5 + rng.next_f32() * 0.4;
        let y = 2.0 + row * 1.3 + rng.next_f32() * 0.4;
        let size = 0.3 + rng.next_f32() * 0.25;
        let hue = rng.next_f32();
        let color = [0.95, 0.45 + hue * 0.4, 0.2 + (1.0 - hue) * 0.3, 1.0];
        let mut transform = Transform::from_xy(x, y);
        transform.rotation = rng.next_f32() * 3.0;
        let (collider, image) = if i % 3 == 0 {
            (Collider::circle(size), "test/circle_32.png")
        } else {
            (Collider::cuboid(size, size), "test/box_16.png")
        };
        let mut collider = collider;
        collider.restitution = 0.2;
        engine.world.spawn((
            Name(format!("objet_{i:03}")),
            transform,
            RigidBody::dynamic(),
            collider,
            Sprite {
                size: glam::Vec2::splat(size * 2.0),
                color,
                ..Sprite::new(image)
            },
        ));
    }
    assign_ids(&mut engine.world, &engine.registry);
}
