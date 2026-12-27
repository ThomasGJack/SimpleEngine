//! Vie d'un arbre (phase 178) : une phrase, des coups, la chute, les bûches, la repousse.

#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_core::Engine;
use se_ecs::{EntityId, Model3d, Transform3d, find_entity};
use se_gameplay::{GameEvents, GameplayConfig, GrownTree, TreeStage, call_direct};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};
use serde_json::{Value, json};

fn world() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
    let errors = se_gameplay::install(&mut engine, GameplayConfig::new("absent")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let mut ground = Transform3d::IDENTITY;
    ground.translation = Vec3::new(0.0, -0.5, 0.0);
    let floor = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(200.0, 0.5, 200.0),
    });
    let fixed = RigidBody3d::new(BodyKind::Fixed);
    engine
        .world
        .spawn((ground, floor, fixed, EntityId(900_000)));
    engine
}

fn call(engine: &mut Engine, name: &str, args: Value) -> Value {
    let registry = engine.registry.clone();
    call_direct(&mut engine.world, &registry, name, &args)
        .unwrap_or_else(|e| panic!("{name} {args} : {e}"))
}

fn tree(engine: &mut Engine, id: u64) -> GrownTree {
    let entity = find_entity(&mut engine.world, EntityId(id)).unwrap();
    engine.world.get::<GrownTree>(entity).unwrap().clone()
}

fn place(engine: &mut Engine, id: u64) -> Transform3d {
    let entity = find_entity(&mut engine.world, EntityId(id)).unwrap();
    *engine.world.get::<Transform3d>(entity).unwrap()
}

fn steps(engine: &mut Engine, count: usize) {
    for _ in 0..count {
        engine.tick();
    }
}

/// Frappe jusqu'à la chute, attend le sol ; renvoie la partie tombée.
fn chop(engine: &mut Engine, id: u64) -> u64 {
    for _ in 0..60 {
        let hit = call(
            engine,
            "trees.strike",
            json!({ "entity": id, "x": 3.0, "z": 0.0 }),
        );
        if let Some(piece) = hit["piece"].as_u64() {
            return piece;
        }
    }
    panic!("l'arbre tient encore après 60 coups");
}

#[test]
fn a_tree_is_struck_falls_is_sawn_and_grows_back() {
    let mut engine = world();
    let grown = call(
        &mut engine,
        "trees.grow",
        json!({ "phrase": "un sapin enneigé de 30 ans", "seed": 4 }),
    );
    let id = grown["entity"].as_u64().unwrap();
    let height = grown["height"].as_f64().unwrap() as f32;
    let first = call(
        &mut engine,
        "trees.strike",
        json!({ "entity": id, "x": 3.0, "z": 0.0 }),
    );
    assert!(first["cut"].as_f64().unwrap() > 0.0, "{first}");
    assert_eq!(
        tree(&mut engine, id).recipe.snow,
        0.0,
        "la neige tombe au premier coup"
    );
    let entity = find_entity(&mut engine.world, EntityId(id)).unwrap();
    let model = engine.world.get::<Model3d>(entity).unwrap().model.clone();
    assert!(model.contains("notched"), "{model}");

    let top = chop(&mut engine, id);
    assert_eq!(tree(&mut engine, id).stage, TreeStage::Stump);
    let mut slowest = 0;
    for tick in 0..900 {
        engine.tick();
        slowest = tick;
        if tree(&mut engine, top).stage == TreeStage::Lying {
            break;
        }
    }
    let down = place(&mut engine, top);
    let up = down.quat() * Vec3::Y;
    println!(
        "couché après {slowest} ticks, à {:?}, tige {up:?}, hauteur {height}",
        down.translation
    );
    assert_eq!(tree(&mut engine, top).stage, TreeStage::Lying);
    assert!(up.y.abs() < 0.35, "couché : {up:?}");
    assert!(up.x > 0.8, "il tombe du côté frappé (+X) : {up:?}");
    assert!(
        down.translation.length() < height * 0.3,
        "{:?}",
        down.translation
    );

    let sawn = call(
        &mut engine,
        "trees.saw",
        json!({ "entity": top, "all": true }),
    );
    let logs = sawn["logs"].as_array().unwrap().clone();
    assert!(logs.len() >= 2, "{sawn}");
    assert_eq!(sawn["left"], json!(false));
    steps(&mut engine, 60);
    for log in &logs {
        let at = place(&mut engine, log.as_u64().unwrap()).translation;
        assert!(at.y > -0.2 && at.y < 1.5, "bûche posée : {at:?}");
    }
    let split = call(&mut engine, "trees.strike", json!({ "entity": logs[0] }));
    assert!(split["wood"].as_u64().unwrap() > 0, "{split}");

    let wait = se_tree::tree("fir").unwrap().regrow_ticks;
    steps(&mut engine, wait as usize + 40);
    let young = tree(&mut engine, id);
    assert_eq!(young.stage, TreeStage::Standing);
    assert!(young.recipe.age < 10.0, "{}", young.recipe.age);
    steps(&mut engine, wait as usize + 80);
    let again = tree(&mut engine, id);
    assert_eq!((again.recipe.age, again.regrow_to), (30.0, None));
    let events = engine.world.resource::<GameEvents>();
    let seen: Vec<&str> = events.since(0).map(|e| e.kind.as_str()).collect();
    for kind in [
        "tree_snow",
        "tree_felled",
        "tree_landed",
        "tree_sawn",
        "tree_wood",
        "tree_regrown",
    ] {
        assert!(seen.contains(&kind), "{kind} absent de {seen:?}");
    }
}

/// Deux serveurs qui reçoivent les mêmes coups posent l'arbre au même endroit.
#[test]
fn the_fall_is_the_same_every_time() {
    let fall = || {
        let mut engine = world();
        let grown = call(
            &mut engine,
            "trees.grow",
            json!({ "phrase": "un bouleau", "x": 5.0 }),
        );
        let id = grown["entity"].as_u64().unwrap();
        let top = chop(&mut engine, id);
        steps(&mut engine, 200);
        place(&mut engine, top)
    };
    assert_eq!(fall(), fall());
}

/// N'importe quel modèle d'arbre se coupe, sans composant ni réglage.
#[test]
fn a_bare_tree_model_can_be_cut() {
    let mut engine = world();
    let at = Transform3d::from_xyz(10.0, 0.0, 0.0);
    engine
        .world
        .spawn((Model3d::new("@pousse:un vieil érable"), at, EntityId(77)));
    let hit = call(&mut engine, "trees.strike", json!({ "x": 11.0, "z": 0.0 }));
    assert_eq!(hit["entity"], json!(77));
    let top = chop(&mut engine, 77);
    steps(&mut engine, 5);
    assert_eq!(tree(&mut engine, top).stage, TreeStage::Falling);
}
