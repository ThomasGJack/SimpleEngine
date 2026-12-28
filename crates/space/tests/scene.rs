//! Les vaisseaux dans une scène : posés, en orbite, habités.

#![allow(clippy::unwrap_used)]

use glam::{DVec3, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Transform3d, find_entity};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, QueryFilter3d, RayQuery3d,
    RigidBody3d, add_physics3d_systems, register_physics3d_components,
};
use se_space::authoring::{
    FlyRequest, OrbitRequest, ShipRequest, SystemRequest, describe, fly_command, ship_command,
    system_command,
};
use se_space::system::SpaceRules;
use se_space::view::follow_tracks;
use se_space::{SpaceClock, SpaceFlight, SpaceTrack, board, install_space, leave, ship_of};

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    register_physics3d_components(&mut engine.registry).unwrap();
    install_space(&mut engine).unwrap();
    add_physics3d_systems(&mut engine, Physics3dConfig::default());
    engine
}

fn ship(engine: &mut Engine, kind: &str, orbit: Option<OrbitRequest>) -> EntityId {
    let request = ShipRequest {
        kind: Some(kind.into()),
        orbit,
        ..ShipRequest::default()
    };
    let plan = ship_command(&mut engine.world, request).unwrap();
    plan.command
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
    plan.id
}

fn order(engine: &mut Engine, order: serde_json::Value) {
    let request: FlyRequest = serde_json::from_value(order).unwrap();
    let plan = fly_command(&mut engine.world, &request).unwrap();
    plan.command
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
}

fn at(engine: &mut Engine, id: EntityId) -> Transform3d {
    let e = find_entity(&mut engine.world, id).unwrap();
    *engine.world.get::<Transform3d>(e).unwrap()
}

const LOW: OrbitRequest = OrbitRequest {
    altitude: 400_000.0,
    inclination: 0.0,
    ahead: 0.0,
};

#[test]
fn a_landed_rocket_does_not_move_by_a_hair() {
    let mut engine = engine();
    let id = ship(&mut engine, "rocket", None);
    engine.run_ticks(1);
    let first = at(&mut engine, id);
    assert!(
        (first.position() - DVec3::Y * 61.0).length() < 1e-3,
        "{first:?}"
    );
    for _ in 0..400 {
        engine.run_ticks(1);
    }
    assert_eq!(at(&mut engine, id), first);
}

#[test]
fn a_station_goes_round_in_ninety_two_minutes() {
    let mut engine = engine();
    let id = ship(&mut engine, "station", Some(LOW));
    engine.run_ticks(1);
    let state = describe(&mut engine.world, Some(id)).unwrap();
    let minutes = state["ships"][0]["orbit"]["period_minutes"]
        .as_f64()
        .unwrap();
    assert!((minutes - 92.4).abs() < 0.1, "{minutes}");
    let p = at(&mut engine, id).position();
    assert!((p.y - 400_000.0).abs() < 500.0, "{p}");
}

#[test]
fn time_can_go_faster_alone_only() {
    let mut engine = engine();
    let id = ship(&mut engine, "station", Some(LOW));
    engine.run_ticks(1);
    let request = SystemRequest {
        warp: Some(1_000.0),
        ..SystemRequest::default()
    };
    let plan = system_command(&mut engine.world, request.clone()).unwrap();
    plan.command
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
    // 100 tours : 92,41 min × 100 = 554 460 s, soit 11 090 ticks à 50 s chacun.
    for _ in 0..11_090 {
        engine.run_ticks(1);
    }
    let state = describe(&mut engine.world, Some(id)).unwrap();
    let orbit = &state["ships"][0]["orbit"];
    assert!(state["time"].as_f64().unwrap() > 554_000.0, "{state}");
    for side in ["lowest", "highest"] {
        assert!(
            (orbit[side].as_f64().unwrap() - 400_000.0).abs() < 2.0,
            "{orbit}"
        );
    }
    engine.world.resource_mut::<se_space::SpaceRules>().solo = false;
    engine.run_ticks(1);
    let state = describe(&mut engine.world, None).unwrap();
    assert_eq!(state["warp"], 1.0);
    let e = system_command(&mut engine.world, request).unwrap_err();
    assert!(e.contains("solo"), "{e}");
}

/// Un objet posé dans une station à 7 670 m/s : il tombe avec la pesanteur du bord puis ne bouge
/// plus du tout.
#[test]
fn a_crate_on_board_rests_without_shaking() {
    let mut engine = engine();
    let id = ship(&mut engine, "station", Some(LOW));
    engine.run_ticks(1);
    let request = ShipRequest {
        id: Some(id),
        cabin: serde_json::json!({ "gravity": 1.62 }).as_object().cloned(),
        ..ShipRequest::default()
    };
    let plan = ship_command(&mut engine.world, request).unwrap();
    plan.command
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
    let cube = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::splat(0.25),
    });
    let load = engine
        .world
        .spawn((
            Transform3d::IDENTITY,
            cube,
            RigidBody3d::new(BodyKind::Dynamic),
        ))
        .id();
    let start = board(&mut engine.world, load, id, Some(Vec3::new(0.0, -5.0, 0.0))).unwrap();
    assert_eq!(ship_of(&mut engine.world, load).unwrap().1, id);
    for _ in 0..20 {
        engine.run_ticks(1);
    }
    // Une seconde de chute lunaire : ½ × 1,62 = 0,81 m.
    let fallen = start.y - engine.world.get::<Transform3d>(load).unwrap().position().y;
    assert!((fallen - 0.81).abs() < 0.06, "{fallen}");
    for _ in 0..100 {
        engine.run_ticks(1);
    }
    let still = engine.world.get::<Transform3d>(load).unwrap().position();

    for _ in 0..200 {
        engine.run_ticks(1);
        let now = engine.world.get::<Transform3d>(load).unwrap().position();
        assert!((now - still).length() < 1e-4, "{now} {still}");
    }
    let e = leave(&mut engine.world, load).unwrap_err();
    assert!(e.contains("vole"), "{e}");
}

