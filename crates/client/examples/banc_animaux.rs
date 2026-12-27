//! Banc de la phase 199 : cent animaux proches, une nuée de cinq mille, mille animaux au serveur.
//! `cargo run --release -p client --example banc_animaux`

#![allow(clippy::print_stdout)]

use std::time::Instant;

use client::flock_view::FlockViews;
use glam::{DVec3, Vec3};
use se_anim::beast::step_beasts;
use se_ecs::entity::Entity;
use se_ecs::{Flock, HerdMember, Transform3d};
use se_render::ModelId;
use serde_json::json;

/// Moyenne et pire moment (ms) de `rounds` appels.
fn time(rounds: u32, mut work: impl FnMut(u32)) -> (f64, f64) {
    let (mut sum, mut worst) = (0.0, 0.0f64);
    for i in 0..rounds {
        let start = Instant::now();
        work(i);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        sum += ms;
        worst = worst.max(ms);
    }
    (sum / f64::from(rounds), worst)
}

fn line(what: &str, (mean, worst): (f64, f64), goal: f64) {
    let verdict = if mean < goal { "tenu" } else { "MANQUÉ" };
    println!("{what} : {mean:.3} ms en moyenne, {worst:.3} au pire (but {goal} ms, {verdict})");
}

fn main() -> anyhow::Result<()> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/resources");
    let mut engine = se_core::Engine::new(20.0)?;
    se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default())?;
    se_anim::install_anim(&mut engine, assets.join(".."), true)?;
    se_gameplay::install(&mut engine, se_gameplay::GameplayConfig::new(assets))?;
    let floor = json!({
        "Transform3d": {"translation": [0, -0.5, 0]},
        "Collider3d": {"shape": {"box": {"half_extents": [2000, 0.5, 2000]}}}
    });
    let spawn = |engine: &mut se_core::Engine, components: &serde_json::Value| {
        let mut entity = engine.world.spawn_empty();
        for (name, value) in components.as_object().into_iter().flatten() {
            engine.registry.insert(&mut entity, name, value.clone())?;
        }
        let entity = entity.id();
        se_ecs::ensure_id(&mut engine.world, entity);
        anyhow::Ok(entity)
    };
    spawn(&mut engine, &floor)?;
    for i in 0..17 {
        let (x, z) = (
            f64::from(i % 5) * 40.0 - 80.0,
            f64::from(i / 5) * 40.0 - 80.0,
        );
        let herd = json!({
            "Transform3d": {"translation": [x, 0, z]},
            "Herd": {"species": "deer", "ages": [0, 60], "home": [x, z], "range": 10, "seed": i}
        });
        spawn(&mut engine, &herd)?;
    }
    engine.run_ticks(60);
    let mut members = engine.world.query::<(Entity, &HerdMember, &Transform3d)>();
    let all: Vec<(Entity, Transform3d)> = members
        .iter(&engine.world)
        .map(|(e, _, t)| (e, *t))
        .collect();
    println!("{} animaux visibles au serveur", all.len());
    let tick = time(200, |_| {
        if let Some(mut tick) = engine.world.get_resource_mut::<se_core::Tick>() {
            tick.0 += 1;
        }
        se_gameplay::herd_members_system(&mut engine.world);
    });
    line("mille animaux, un tick", tick, 1.0);

    let near: Vec<(Entity, Transform3d)> = all.into_iter().take(100).collect();
    let image = time(300, |i| {
        // Au trot : tous les pieds cherchent le sol.
        let now = f64::from(i) / 60.0;
        let shown: Vec<(Entity, Transform3d)> = (near.iter())
            .map(|(e, t)| {
                let mut t = *t;
                t.translation.z -= (now * 3.0) as f32;
                (*e, t)
            })
            .collect();
        step_beasts(&mut engine.world, &shown, None, now);
        std::hint::black_box(se_anim::entity_palettes(&engine.world, &shown, 0.0));
    });
    line("cent animaux proches, une image", image, 1.5);

    for (species, count) in [("starling", 5000), ("sardine", 5000)] {
        let mut world = se_ecs::world::World::new();
        world.spawn((
            Flock {
                species: species.to_owned(),
                count,
                radius: 90.0,
                seed: 1,
                hunted: true,
            },
            Transform3d::default(),
        ));
        let (mut views, mut out) = (FlockViews::default(), Vec::new());
        let mut load = |_: &str| anyhow::Ok(ModelId(0));
        let eye = (Vec3::ZERO, DVec3::ZERO);
        views.draw(&mut world, eye, 0.0, &mut load, &mut out)?;
        let cost = time(1200, |i| {
            out.clear();
            let now = f64::from(i) / 60.0;
            if let Err(e) = views.draw(&mut world, eye, now, &mut load, &mut out) {
                println!("{e}");
            }
        });
        line(&format!("cinq mille {species}, une image"), cost, 0.5);
    }
    Ok(())
}
