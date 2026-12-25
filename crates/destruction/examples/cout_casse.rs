//! Coût de la casse (phase 204) : une vitre, une planche et un mur frappés au même tick.
//!
//! `cargo run --release -p se_destruction --example cout_casse`

use std::time::Instant;

use se_core::Engine;
use se_destruction::{HitRequest, ObjectKind, ObjectRequest, Pattern, Rubble, hit, object_command};

fn main() -> Result<(), String> {
    for turn in 0..3 {
        let mut engine = Engine::new(20.0).map_err(|e| e.to_string())?;
        let registry = &mut engine.registry;
        se_physics::register_physics3d_components(registry).map_err(|e| e.to_string())?;
        se_destruction::register_destruction_components(registry).map_err(|e| e.to_string())?;
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        engine.world.spawn((
            se_ecs::Transform3d::from_xyz(0.0, -0.5, 0.0),
            se_physics::Collider3d::new(se_physics::ColliderShape3d::Box {
                half_extents: glam::Vec3::new(40.0, 0.5, 40.0),
            }),
        ));
        let mut ids = Vec::new();
        for (kind, material, x, size) in [
            (ObjectKind::Pane, "glass", -3.0, [1.2, 1.4, 0.006]),
            (ObjectKind::Floor, "pine", 0.0, [1.5, 0.03, 0.2]),
            (ObjectKind::Wall, "brick", 4.0, [3.0, 2.2, 0.2]),
        ] {
            let plan = object_command(
                &mut engine.world,
                &engine.registry.clone(),
                ObjectRequest {
                    kind: Some(kind),
                    material: Some(material.to_owned()),
                    position: Some([x, 0.4, 0.0]),
                    size: Some(size),
                    ..ObjectRequest::default()
                },
            )?;
            plan.command
                .apply_forward(&mut engine.world, &engine.registry)
                .map_err(|e| e.to_string())?;
            ids.push(plan.id);
        }
        let tick = |engine: &mut Engine| {
            let start = Instant::now();
            engine.run_ticks(1);
            start.elapsed().as_secs_f64() * 1e3
        };
        let mut quiet: Vec<f64> = (0..60).map(|_| tick(&mut engine)).collect();
        for (id, mass) in ids.iter().zip([1.0, 20.0, 200.0]) {
            let blow = HitRequest {
                id: Some(*id),
                mass: Some(mass),
                speed: Some(15.0),
                ..HitRequest::default()
            };
            let out = hit(&mut engine.world, &blow)?;
            assert!(out["breaks"] == true, "{out}");
        }
        let mut broken = vec![tick(&mut engine)];
        let stats = (engine.world.get_resource::<se_physics::Physics3d>())
            .map(se_physics::Physics3d::stats)
            .unwrap_or_default();
        broken.extend((1..400).map(|_| tick(&mut engine)));
        let rest = &broken[360..];
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let worst = broken.iter().copied().fold(0.0, f64::max);
        let when = broken.iter().position(|t| *t == worst).unwrap_or(0);
        quiet.sort_by(f64::total_cmp);
        println!(
            "passage {turn} : avant {:.3} ms, tick de la casse {:.2} ms, pire {worst:.2} ms \
             (tick {when}), deux secondes de chute {:.2} ms, au repos {:.3} ms",
            quiet[30],
            broken[0],
            mean(&broken[..40]),
            mean(rest)
        );
        println!(
            "  dont pas de physique à la casse : {:.2} ms, {} sous-pas, {} fil(s)",
            stats.step_ms, stats.substeps, stats.threads
        );
        if turn == 2 {
            println!("premiers ticks : {:.2?}", &broken[..30]);
            for rubble in engine.world.query::<&Rubble>().iter(&engine.world) {
                let start = Instant::now();
                let pattern = Pattern::new(rubble);
                let ms = start.elapsed().as_secs_f64() * 1e3;
                println!(
                    "découpe seule : {} morceaux en {ms:.2} ms",
                    pattern.shards.len()
                );
            }
        }
    }
    Ok(())
}
