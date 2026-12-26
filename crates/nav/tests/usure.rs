//! Phase 197 : les chemins suivent le sol du jour, que l'eau creuse ou rebâtit.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::Vec2;
use se_ecs::world::World;
use se_nav::{CrowdSettings, NavConfig, NavMesh, NavWorld, nav_sync_obstacles};
use se_terrain::{Terrain, TerrainWear};

#[test]
fn a_bank_washed_away_closes_the_path_and_a_bar_opens_it_again() {
    let size = Vec2::new(64.0, 64.0);
    let mut land = Terrain::flat("gué", size, 1.0, 1.0).unwrap();
    land.water_level = 0.0;
    let origin = land.heights.origin();
    let config = NavConfig {
        min: origin.to_array(),
        max: (origin + size).to_array(),
        ..NavConfig::default()
    };
    let mesh = NavMesh::build(config, Arc::new(land), []).unwrap();
    let mut world = World::new();
    world.insert_resource(NavWorld::new(mesh, CrowdSettings::default()));
    let middle = origin + size * 0.5;
    let (from, to) = (middle - Vec2::new(20.0, 0.0), middle + Vec2::new(20.0, 0.0));
    let look = |world: &mut World| {
        for _ in 0..40 {
            nav_sync_obstacles(world);
        }
        world
            .resource::<NavWorld>()
            .mesh
            .find_path(from, to)
            .is_ok()
    };
    assert!(look(&mut world));
    // L'eau prend tout le travers du terrain, sur deux mètres de fond.
    let mut wear = TerrainWear::new(1.0, origin);
    for j in 0..=64 {
        for i in 28..36 {
            wear.raise(i, j, -3.0);
        }
    }
    let land = world.spawn(wear.clone()).id();
    assert!(!look(&mut world), "on ne marche plus où la berge a disparu");
    // Un banc se dépose : on repasse là, et seulement là.
    for j in 38..46 {
        for i in 28..36 {
            wear.raise(i, j, 2.6);
        }
    }
    world.entity_mut(land).insert(wear);
    assert!(look(&mut world), "le banc est un gué");
    let nav = world.resource::<NavWorld>();
    let route = nav.mesh.find_path(from, to).unwrap();
    let bar = origin.y + 38.0..origin.y + 46.0;
    let crossing = |p: &&Vec2| (p.x - middle.x).abs() < 6.0;
    assert!(
        route
            .points
            .iter()
            .filter(crossing)
            .all(|p| bar.contains(&p.y))
    );
    assert!(!nav.mesh.is_walkable(middle - Vec2::new(0.0, 10.0)));
}
