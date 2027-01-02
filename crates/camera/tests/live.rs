//! Regard immédiat : la vue montrée suit la souris à chaque image et tombe juste au tick suivant.
#![allow(clippy::unwrap_used)]

use glam::{DVec2, DVec3, Vec3};
use se_camera::live;
use se_core::{Engine, PreviousTransform3d, ShownPose};
use se_ecs::entity::Entity;
use se_ecs::{Camera3d, CameraLook, FootView, Name, PlayerCamera, Transform3d};
use se_physics::{
    BodyKind, CharacterController, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d,
};
use se_script::ScriptActions;

const TICK: f64 = 0.05;

fn solid(half: Vec3) -> (RigidBody3d, Collider3d) {
    (
        RigidBody3d::new(BodyKind::Fixed),
        Collider3d::new(ColliderShape3d::Box { half_extents: half }),
    )
}

fn game(settings: PlayerCamera) -> (Engine, Entity) {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    se_camera::install(&mut engine);
    let world = &mut engine.world;
    world.insert_resource(ScriptActions::new([]));
    world.spawn((
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        solid(Vec3::new(50.0, 0.5, 50.0)),
    ));
    world.spawn((
        Name("joueur".to_owned()),
        Transform3d::from_xyz(0.0, 0.0, 0.0),
        CharacterController::default(),
    ));
    let camera = world
        .spawn((Transform3d::IDENTITY, Camera3d::default(), settings))
        .id();
    engine.run_ticks(20);
    live::settle(&mut engine.world);
    (engine, camera)
}

fn mouse(engine: &mut Engine, action: &str, degrees: f32) {
    let mut actions = engine.world.resource_mut::<ScriptActions>();
    actions
        .player_mut(1)
        .unwrap()
        .record_motion(action, degrees);
}

fn tick(engine: &mut Engine) {
    engine.run_ticks(1);
    engine.world.resource_mut::<ScriptActions>().end_tick();
    live::settle(&mut engine.world);
}

fn none(_: &live::Turning) -> DVec2 {
    DVec2::ZERO
}

fn shown(engine: &Engine, camera: Entity) -> Transform3d {
    engine.world.get::<ShownPose>(camera).unwrap().now
}

fn logic(engine: &Engine, camera: Entity) -> Transform3d {
    *engine.world.get::<Transform3d>(camera).unwrap()
}

/// Ce que l'image montrait avant : l'interpolation entre les deux derniers ticks.
fn old_way(engine: &Engine, camera: Entity, alpha: f32) -> Transform3d {
    let before = engine.world.get::<PreviousTransform3d>(camera).unwrap();
    before.0.lerp(&logic(engine, camera), alpha)
}

fn close(a: &Transform3d, b: &Transform3d) {
    let moved = (a.position() - b.position()).length();
    let turned = (a.rotation - b.rotation).length();
    assert!(moved < 2e-3 && turned < 2e-3, "{a:?}\n{b:?}");
}

#[test]
fn the_picture_already_shows_what_the_next_tick_will_give() {
    for view in [FootView::ThirdPerson, FootView::FirstPerson] {
        let (mut engine, camera) = game(PlayerCamera {
            foot_views: vec![view],
            ..PlayerCamera::default()
        });
        let still = logic(&engine, camera);
        mouse(&mut engine, "camera_look_right", 12.0);
        mouse(&mut engine, "camera_look_up", 5.0);
        live::sample(&mut engine.world, 1.0, none);
        live::show(&mut engine.world, 1.0, 0.0, 0.3);
        let seen = shown(&engine, camera);
        assert!((seen.rotation.y - still.rotation.y + 12.0).abs() < 1e-3);
        // La logique n'a pas bougé.
        assert_eq!(logic(&engine, camera), still);
        tick(&mut engine);
        close(&seen, &logic(&engine, camera));
        // Après le tick, l'image ne revient pas en arrière.
        live::show(&mut engine.world, 1.01, 0.0, 0.0);
        close(&seen, &shown(&engine, camera));
    }
}

