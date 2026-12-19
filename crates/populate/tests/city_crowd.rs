//! Validation phase 28 : une ville générée (~600 m) avec 500 PNJ qui s'y déplacent.
//!
//! Ville → entités (via `Command`) → navmesh automatique → 500 PNJ (moitié A*, moitié flow
//! fields vers les places et carrefours) → 2000 ticks à 20 Hz. Vérifie : aucun PNJ dans un
//! bâtiment, aucun bloqué durablement, destinations atteintes ; mesure le temps par tick
//! (seuil vérifié en release seulement).
//!
//! `cargo test -p se_populate --release --test city_crowd -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::{Command, CommandHistory, CommandSource, EntityId};
use se_core::Engine;
use se_ecs::Transform3d;
use se_nav::{
    CrowdSettings, NavAgent, NavConfig, NavMode, NavWander, NavWorld, Rng, build_nav_world,
    install_nav,
};
use se_populate::{City, CityParams, Landmark, default_kit, register_populate_components};
use serde_json::json;

const AGENTS: usize = 500;
const TICKS: u32 = 2000;

#[test]
#[allow(clippy::too_many_lines)]
fn city_of_600m_with_500_npcs_walking() {
    let kit = default_kit();
    let params = CityParams {
        seed: 28,
        size: [600.0, 600.0],
        ..CityParams::default()
    };
    let started = Instant::now();
    let city = City::generate(&params, &kit).unwrap();
    let entities = city.entities(&kit).unwrap();
    let gen_ms = started.elapsed().as_secs_f32() * 1000.0;
    println!(
        "ville : {} ; {} entités ; {gen_ms:.0} ms",
        city.summary(),
        entities.len()
    );

    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    register_populate_components(&mut engine.registry).unwrap();
    let mut history = CommandHistory::default();
    let started = Instant::now();
    history
        .execute(
            &mut engine.world,
            &engine.registry,
            CommandSource::Engine,
            Command::Batch {
                label: "ville".into(),
                commands: entities
                    .into_iter()
                    .map(|components| Command::CreateEntity {
                        id: None,
                        components,
                        scene_order: None,
                    })
                    .collect(),
            },
        )
        .unwrap();
    println!(
        "entités créées en {:.0} ms",
        started.elapsed().as_secs_f32() * 1000.0
    );

    let b = city.bounds;
    let config = NavConfig {
        min: [b.min.x - 4.0, b.min.y - 4.0],
        max: [b.max.x + 4.0, b.max.y + 4.0],
        ..NavConfig::default()
    };
    let started = Instant::now();
    let nav_stats = build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    println!(
        "navmesh : {nav_stats:?} en {:.0} ms",
        started.elapsed().as_secs_f32() * 1000.0
    );

    // Lieux remarquables (cibles des foules), lus dans l'ECS.
    let targets: Vec<Vec3> = engine
        .world
        .query::<(&Landmark, &Transform3d)>()
        .iter(&engine.world)
        .map(|(_, t)| t.translation)
        .collect();
    assert!(targets.len() >= 8, "{} lieux", targets.len());

    // 500 PNJ sur les rues : moitié chemin A*, moitié flow field.
    let mut rng = Rng::new(500);
    let mut commands = Vec::new();
    for i in 0..AGENTS {
        let p = city.street_point(&mut rng);
        let flow = i % 2 == 1;
        let agent = NavAgent {
            mode: if flow { NavMode::Flow } else { NavMode::Path },
            speed: rng.range(1.2, 1.8),
            ..NavAgent::default()
        };
        let wander = NavWander {
            targets: if flow { targets.clone() } else { Vec::new() },
            radius: 70.0,
            nearest: 3,
            rng: Rng::new(1000 + i as u64),
        };
        let components = [
            ("Name".to_owned(), json!(format!("pnj {i}"))),
            (
                "Transform3d".to_owned(),
                json!({"translation": [p.x, 0.0, p.y]}),
            ),
            ("Model3d".to_owned(), json!({"model": "models/kit/pnj.glb"})),
            ("NavAgent".to_owned(), serde_json::to_value(&agent).unwrap()),
            (
                "NavWander".to_owned(),
                serde_json::to_value(&wander).unwrap(),
            ),
        ]
        .into_iter()
        .collect();
        commands.push(Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        });
    }
    history
        .execute(
            &mut engine.world,
            &engine.registry,
            CommandSource::Engine,
            Command::Batch {
                label: "foule".into(),
                commands,
            },
        )
        .unwrap();

    let buildings = city.building_footprints(&kit);
    let in_building = |p: Vec2| buildings.iter().any(|f| f.contains(p, -0.05));
    let mut max_stuck = 0;
    let mut tick_ms: Vec<f32> = Vec::with_capacity(TICKS as usize);
    let started = Instant::now();
    for tick in 0..TICKS {
        engine.tick();
        tick_ms.push(engine.world.resource::<NavWorld>().stats.last_step_ms);
        if tick % 10 == 9 {
            let mut q = engine.world.query::<(&EntityId, &Transform3d, &NavAgent)>();
            for (id, t, a) in q.iter(&engine.world) {
                let p = Vec2::new(t.translation.x, t.translation.z);
                assert!(
                    !in_building(p),
                    "tick {tick} : PNJ {} dans un bâtiment en {p}",
                    id.0
                );
                max_stuck = max_stuck.max(a.stuck_ticks);
            }
        }
    }
    let total = started.elapsed().as_secs_f32();
    tick_ms.sort_by(f32::total_cmp);
    let mean = tick_ms.iter().sum::<f32>() / tick_ms.len() as f32;
    let p99 = tick_ms[tick_ms.len() * 99 / 100];
    let stats = engine.world.resource::<NavWorld>().stats;
    let mut q = engine.world.query::<&NavAgent>();
    let arrivals: Vec<u32> = q.iter(&engine.world).map(|a| a.arrivals).collect();
    let with_arrival = arrivals.iter().filter(|a| **a > 0).count();
    let flows = engine.world.resource::<NavWorld>().flows.len();
    println!(
        "{TICKS} ticks en {total:.1} s ; pas de foule : moyenne {mean:.2} ms, p99 {p99:.2} ms, max {:.2} ms",
        tick_ms.last().copied().unwrap_or(0.0)
    );
    println!(
        "{stats:?}\n{with_arrival}/{AGENTS} PNJ arrivés au moins une fois ; blocage max {max_stuck} ticks ; {flows} flow fields en cache"
    );
    assert_eq!(stats.agents, AGENTS);
    assert!(with_arrival >= AGENTS * 9 / 10, "{with_arrival}/{AGENTS}");
    assert!(stats.arrivals >= AGENTS as u64, "{stats:?}");
    let give_up = engine.world.resource::<NavWorld>().settings.give_up_ticks;
    assert!(
        max_stuck < give_up,
        "bloqué {max_stuck} ticks (abandon à {give_up})"
    );
    assert!(stats.gave_up <= AGENTS as u64 / 10, "{stats:?}");
    if !cfg!(debug_assertions) {
        // 20 Hz = 50 ms par tick ; la foule doit en prendre une petite part.
        assert!(mean < 5.0, "pas de foule moyen {mean:.2} ms");
        assert!(p99 < 25.0, "pas de foule p99 {p99:.2} ms");
    }
}
