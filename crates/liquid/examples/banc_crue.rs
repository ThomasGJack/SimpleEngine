//! Ce que coûte une rivière d'un kilomètre en crue (phase 197) :
//! `cargo run --release -p se_liquid --example banc_crue`.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::Instant;

use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{LiquidFlow, LiquidSource, LiquidSurge, Transform3d};
use se_liquid::{FlowField, install_liquids, river_pieces};
use se_physics::Physics3dConfig;
use se_terrain::{Terrain, TerrainComponent, install_terrain_solids};

fn world(dir: &Path, terrain: &Terrain) -> Engine {
    terrain.save(&dir.join("t.seterrain")).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    install_terrain_solids(&mut engine, dir.to_owned()).unwrap();
    install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    let land = TerrainComponent {
        path: "t.seterrain".to_owned(),
        chunk_size: 64.0,
        lod: 0,
    };
    engine.world.spawn(land);
    engine
}

/// Pays d'une phrase, sa rivière calculée en jeu, avec sa source.
fn country(dir: &Path) -> (Engine, Entity, Entity, f32) {
    let mut recipe =
        se_terrain::recipe_from_text("une rivière qui descend de la montagne à la mer").recipe;
    recipe.seed = 3;
    let mut terrain = recipe.generate().unwrap();
    terrain.make_live(2.0).unwrap();
    let mut engine = world(dir, &terrain);
    let mut made = Vec::new();
    for (_, parts) in river_pieces(&terrain).unwrap() {
        let read = |key: &str| parts.get(key).cloned();
        let place: Transform3d = serde_json::from_value(read("Transform3d").unwrap()).unwrap();
        let mut entity = engine.world.spawn(place);
        if let Some(flow) = read("LiquidFlow") {
            entity.insert(serde_json::from_value::<LiquidFlow>(flow).unwrap());
        }
        if let Some(source) = read("LiquidSource") {
            entity.insert(serde_json::from_value::<LiquidSource>(source).unwrap());
        }
        made.push(entity.id());
    }
    let peak = terrain.rivers().unwrap().main().flow * 3.0;
    (engine, made[0], made[1], peak)
}

fn main() {
    let dir = std::env::temp_dir().join(format!("se_banc_crue_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut engine, flow, source, peak) = country(&dir);
    (0..400).for_each(|_| engine.tick());
    engine
        .world
        .entity_mut(source)
        .insert(LiquidSurge::new(peak));
    (0..800).for_each(|_| engine.tick());
    let mut each: Vec<f64> = (0..400)
        .map(|_| {
            let start = Instant::now();
            engine.tick();
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let mean = each.iter().sum::<f64>() / each.len() as f64;
    each.sort_by(f64::total_cmp);
    println!(
        "tick : {mean:.3} ms en moyenne, {:.3} une fois sur deux, 95 % sous {:.3}, au plus {:.3}",
        each[200], each[380], each[399]
    );
    let grid = engine.world.get::<FlowField>(flow).unwrap().grid();
    println!(
        "{:.0} m³ d'eau, empreinte {:x}",
        grid.volume(),
        grid.fingerprint()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