#[test]
fn an_unread_gesture_is_shown_once() {
    let (mut engine, camera) = game(PlayerCamera::default());
    let still = logic(&engine, camera).rotation.y;
    live::sample(&mut engine.world, 1.0, |t| {
        assert_eq!(t.player, 1);
        DVec2::new(4.0, 0.0)
    });
    live::show(&mut engine.world, 1.0, 0.0, 1.0);
    assert!((shown(&engine, camera).rotation.y - still + 4.0).abs() < 1e-3);
    // Le même geste, maintenant dans les actions : pas compté deux fois.
    mouse(&mut engine, "camera_look_right", 4.0);
    live::sample(&mut engine.world, 1.01, none);
    tick(&mut engine);
    live::show(&mut engine.world, 1.01, 0.0, 0.0);
    assert!((shown(&engine, camera).rotation.y - still + 4.0).abs() < 1e-3);
}

#[test]
fn pitch_stops_at_the_limit_without_shaking() {
    let (mut engine, camera) = game(PlayerCamera::default());
    let high = PlayerCamera::default().pitch_limits()[1];
    for frame in 0..30 {
        mouse(&mut engine, "camera_look_up", 9.0);
        let now = f64::from(frame) * TICK;
        live::sample(&mut engine.world, now, none);
        live::show(&mut engine.world, now, 0.0, 0.9);
        assert!(shown(&engine, camera).rotation.x <= high + 1e-3);
        tick(&mut engine);
    }
    live::show(&mut engine.world, 2.0, 0.0, 0.2);
    assert!((shown(&engine, camera).rotation.x - high).abs() < 1e-3);
}

#[test]
fn a_wall_met_while_turning_keeps_the_camera_on_the_player_side() {
    let (mut engine, camera) = game(PlayerCamera::default());
    // Mur à droite du joueur : la caméra, derrière, passerait au travers en tournant à gauche.
    engine.world.spawn((
        Transform3d::from_xyz(1.5, 2.0, 0.0),
        solid(Vec3::new(0.1, 4.0, 10.0)),
    ));
    engine.run_ticks(1);
    live::settle(&mut engine.world);
    mouse(&mut engine, "camera_look_left", 90.0);
    live::sample(&mut engine.world, 1.0, none);
    live::show(&mut engine.world, 1.0, 0.0, 1.0);
    let at = shown(&engine, camera).position();
    assert!(at.x < 1.4, "{at}");
}

#[test]
fn a_steady_gesture_is_even_and_without_delay() {
    // Souris à 90°/s, images à 144 Hz, ticks à 20 Hz.
    let (mut engine, camera) = game(PlayerCamera::default());
    let start = logic(&engine, camera).rotation.y;
    let (dt, speed) = (1.0 / 144.0, 90.0);
    let (mut since, mut worst, mut old_worst) = (0.0, 0.0_f64, 0.0_f64);
    let mut done = 0.0;
    for frame in 1..=200 {
        let now = f64::from(frame) * dt;
        mouse(&mut engine, "camera_look_right", (speed * dt) as f32);
        done += speed * dt;
        live::sample(&mut engine.world, now, none);
        since += dt;
        if since >= TICK {
            since -= TICK;
            tick(&mut engine);
        }
        let alpha = (since / TICK) as f32;
        live::show(&mut engine.world, now, 0.0, alpha);
        if frame < 30 {
            continue;
        }
        let late = |t: Transform3d| (done - f64::from(start - t.rotation.y)) / speed * 1000.0;
        worst = worst.max(late(shown(&engine, camera)).abs());
        old_worst = old_worst.max(late(old_way(&engine, camera, alpha)));
    }
    println!("retard le plus grand : {old_worst:.1} ms avant, {worst:.3} ms maintenant");
    assert!(worst < 0.1, "{worst} ms");
    assert!(old_worst > 40.0, "{old_worst} ms");
}

#[test]
fn long_ticks_show_the_past_gesture_evenly() {
    // Images à 60 Hz, montrées 30 ms en retard : chaque image avance d'autant.
    let (mut engine, camera) = game(PlayerCamera::default());
    let dt = 1.0 / 60.0;
    let (mut since, mut last) = (0.0, None::<f32>);
    for frame in 1..=60 {
        let now = f64::from(frame) * dt;
        mouse(&mut engine, "camera_look_right", 1.0);
        live::sample(&mut engine.world, now, none);
        since += dt;
        if since >= TICK {
            since -= TICK;
            tick(&mut engine);
        }
        live::show(&mut engine.world, now, 0.03, (since / TICK) as f32);
        let yaw = shown(&engine, camera).rotation.y;
        if let Some(last) = last.replace(yaw)
            && frame > 10
        {
            assert!(
                (last - yaw - 1.0).abs() < 0.01,
                "image {frame} : {}",
                last - yaw
            );
        }
    }
}

