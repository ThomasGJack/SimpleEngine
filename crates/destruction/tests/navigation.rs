//! Débris et navigation : un tas barre le passage, un trou dans un mur l'ouvre, déblayer le
//! rend.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use se_command::{Command, CommandHistory, CommandSource, EntityId};
use se_core::Engine;
use se_destruction::structure::build::{ClearRequest, clear_command};
use se_destruction::{Anchors, Breakable, Impact, RubbleShards, Ruins};
use se_ecs::{RealMaterial, Transform3d};
use se_nav::{CrowdSettings, NavConfig, NavWorld, build_nav_world, install_nav};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};

fn block(e: &mut Engine, id: u64, at: Vec3, half: Vec3) -> Entity {
    e.world
        .spawn((
            EntityId(id),
            Transform3d::from_xyz(at.x, at.y, at.z),
            Collider3d::new(ColliderShape3d::Box { half_extents: half }),
        ))
        .id()
}

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_destruction::install_physics_with_destruction(&mut e, Physics3dConfig::default());
    install_nav(&mut e).unwrap();
    block(
        &mut e,
        1,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(20.0, 0.5, 20.0),
    );
    e
}

fn map(e: &mut Engine) {
    let config = NavConfig {
        cell_size: 0.2,
        agent_radius: 0.25,
        min: [-4.0, -4.0],
        max: [4.0, 4.0],
        ..NavConfig::default()
    };
    build_nav_world(&mut e.world, config, CrowdSettings::default()).unwrap();
}

/// On passe du sud au nord en restant au sol.
fn open(e: &Engine) -> bool {
    let mesh = &e.world.resource::<NavWorld>().mesh;
    mesh.find_path(Vec2::new(0.0, -3.0), Vec2::new(0.0, 3.0))
        .is_ok()
}

fn clear(e: &mut Engine) {
    let (plan, count) = clear_command(&mut e.world, &ClearRequest::default()).unwrap();
    assert!(count > 0);
    let mut history = CommandHistory::default();
    let command: Command = plan.command;
    history
        .execute(&mut e.world, &e.registry, CommandSource::Editor, command)
        .unwrap();
    e.run_ticks(20);
}

fn brittle(e: &mut Engine, entity: Entity, matter: &str, breakable: Breakable) {
    let matter = serde_json::from_value::<RealMaterial>(serde_json::json!({ "material": matter }));
    e.world
        .entity_mut(entity)
        .insert((matter.unwrap(), breakable));
}

#[test]
fn a_fallen_block_bars_the_way_until_it_is_cleared() {
    let mut e = engine();
    for (id, x) in [(2, -2.5), (3, 2.5)] {
        block(&mut e, id, Vec3::new(x, 1.5, 0.0), Vec3::new(1.7, 1.5, 0.3));
    }
    let slab = block(
        &mut e,
        4,
        Vec3::new(0.0, 4.0, 0.0),
        Vec3::new(0.7, 0.8, 0.5),
    );
    let loose = Breakable {
        pieces: Some(8),
        anchors: Anchors::None,
        ..Breakable::default()
    };
    brittle(&mut e, slab, "concrete", loose);
    map(&mut e);
    e.run_ticks(20);
    assert!(open(&e), "le passage est libre sous le bloc");
    let blow = Impact {
        point: Vec3::new(0.0, 4.8, 0.0),
        direction: Vec3::NEG_Y,
        speed: 40.0,
        mass: 200.0,
        radius: 0.3,
        young: 2e11,
    };
    e.world.resource_mut::<Ruins>().strike(slab, None, blow);
    e.run_ticks(200);
    let shards = e.world.get::<RubbleShards>(slab).unwrap();
    assert_eq!(shards.loose.len(), 8);
    assert!(!open(&e), "le tas ne barre pas le passage");
    // Reconstruire le navmesh n'oublie pas le tas.
    map(&mut e);
    assert!(!open(&e));
    clear(&mut e);
    assert!(open(&e), "déblayer ne rouvre pas le passage");
}

#[test]
fn a_hole_in_a_wall_opens_a_way() {
    let mut e = engine();
    let wall = block(
        &mut e,
        2,
        Vec3::new(0.0, 1.25, 0.0),
        Vec3::new(4.5, 1.25, 0.1),
    );
    let bricks = Breakable {
        pieces: Some(120),
        ..Breakable::default()
    };
    brittle(&mut e, wall, "brick", bricks);
    map(&mut e);
    e.run_ticks(20);
    assert!(!open(&e), "le mur entier ne barre pas le passage");
    let ram = Impact {
        point: Vec3::new(0.0, 0.9, -0.1),
        direction: Vec3::Z,
        speed: 12.0,
        mass: 1500.0,
        radius: 0.8,
        young: 2e11,
    };
    e.world.resource_mut::<Ruins>().strike(wall, None, ram);
    e.run_ticks(200);
    let shards = e.world.get::<RubbleShards>(wall).unwrap();
    let held = 120 - shards.loose.len() - shards.gone.len();
    assert!(
        held > 30,
        "le mur entier est tombé : {held} morceaux tiennent"
    );
    clear(&mut e);
    assert!(open(&e), "le trou n'ouvre pas de passage");
}
