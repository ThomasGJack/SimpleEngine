//! La caméra du joueur dans un jeu en solo : un vrai mur, la première personne, un véhicule.
#![allow(clippy::unwrap_used)]

use bevy_ecs::entity::Entity;
use glam::{DVec3, Vec3};
use se_camera::solo::HiddenBody;
use se_core::{Engine, ShownPose};
use se_ecs::{Camera3d, DriveView, EntityId, FootView, Name, PlayerCamera, Transform3d};
use se_physics::{
    BodyKind, CharacterController, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d,
};
use se_script::ScriptActions;
use se_vehicle::{Seated, Vehicle, VehicleKind};

fn solid(half: Vec3) -> (RigidBody3d, Collider3d) {
    (
        RigidBody3d::new(BodyKind::Fixed),
        Collider3d::new(ColliderShape3d::Box { half_extents: half }),
    )
}

/// Un sol, un joueur debout en (0, 0, 0) qui regarde −Z, et une caméra.
fn game(settings: PlayerCamera) -> (Engine, Entity, Entity) {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    se_camera::install(&mut engine);
    let world = &mut engine.world;
    world.insert_resource(ScriptActions::new(["camera_view".to_owned()]));
    world.spawn((
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        solid(Vec3::new(50.0, 0.5, 50.0)),
    ));
    let player = world
        .spawn((
            Name("joueur".to_owned()),
            Transform3d::from_xyz(0.0, 0.0, 0.0),
            CharacterController::default(),
        ))
        .id();
    let camera = world
        .spawn((Transform3d::IDENTITY, Camera3d::default(), settings))
        .id();
    (engine, player, camera)
}

fn eye(engine: &Engine, camera: Entity) -> DVec3 {
    engine.world.get::<Transform3d>(camera).unwrap().position()
}

#[test]
fn a_wall_behind_the_player_keeps_the_camera_on_their_side() {
    let (mut engine, _, camera) = game(PlayerCamera::default());
    engine.run_ticks(20);
    let free = eye(&engine, camera);
    assert!(free.z > 2.5, "sans mur, elle est derrière : {free}");
    // Un mur à 1,5 m derrière le joueur.
    engine.world.spawn((
        Transform3d::from_xyz(0.0, 2.0, 1.6),
        solid(Vec3::new(10.0, 2.0, 0.1)),
    ));
    engine.run_ticks(5);
    let held = eye(&engine, camera);
    assert!(held.z < 1.5, "elle traverse le mur : {held}");
    assert!(held.y > 0.5);
}

#[test]
fn the_view_action_goes_to_first_person_and_hides_the_body() {
    let (mut engine, player, camera) = game(PlayerCamera::default());
    engine.run_ticks(2);
    assert_eq!(engine.world.resource::<HiddenBody>().0, None);
    engine
        .world
        .resource_mut::<ScriptActions>()
        .record("camera_view", true, 1.0);
    engine.run_ticks(1);
    engine.world.resource_mut::<ScriptActions>().end_tick();
    engine.run_ticks(3);
    assert_eq!(engine.world.resource::<HiddenBody>().0, Some(player));
    let at = eye(&engine, camera);
    assert!(at.z.abs() < 0.2 && at.y > 1.4, "{at}");
}

#[test]
fn a_disabled_camera_is_left_alone() {
    let (mut engine, _, camera) = game(PlayerCamera {
        enabled: false,
        foot_views: vec![FootView::FirstPerson],
        ..PlayerCamera::default()
    });
    engine.run_ticks(5);
    assert_eq!(eye(&engine, camera), DVec3::ZERO);
}

#[test]
fn a_vehicle_hidden_from_inside_comes_back_when_the_player_steps_out() {
    let (mut engine, player, camera) = game(PlayerCamera {
        drive_views: vec![DriveView::Interior],
        ..PlayerCamera::default()
    });
    let world = &mut engine.world;
    let car = world
        .spawn((
            Transform3d::from_xyz(3.0, 0.5, 0.0),
            EntityId(77),
            Vehicle::new(VehicleKind::Car),
        ))
        .id();
    world.entity_mut(player).insert(Seated {
        vehicle: EntityId(77),
        seat: 0,
    });
    engine.run_ticks(3);
    let hidden = engine.world.get::<ShownPose>(car).unwrap();
    assert!(hidden.now.scale.x < 0.01);
    let real = engine.world.get::<Transform3d>(car).unwrap();
    assert_eq!(real.scale, Vec3::ONE, "la simulation garde sa voiture");
    assert!(
        eye(&engine, camera).x > 1.5,
        "la caméra est dans la voiture"
    );
    engine.world.entity_mut(player).remove::<Seated>();
    engine.run_ticks(2);
    assert!(engine.world.get::<ShownPose>(car).is_none());
}