/// Caméra tournée par un script : l'œil est 0,4 m devant le centre de la tête.
fn script_camera() -> (Engine, Entity) {
    let mut engine = Engine::new(20.0).unwrap();
    engine.world.insert_resource(ScriptActions::new([]));
    let look = CameraLook {
        pivot: [0.0, 0.0, 0.4],
        pitch: [-80.0, 80.0],
        ..CameraLook::default()
    };
    let camera = engine.world.spawn((Camera3d::default(), look)).id();
    script(&mut engine, camera, 0.0, 0.0);
    (engine, camera)
}

/// Le tick du script : il pose la caméra à `yaw`, puis la fenêtre en prend note.
fn script(engine: &mut Engine, camera: Entity, yaw: f32, pitch: f32) {
    engine.run_ticks(1);
    let mut t = Transform3d::from_xyz(0.0, 1.6, 0.0);
    t.rotation = Vec3::new(pitch, yaw, 0.0);
    let ahead = (t.quat() * Vec3::NEG_Z * 0.4).as_dvec3();
    t.set_position(t.position() + ahead);
    engine.world.entity_mut(camera).insert(t);
    engine.world.resource_mut::<ScriptActions>().end_tick();
    live::settle(&mut engine.world);
}

#[test]
fn a_script_camera_turns_around_its_pivot_at_once() {
    let (mut engine, camera) = script_camera();
    mouse(&mut engine, "look_left", 90.0);
    live::sample(&mut engine.world, 1.0, none);
    live::show(&mut engine.world, 1.0, 0.0, 0.5);
    let seen = shown(&engine, camera);
    script(&mut engine, camera, 90.0, 0.0);
    close(&seen, &logic(&engine, camera));
    assert!((seen.position() - DVec3::new(-0.4, 1.6, 0.0)).length() < 1e-3);
}

#[test]
fn a_script_recoil_still_glides() {
    let (mut engine, camera) = script_camera();
    script(&mut engine, camera, 0.0, 0.0);
    script(&mut engine, camera, 0.0, 4.0);
    for (alpha, pitch) in [(0.0, 0.0), (0.5, 2.0), (1.0, 4.0)] {
        live::show(&mut engine.world, 1.0, 0.0, alpha);
        let x = shown(&engine, camera).rotation.x;
        assert!((x - pitch).abs() < 1e-3, "{alpha} : {x}");
    }
}

#[test]
fn a_script_that_ignores_the_mouse_is_shown_as_it_is() {
    let (mut engine, camera) = script_camera();
    for i in 0..4 {
        mouse(&mut engine, "look_left", 5.0);
        live::sample(&mut engine.world, f64::from(i), none);
        script(&mut engine, camera, 0.0, 0.0);
    }
    live::show(&mut engine.world, 5.0, 0.0, 0.5);
    assert!(engine.world.get::<ShownPose>(camera).is_none());
    // Il se remet à suivre la souris : de nouveau immédiat.
    for i in 1..=4_u8 {
        mouse(&mut engine, "look_left", 5.0);
        live::sample(&mut engine.world, 5.0 + f64::from(i), none);
        script(&mut engine, camera, 5.0 * f32::from(i), 0.0);
    }
    live::show(&mut engine.world, 10.0, 0.0, 0.0);
    assert!((shown(&engine, camera).rotation.y - 20.0).abs() < 1e-3);
}

#[test]
fn removing_the_setting_gives_the_camera_back() {
    let (mut engine, camera) = script_camera();
    live::show(&mut engine.world, 1.0, 0.0, 0.5);
    engine.world.entity_mut(camera).remove::<CameraLook>();
    live::settle(&mut engine.world);
    assert!(engine.world.get::<ShownPose>(camera).is_none());
}
