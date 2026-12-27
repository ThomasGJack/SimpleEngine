//! Coût des gestes du corps (phase 202) : des personnages qui grimpent, nagent et portent, à côté
//! des mêmes qui marchent.
//!
//! `cargo run --release -p se_anim --example banc_gestes [-- <personnages>]` ; affiche la médiane
//! et le pire du temps d'un tick de 50 ms (serveur : appuis, eau, effort) et d'une image à
//! 60 images par seconde (corps, mains et pieds sur leurs prises).

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use se_core::Engine;
use se_ecs::{Gesture, GestureKind, Model3d, Transform3d};
use se_physics::{
    Burden, CharacterConfig, CharacterController, CharacterInput, CharacterMotion, CharacterWater,
    Climbable, Collider3d, ColliderShape3d, Physics3d, Physics3dConfig,
};

/// `rate` ticks par seconde ; `shown` : les corps sont animés.
fn scene(count: usize, acts: bool, rate: f64, shown: bool) -> Engine {
    let mut engine = Engine::new(rate).unwrap();
    se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
    if shown {
        let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        se_anim::install_anim(&mut engine, assets, true).unwrap();
    }
    let world = &mut engine.world;
    let mut solid = |at: Vec3, half_extents: Vec3| {
        world
            .spawn((
                Transform3d::from_xyz(at.x, at.y, at.z),
                Collider3d::new(ColliderShape3d::Box { half_extents }),
            ))
            .id()
    };
    solid(Vec3::new(0.0, -0.5, 0.0), Vec3::new(400.0, 0.5, 400.0));
    let wall = solid(Vec3::new(0.0, 100.0, -101.0), Vec3::new(200.0, 100.0, 1.0));
    world.entity_mut(wall).insert(Climbable::default());
    let mut physics = Physics3d::default();
    // Un lac de 5 m d'eau au-dessus du sol, au sud.
    physics.set_waters(Some(Arc::new(|p: Vec3| {
        (p.z > 100.0 && p.y < 5.0).then_some(CharacterWater {
            surface: 5.0,
            velocity: Vec3::ZERO,
            density: 1000.0,
        })
    })));
    world.insert_resource(physics);
    for i in 0..count {
        let x = (i as f32 - count as f32 * 0.5) * 1.5;
        let ahead = Vec3::NEG_Z * 1.4;
        let (at, jump, load) = match (acts, i % 3) {
            (true, 0) => (Vec3::new(x, 0.0, -99.5), true, 0.0),
            (true, 1) => (Vec3::new(x, 3.5, 300.0), false, 0.0),
            (true, _) => (Vec3::new(x, 0.0, 60.0), false, 20.0),
            _ => (Vec3::new(x, 0.0, 60.0), false, 0.0),
        };
        let mut who = world.spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            Model3d::new("models/corps_reference.glb"),
            se_anim::stride::Stride::default(),
            CharacterController {
                config: CharacterConfig {
                    motion: CharacterMotion::Realistic,
                    ..CharacterConfig::default()
                },
                input: CharacterInput {
                    wish: ahead,
                    jump,
                    ..CharacterInput::default()
                },
                ..CharacterController::default()
            },
        ));
        if load > 0.0 {
            who.insert(Burden {
                mass: load,
                volume: 40.0,
                ahead: -0.2,
                ..Burden::default()
            });
        }
    }
    engine
}

/// Médiane et pire de `ticks` ticks (ms).
fn measure(engine: &mut Engine, ticks: usize) -> (f64, f64) {
    let mut times: Vec<f64> = (0..ticks)
        .map(|_| {
            let begin = Instant::now();
            engine.tick();
            begin.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    (times[ticks / 2], times[ticks - 1])
}

fn main() {
    let count = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(50);
    let mut found = Vec::new();
    for (shown, rate) in [(false, 20.0), (true, 60.0)] {
        for acts in [false, true] {
            let mut engine = scene(count, acts, rate, shown);
            measure(&mut engine, (rate * 3.0) as usize);
            if shown {
                // L'image seule : la physique du corps appartient au tick.
                let who: Vec<_> = engine
                    .world
                    .query_filtered::<se_ecs::entity::Entity, se_ecs::query::With<CharacterController>>()
                    .iter(&engine.world)
                    .collect();
                for e in who {
                    engine.world.entity_mut(e).remove::<CharacterController>();
                }
            }
            found.push(measure(&mut engine, 300));
            if acts {
                let mut climbs = 0;
                let mut swims = 0;
                for g in engine.world.query::<&Gesture>().iter(&engine.world) {
                    climbs += usize::from(g.kind == GestureKind::ClimbWall);
                    swims += usize::from(g.kind == GestureKind::Crawl);
                }
                println!("{count} personnages, dont {climbs} grimpent et {swims} nagent");
            }
        }
    }
    println!("                    marche seule       gestes      (ms : médiane, pire)");
    for (name, pair) in ["un tick (20 Hz)", "une image (60 Hz)"]
        .iter()
        .zip(found.chunks(2))
    {
        println!(
            "{name:18}{:8.3}{:8.3}  {:8.3}{:8.3}",
            pair[0].0, pair[0].1, pair[1].0, pair[1].1
        );
    }
}
