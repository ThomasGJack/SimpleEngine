//! Phase 113 : la chaleur passe d'un objet à l'autre à 100 km du centre comme au centre.
#![allow(clippy::unwrap_used)]

use glam::DVec3;
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Heat, find_entity};
use serde_json::json;

/// Température (K) de dix blocs froids, chacun posé à 1 mm d'un bloc à 600 °C, après 20 s.
fn warmed(origin: DVec3) -> Vec<f32> {
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_heat::install_heat(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    let mut block = |id: u64, at: DVec3, celsius: f32| {
        let at = origin + at;
        se_command::Command::CreateEntity {
            id: Some(EntityId(id)),
            components: [
                ("Transform3d", json!({ "translation": at.to_array() })),
                ("RealMaterial", json!({ "material": "steel" })),
                ("Heat", json!({ "temperature": celsius + 273.15 })),
                (
                    "Collider3d",
                    json!({ "shape": { "box": { "half_extents": [0.05, 0.05, 0.05] } } }),
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            scene_order: None,
        }
        .apply(&mut engine.world, &engine.registry)
        .unwrap();
    };
    for i in 0..10u32 {
        let z = f64::from(i) * 5.0037;
        block(u64::from(i) * 2 + 1, DVec3::new(0.0, 0.05, z), 600.0);
        block(u64::from(i) * 2 + 2, DVec3::new(0.101, 0.05, z), 20.0);
    }
    engine.run_ticks(400);
    (0..10)
        .map(|i| {
            let e = find_entity(&mut engine.world, EntityId(i * 2 + 2)).unwrap();
            engine.world.get::<Heat>(e).unwrap().temperature
        })
        .collect()
}

#[test]
fn touching_blocks_share_their_heat_far_from_the_centre() {
    let here = warmed(DVec3::ZERO);
    let there = warmed(DVec3::new(100_003.3, 0.0, -100_001.7));
    println!("{here:?}\n{there:?}");
    assert!(here.iter().all(|k| *k > 303.0), "{here:?}");
    for (a, b) in here.iter().zip(&there) {
        assert!((a - b).abs() < 0.1, "{here:?}\n{there:?}");
    }
}
