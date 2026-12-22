//! Un objet attaché ne pousse pas celui qui le porte (phases 110 et 114).

#![allow(clippy::unwrap_used)]

use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_ecs::{AttachedTo, Transform, Transform3d};
use se_physics::{
    BodyKind, Collider, Collider3d, ColliderShape3d, Physics, Physics3d, Physics3dConfig,
    PhysicsConfig, RigidBody, RigidBody3d,
};

fn cube(half: f32) -> Collider3d {
    Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::splat(half),
    })
}

#[test]
fn un_coffre_attache_ne_pousse_pas_son_camion() {
    let mut world = World::new();
    let config = Physics3dConfig {
        gravity: Vec3::ZERO,
        ..Physics3dConfig::default()
    };
    let truck = world
        .spawn((
            Transform3d::from_xyz(0.0, 0.0, 0.0),
            RigidBody3d::new(BodyKind::Dynamic),
            cube(1.0),
        ))
        .id();
    // Le coffre et son cadenas sont enfoncés l'un dans l'autre et dans le camion.
    let chest = world
        .spawn((
            Transform3d::from_xyz(0.0, 0.8, 0.3),
            RigidBody3d::new(BodyKind::Dynamic),
            cube(0.5),
            AttachedTo(truck),
        ))
        .id();
    world.spawn((
        Transform3d::from_xyz(0.0, 0.9, 0.8),
        cube(0.2),
        AttachedTo(chest),
    ));
    let mut physics = Physics3d::default();
    for _ in 0..20 {
        physics.step(&mut world, 0.05, config);
    }
    let at = world.get::<Transform3d>(truck).unwrap().translation;
    assert!(at.length() < 1e-4, "le camion a été poussé en {at}");

    // Détaché, le coffre redevient un objet comme un autre.
    world.entity_mut(chest).remove::<AttachedTo>();
    for _ in 0..20 {
        physics.step(&mut world, 0.05, config);
    }
    let at = world.get::<Transform3d>(truck).unwrap().translation;
    assert!(at.length() > 0.01, "le coffre détaché traverse le camion");
}

#[test]
fn en_2d_aussi() {
    let mut world = World::new();
    let config = PhysicsConfig {
        gravity: Vec2::ZERO,
        ..PhysicsConfig::default()
    };
    let collider = |half| Collider::cuboid(half, half);
    let boat = world
        .spawn((
            Transform::from_xy(0.0, 0.0),
            RigidBody::new(BodyKind::Dynamic),
            collider(1.0),
        ))
        .id();
    let mast = world
        .spawn((
            Transform::from_xy(0.2, 0.9),
            collider(0.3),
            AttachedTo(boat),
        ))
        .id();
    let mut physics = Physics::new();
    for _ in 0..20 {
        physics.step(&mut world, 0.05, config);
    }
    let at = world.get::<Transform>(boat).unwrap().translation;
    assert!(at.length() < 1e-4, "le bateau a été poussé en {at}");
    world.entity_mut(mast).remove::<AttachedTo>();
    for _ in 0..20 {
        physics.step(&mut world, 0.05, config);
    }
    let at = world.get::<Transform>(boat).unwrap().translation;
    assert!(at.length() > 0.01, "le mât détaché traverse le bateau");
}
