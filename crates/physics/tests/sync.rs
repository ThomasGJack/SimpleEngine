//! Synchronisation ECS ↔ rapier2d : l'état vit dans l'ECS, la physique suit ses changements.

#![allow(clippy::unwrap_used)]

mod common;

use glam::Vec2;
use se_command::EntityId;
use se_core::{Engine, scene_to_string};
use se_ecs::Transform;
use se_physics::{Collider, Physics, PhysicsConfig, RigidBody, install_physics};

fn floor(engine: &mut Engine) {
    // Obstacle seul (sans RigidBody) : sol immobile.
    engine
        .world
        .spawn((Transform::from_xy(0.0, -0.5), Collider::cuboid(50.0, 0.5)));
}

fn pos(engine: &Engine, e: bevy_ecs::entity::Entity) -> Vec2 {
    engine.world.get::<Transform>(e).unwrap().translation
}

#[test]
fn dynamic_falls_and_lands_fixed_stays() {
    let mut engine = common::engine();
    floor(&mut engine);
    let ball = engine
        .world
        .spawn((
            Transform::from_xy(0.0, 5.0),
            RigidBody::dynamic(),
            Collider::circle(0.5),
        ))
        .id();
    let pillar = engine
        .world
        .spawn((
            Transform::from_xy(3.0, 1.0),
            RigidBody::fixed(),
            Collider::cuboid(0.5, 1.0),
        ))
        .id();
    engine.run_ticks(2);
    let vel = engine.world.get::<RigidBody>(ball).unwrap().velocity;
    assert!(
        vel.y < 0.0,
        "la vitesse doit être écrite dans l'ECS : {vel}"
    );
    engine.run_ticks(100);
    let p = pos(&engine, ball);
    assert!((p.y - 0.5).abs() < 0.05, "la balle repose sur le sol : {p}");
    assert_eq!(pos(&engine, pillar), Vec2::new(3.0, 1.0));
    assert_eq!(engine.world.resource::<Physics>().collider_count(), 3);
}

#[test]
fn ecs_changes_drive_the_simulation() {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics(
        &mut engine,
        PhysicsConfig {
            gravity: Vec2::ZERO,
            ..PhysicsConfig::default()
        },
    )
    .unwrap();
    let body = engine
        .world
        .spawn((
            Transform::from_xy(0.0, 0.0),
            RigidBody::dynamic(),
            Collider::circle(0.5),
        ))
        .id();
    engine.run_ticks(1);
    // Téléportation (script, commande ou MCP) : la physique repart de là.
    engine.world.get_mut::<Transform>(body).unwrap().translation = Vec2::new(10.0, 0.0);
    // Nouvelle vitesse : 2 m/s vers la droite.
    engine.world.get_mut::<RigidBody>(body).unwrap().velocity = Vec2::new(2.0, 0.0);
    engine.run_ticks(20); // 1 seconde
    let p = pos(&engine, body);
    assert!((p.x - 12.0).abs() < 0.01 && p.y.abs() < 1e-4, "{p}");
}

#[test]
fn kinematic_follows_transform_and_pushes() {
    let mut engine = Engine::new(20.0).unwrap();
    install_physics(
        &mut engine,
        PhysicsConfig {
            gravity: Vec2::ZERO,
            ..PhysicsConfig::default()
        },
    )
    .unwrap();
    let pusher = engine
        .world
        .spawn((
            Transform::from_xy(0.0, 0.0),
            RigidBody::kinematic(),
            Collider::cuboid(0.5, 0.5),
        ))
        .id();
    let crate_ = engine
        .world
        .spawn((
            Transform::from_xy(2.0, 0.0),
            RigidBody::dynamic(),
            Collider::cuboid(0.5, 0.5),
        ))
        .id();
    for i in 1..=40 {
        engine
            .world
            .get_mut::<Transform>(pusher)
            .unwrap()
            .translation
            .x = i as f32 * 0.1;
        engine.run_ticks(1);
    }
    assert!((pos(&engine, pusher).x - 4.0).abs() < 1e-5);
    assert!(
        pos(&engine, crate_).x > 4.9,
        "la caisse est poussée : {}",
        pos(&engine, crate_)
    );
}

#[test]
fn removed_entities_and_components_leave_the_simulation() {
    let mut engine = common::engine();
    let a = engine
        .world
        .spawn((
            Transform::IDENTITY,
            RigidBody::dynamic(),
            Collider::circle(0.5),
        ))
        .id();
    let b = engine
        .world
        .spawn((
            Transform::from_xy(3.0, 0.0),
            RigidBody::dynamic(),
            Collider::circle(0.5),
        ))
        .id();
    engine.run_ticks(1);
    assert_eq!(engine.world.resource::<Physics>().body_count(), 2);
    engine.world.despawn(a);
    engine.world.entity_mut(b).remove::<(RigidBody, Collider)>();
    engine.run_ticks(1);
    let physics = engine.world.resource::<Physics>();
    assert_eq!((physics.body_count(), physics.collider_count()), (0, 0));
}