/// La cabine est fermée : aucun rayon n'en sort.
#[test]
fn the_cabin_has_no_hole() {
    for kind in ["rocket", "shuttle", "lander", "station"] {
        let mut engine = engine();
        let id = ship(&mut engine, kind, Some(LOW));
        for _ in 0..3 {
            engine.run_ticks(1);
        }
        let walker = engine.world.spawn(Transform3d::IDENTITY).id();
        let feet = board(&mut engine.world, walker, id, None).unwrap();
        let eye = feet + DVec3::Y * 1.2;
        let physics = engine.world.resource::<Physics3d>();
        let filter = QueryFilter3d::solid_ground().measured_from(eye);
        for i in 0..400 {
            let up = 1.0 - 2.0 * (f64::from(i) + 0.5) / 400.0;
            let turn = f64::from(i) * 2.399_963;
            let flat = (1.0 - up * up).sqrt();
            let dir = DVec3::new(flat * turn.cos(), up, flat * turn.sin()).as_vec3();
            let ray = RayQuery3d {
                origin: Vec3::ZERO,
                dir,
                max_distance: 60.0,
            };
            let hit = physics.cast_ray(&ray, &filter);
            assert!(
                hit.is_some_and(|h| h.distance < 14.0),
                "{kind} : trou vers {dir}"
            );
        }
        assert!(
            physics
                .cast_ray(
                    &RayQuery3d {
                        origin: Vec3::ZERO,
                        dir: Vec3::NEG_Y,
                        max_distance: 1.4
                    },
                    &filter
                )
                .is_some()
        );
    }
}

/// La fusée du critère, dans une vraie scène : décollage, amarrage, retour, sans saut.
#[test]
fn a_rocket_in_a_scene_docks_and_comes_back() {
    let mut engine = engine();
    let hub = ship(
        &mut engine,
        "station",
        Some(OrbitRequest { ahead: 40.0, ..LOW }),
    );
    let id = ship(&mut engine, "rocket", None);
    engine.run_ticks(1);
    order(
        &mut engine,
        serde_json::json!({ "id": id, "goal": "dock", "target": hub }),
    );
    let entity = find_entity(&mut engine.world, id).unwrap();
    let plan = system_command(
        &mut engine.world,
        SystemRequest {
            warp: Some(20.0),
            ..SystemRequest::default()
        },
    )
    .unwrap();
    plan.command
        .apply_forward(&mut engine.world, &engine.registry)
        .unwrap();
    let fly = |engine: &mut Engine, done: &dyn Fn(&SpaceFlight) -> bool| {
        for _ in 0..60_000 {
            engine.run_ticks(1);
            let flight = engine.world.get::<SpaceFlight>(entity).unwrap();
            assert!(
                flight.state.destroyed.is_none(),
                "{:?}",
                flight.state.destroyed
            );
            assert!(flight.pilot.trouble.is_none(), "{:?}", flight.pilot);
            if done(flight) {
                return;
            }
        }
        panic!("trop long : {:?}", engine.world.get::<SpaceFlight>(entity));
    };
    fly(&mut engine, &|f| f.docked.is_some());
    let gap = at(&mut engine, id)
        .position()
        .distance(at(&mut engine, hub).position());
    assert!(gap < 0.01, "nez à nez : {gap} m");
    se_space::system::undock(&mut engine.world, id).unwrap();
    order(&mut engine, serde_json::json!({ "id": id, "goal": "land" }));
    fly(&mut engine, &|f| f.state.landed);
    let state = describe(&mut engine.world, Some(id)).unwrap();
    println!("{state}");
}

#[test]
fn a_path_received_early_waits_for_its_start() {
    let mut engine = engine();
    engine.world.insert_resource(SpaceRules {
        share: Some(|_, _, _| {}),
        ..SpaceRules::default()
    });
    let id = ship(&mut engine, "shuttle", None);
    engine.run_ticks(20);
    let entity = find_entity(&mut engine.world, id).unwrap();
    let mut path = engine.world.get::<SpaceTrack>(entity).unwrap().clone();
    let clock = *engine
        .world
        .query::<&SpaceClock>()
        .single(&engine.world)
        .unwrap();
    follow_tracks(&mut engine.world, clock.tick);
    let ground = at(&mut engine, id).position().y;

    // Le décollage arrive quatre ticks avant l'instant montré, qui a toujours du retard.
    path.time = clock.at(clock.tick + 4.0);
    path.landed = false;
    let up = path.motion.position.normalize();
    path.push = up * 40.0;
    engine.world.entity_mut(entity).insert(path);
    for step in 0..4 {
        follow_tracks(&mut engine.world, clock.tick + f64::from(step));
        let height = at(&mut engine, id).position().y - ground;
        assert!(height.abs() < 1e-3, "tick {step} : {height} m");
    }
    follow_tracks(&mut engine.world, clock.tick + 14.0);
    let height = at(&mut engine, id).position().y - ground;
    assert!((2.0..5.0).contains(&height), "{height} m");
}
