//! Phase 203 : prix de la foule serrée. 2 000 personnes, dont environ 300 au contact devant
//! une porte ; les autres marchent dans la salle. Objectif sur le PC fixe : 3 ms par tick.
//!
//! `cargo run --release -p se_nav --example banc_foule_reelle [-- personnes]`

use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::assign_ids;
use se_core::Engine;
use se_ecs::Transform3d;
use se_nav::{
    CrowdSettings, NavConfig, NavObstacle, NavPress, ObstacleShape, PressWorld, Rng,
    build_nav_world, install_nav,
};

fn main() -> anyhow::Result<()> {
    let total: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(2000);
    let mut engine = Engine::new(20.0)?;
    install_nav(&mut engine)?;
    let config = NavConfig {
        min: [-60.0, -60.0],
        max: [60.0, 60.0],
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default())?;
    // Un mur percé d'une porte de 1 m : 300 personnes s'y pressent.
    for (x, half) in [(-25.25, 24.75), (25.25, 24.75)] {
        engine.world.spawn((
            Transform3d {
                translation: Vec3::new(x, 0.0, -20.0),
                ..Transform3d::default()
            },
            NavObstacle {
                shape: ObstacleShape::Box {
                    half_extents: [half, 0.2],
                },
                height: 0.0,
            },
        ));
    }
    let mut rng = Rng::new(203);
    for i in 0..total {
        let pressed = i < 300 * total / 2000;
        let (at, goal) = if pressed {
            (
                Vec2::new(rng.range(-6.0, 6.0), rng.range(-19.0, -10.0)),
                Vec3::new(0.0, 0.0, -50.0),
            )
        } else {
            (
                Vec2::new(rng.range(-55.0, 55.0), rng.range(5.0, 55.0)),
                // Chacun son but : ils se croisent sans s'entasser.
                Vec3::new(rng.range(-55.0, 55.0), 0.0, rng.range(5.0, 55.0)),
            )
        };
        engine.world.spawn((
            Transform3d {
                translation: Vec3::new(at.x, 0.0, at.y),
                ..Transform3d::default()
            },
            NavPress {
                speed: rng.range(1.1, 1.6),
                hurry: if pressed { 1.0 } else { 0.0 },
                goal: Some(goal),
                ..NavPress::default()
            },
        ));
    }
    assign_ids(&mut engine.world, &engine.registry);
    // Mise en place : la porte se remplit et les distances se calculent.
    for _ in 0..200 {
        engine.tick();
    }
    let mut times: Vec<f32> = Vec::new();
    let started = Instant::now();
    for _ in 0..200 {
        engine.tick();
        times.push(engine.world.resource::<PressWorld>().last_step_ms);
    }
    let whole = started.elapsed().as_secs_f32() * 1000.0 / 200.0;
    times.sort_by(f32::total_cmp);
    let mut people = engine.world.query::<&NavPress>();
    let touching = people
        .iter(&engine.world)
        .filter(|p| p.force > 20.0)
        .count();
    println!(
        "{total} personnes, {touching} au contact : {:.2} ms par tick (médiane), {:.2} au 95e centile, {:.2} au pire ; moteur entier {whole:.2}",
        times[100], times[190], times[199]
    );
    Ok(())
}