#[test]
fn invalid_data_gives_readable_warnings() {
    let mut engine = common::engine();
    engine.world.spawn((
        Transform::IDENTITY,
        RigidBody::dynamic(),
        Collider::circle(-2.0),
    ));
    engine
        .world
        .spawn((Transform::IDENTITY, RigidBody::dynamic()));
    engine.run_ticks(1);
    let physics = engine.world.resource::<Physics>();
    assert_eq!(physics.body_count(), 0);
    let text: Vec<String> = physics.warnings().iter().map(ToString::to_string).collect();
    assert!(text.iter().any(|w| w.contains("radius = -2")), "{text:?}");
    assert!(
        text.iter().any(|w| w.contains("RigidBody sans Collider")),
        "{text:?}"
    );
}

#[test]
fn settings_change_rebuilds_body() {
    let mut engine = common::engine();
    let e = engine
        .world
        .spawn((
            Transform::from_xy(0.0, 10.0),
            RigidBody::dynamic(),
            Collider::circle(0.5),
        ))
        .id();
    engine.run_ticks(5);
    let y = pos(&engine, e).y;
    // Passe en corps immobile : ne tombe plus.
    let mut body = engine.world.get_mut::<RigidBody>(e).unwrap();
    body.kind = se_physics::BodyKind::Fixed;
    engine.run_ticks(10);
    assert_eq!(pos(&engine, e).y, y);
    assert_eq!(engine.world.resource::<Physics>().body_count(), 1);
}

#[test]
fn scene_save_and_reload_resumes_simulation() {
    let mut engine = common::engine();
    common::spawn_bin(&mut engine, 30, 7);
    engine.run_ticks(10);
    let saved = scene_to_string(&mut engine.world, &engine.registry).unwrap();
    assert!(saved.contains("\"RigidBody\"") && saved.contains("\"Collider\""));
    assert!(saved.contains("\"circle\""), "{saved}");

    // Un serveur relancé recharge la scène : la physique se reconstruit depuis l'ECS.
    let mut reloaded = common::engine();
    se_core::load_scene_str(
        &mut reloaded.world,
        &reloaded.registry,
        &saved,
        "sauvegarde",
    )
    .unwrap();
    reloaded.run_ticks(1);
    assert_eq!(reloaded.world.resource::<Physics>().body_count(), 33);
    reloaded.run_ticks(100);
    let mut query = reloaded.world.query::<(&Transform, &RigidBody)>();
    for (t, body) in query.iter(&reloaded.world) {
        if body.kind == se_physics::BodyKind::Dynamic {
            assert!(t.translation.y > -0.5, "objet passé sous le sol : {t:?}");
        }
    }
}

#[test]
fn entities_at_point_finds_colliders() {
    let mut engine = common::engine();
    let e = engine
        .world
        .spawn((Transform::from_xy(2.0, 2.0), Collider::cuboid(1.0, 1.0)))
        .id();
    engine.run_ticks(1);
    let physics = engine.world.resource::<Physics>();
    assert_eq!(physics.entities_at_point(Vec2::new(2.5, 1.5)), vec![e]);
    assert!(physics.entities_at_point(Vec2::new(5.0, 5.0)).is_empty());
}

/// Phase 99 : la synchronisation incrémentale donne exactement la relecture complète.
#[test]
fn incremental_sync_matches_full_sync_bit_for_bit() {
    let run = |incremental_sync: bool| {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics(
            &mut engine,
            PhysicsConfig {
                incremental_sync,
                ..PhysicsConfig::default()
            },
        )
        .unwrap();
        engine.world.spawn((
            EntityId(1),
            Transform::from_xy(0.0, -0.5),
            Collider::cuboid(30.0, 0.5),
        ));
        let boxes: Vec<_> = (0..40u64)
            .map(|i| {
                engine
                    .world
                    .spawn((
                        EntityId(10 + i),
                        Transform::from_xy((i % 8) as f32 * 1.05 - 4.0, 1.0 + (i / 8) as f32 * 1.1),
                        RigidBody::dynamic(),
                        Collider::cuboid(0.5, 0.5),
                    ))
                    .id()
            })
            .collect();
        for tick in 0..200 {
            match tick {
                50 => {
                    engine
                        .world
                        .get_mut::<RigidBody>(boxes[2])
                        .unwrap()
                        .velocity = Vec2::new(3.0, 4.0)
                }
                70 => {
                    engine.world.despawn(boxes[5]);
                    engine.world.entity_mut(boxes[6]).remove::<Collider>();
                }
                90 => {
                    engine.world.get_mut::<Collider>(boxes[7]).unwrap().shape =
                        se_physics::ColliderShape::Circle { radius: 0.4 };
                }
                _ => {}
            }
            engine.tick();
        }
        let mut q = engine.world.query::<(&EntityId, &Transform)>();
        let mut out: Vec<(u64, [u32; 3])> = q
            .iter(&engine.world)
            .map(|(id, t)| {
                (
                    id.0,
                    [t.translation.x, t.translation.y, t.rotation].map(f32::to_bits),
                )
            })
            .collect();
        out.sort_unstable();
        let warnings = engine.world.resource::<Physics>().warnings().len();
        (out, warnings)
    };
    let full = run(false);
    assert_eq!(full.1, 1, "corps sans collider signalé");
    assert_eq!(full, run(true));
}
