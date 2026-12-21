//! Agents dans l'ECS : chemins, flow fields, obstacles dynamiques, déterminisme.

#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3};
use se_command::{Command, CommandHistory, CommandSource, EntityId};
use se_core::Engine;
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{
    CrowdSettings, NavAgent, NavConfig, NavMode, NavWander, NavWorld, Rng, build_nav_world,
    install_nav,
};
use serde_json::{Value, json};

fn create(engine: &mut Engine, history: &mut CommandHistory, components: Value) -> u64 {
    let components: SerializedComponents = serde_json::from_value(components).unwrap();
    let out = history
        .execute(
            &mut engine.world,
            &engine.registry,
            CommandSource::Engine,
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )
        .unwrap();
    out.entity.unwrap().0
}

/// Deux blocs de bâtiments séparés par une rue (x de 46 à 54).
const BLOCKS: [([f32; 2], [f32; 2]); 4] = [
    ([25.0, 25.0], [20.0, 20.0]),
    ([75.0, 25.0], [20.0, 20.0]),
    ([25.0, 75.0], [20.0, 20.0]),
    ([75.0, 75.0], [20.0, 20.0]),
];

fn world() -> (Engine, CommandHistory) {
    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    let mut history = CommandHistory::default();
    for (c, h) in BLOCKS {
        create(
            &mut engine,
            &mut history,
            json!({"Transform3d": {"translation": [c[0], 0, c[1]]},
                   "NavObstacle": {"shape": {"box": {"half_extents": h}}}}),
        );
    }
    let config = NavConfig {
        min: [0.0, 0.0],
        max: [100.0, 100.0],
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    (engine, history)
}

fn inside_block(p: Vec3) -> bool {
    BLOCKS
        .iter()
        .any(|(c, h)| (p.x - c[0]).abs() < h[0] && (p.z - c[1]).abs() < h[1])
}

fn spawn_crowd(engine: &mut Engine, history: &mut CommandHistory, n: usize) {
    let corners = [
        [4.0, 4.0],
        [96.0, 4.0],
        [4.0, 96.0],
        [96.0, 96.0],
        [50.0, 50.0],
    ];
    let targets: Vec<Vec3> = corners.iter().map(|c| Vec3::new(c[0], 0.0, c[1])).collect();
    let mut rng = Rng::new(42);
    for i in 0..n {
        // Départ dans les rues (croix centrale ou bords).
        let along = rng.range(2.0, 98.0);
        let p = if i % 2 == 0 {
            [50.0, along]
        } else {
            [along, 50.0]
        };
        let mode = if i % 2 == 0 {
            NavMode::Path
        } else {
            NavMode::Flow
        };
        let wander = NavWander {
            targets: if mode == NavMode::Flow {
                targets.clone()
            } else {
                Vec::new()
            },
            radius: 60.0,
            rng: Rng::new(i as u64),
            ..NavWander::default()
        };
        create(
            engine,
            history,
            json!({"Transform3d": {"translation": [p[0], 0, p[1]]},
                   "NavAgent": NavAgent { mode, ..NavAgent::default() },
                   "NavWander": wander}),
        );
    }
}

fn positions(engine: &mut Engine) -> Vec<(u64, Vec3)> {
    let mut q = engine.world.query::<(&EntityId, &Transform3d, &NavAgent)>();
    let mut v: Vec<(u64, Vec3)> = q
        .iter(&engine.world)
        .map(|(id, t, _)| (id.0, t.translation))
        .collect();
    v.sort_by_key(|(id, _)| *id);
    v
}

#[test]
fn crowd_walks_streets_reaches_destinations_and_is_deterministic() {
    let run = || {
        let (mut engine, mut history) = world();
        spawn_crowd(&mut engine, &mut history, 60);
        let mut last = positions(&mut engine);
        let mut travelled = 0.0;
        for _ in 0..2400 {
            engine.tick();
            let now = positions(&mut engine);
            for ((_, p), (_, q)) in now.iter().zip(&last) {
                assert!(!inside_block(*p), "PNJ dans un bâtiment : {p}");
                travelled += p.distance(*q);
            }
            last = now;
        }
        println!("distance moyenne parcourue : {:.0} m", travelled / 60.0);
        let stats = engine.world.resource::<NavWorld>().stats;
        let mut q = engine.world.query::<&NavAgent>();
        let with_arrival = q.iter(&engine.world).filter(|a| a.arrivals > 0).count();
        (positions(&mut engine), stats, with_arrival)
    };
    let (a, stats, with_arrival) = run();
    println!("{stats:?} ; {with_arrival}/60 agents arrivés au moins une fois");
    assert!(with_arrival >= 54, "{with_arrival}/60");
    assert!(stats.arrivals >= 100, "{stats:?}");
    let (b, _, _) = run();
    assert_eq!(a, b, "même graine → mêmes positions");
}

#[test]
fn obstacle_added_by_command_cuts_street_and_paths_go_around() {
    let (mut engine, mut history) = world();
    // Un agent descend la rue centrale de (50, 5) vers (50, 95).
    let id = create(
        &mut engine,
        &mut history,
        json!({"Transform3d": {"translation": [50, 0, 5]},
               "NavAgent": {"destination": [50, 0, 95], "speed": 3.0}}),
    );
    engine.run_ticks(20);
    // Barrière qui coupe la rue centrale en z = 30 (entre les blocs du bas).
    create(
        &mut engine,
        &mut history,
        json!({"Transform3d": {"translation": [50, 0, 30]},
               "NavObstacle": {"shape": {"box": {"half_extents": [6, 1]}}}}),
    );
    let mut max_x_offset: f32 = 0.0;
    let mut arrived = false;
    for _ in 0..1500 {
        engine.tick();
        let p = positions(&mut engine)
            .into_iter()
            .find(|(i, _)| *i == id)
            .unwrap()
            .1;
        assert!(
            !inside_block(p) && !((p.x - 50.0).abs() < 6.0 && (p.z - 30.0).abs() < 1.0),
            "{p}"
        );
        max_x_offset = max_x_offset.max((p.x - 50.0).abs());
        let agent = engine
            .world
            .query::<(&EntityId, &NavAgent)>()
            .iter(&engine.world)
            .find(|(i, _)| i.0 == id)
            .unwrap()
            .1
            .clone();
        if agent.arrivals == 1 {
            arrived = true;
            break;
        }
    }
    let stats = engine.world.resource::<NavWorld>().stats;
    assert!(arrived, "l'agent doit contourner : {stats:?}");
    assert!(stats.paths_invalidated >= 1, "{stats:?}");
    // Contournement par la rue transversale (z ≈ 50) : il s'écarte de la rue centrale.
    assert!(max_x_offset > 4.0, "{max_x_offset}");
    // Undo : la barrière disparaît, le navmesh se répare au tick suivant.
    let tiles_before = engine
        .world
        .resource::<NavWorld>()
        .mesh
        .stats()
        .tiles_rebuilt;
    history
        .undo(&mut engine.world, &engine.registry, CommandSource::Engine)
        .unwrap();
    engine.tick();
    let nav = engine.world.resource::<NavWorld>();
    assert!(nav.mesh.stats().tiles_rebuilt > tiles_before);
    assert!(nav.mesh.is_walkable(Vec2::new(50.0, 30.0)));
}

/// Phase 98 : A* et déplacements calculés sur plusieurs fils, appliqués dans l'ordre :
/// mêmes positions au bit près avec 1 fil ou 8.
#[test]
fn parallel_crowd_step_matches_single_thread() {
    let run = |threads: usize| {
        se_core::set_worker_threads(threads);
        let (mut engine, mut history) = world();
        spawn_crowd(&mut engine, &mut history, 700);
        engine.run_ticks(300);
        let stats = engine.world.resource::<NavWorld>().stats;
        (positions(&mut engine), stats.paths_computed, stats.arrivals)
    };
    let single = run(1);
    let parallel = run(8);
    se_core::set_worker_threads(0);
    assert!(single.1 > 100, "chemins calculés : {}", single.1);
    assert_eq!(
        single, parallel,
        "1 fil et 8 fils doivent donner le même monde"
    );
}
