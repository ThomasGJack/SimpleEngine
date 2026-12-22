//! Navigation loin du centre du monde : le même trajet qu'au centre.

#![allow(clippy::unwrap_used)]

use glam::{DVec3, Vec3};
use se_command::{Command, CommandHistory, CommandSource};
use se_core::Engine;
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{CrowdSettings, NavConfig, build_nav_world, install_nav};
use serde_json::{Value, json};

fn create(engine: &mut Engine, history: &mut CommandHistory, components: Value) -> u64 {
    let components: SerializedComponents = serde_json::from_value(components).unwrap();
    let command = Command::CreateEntity {
        id: None,
        components,
        scene_order: None,
    };
    let out = history
        .execute(
            &mut engine.world,
            &engine.registry,
            CommandSource::Engine,
            command,
        )
        .unwrap();
    out.entity.unwrap().0
}

/// Trajet d'un agent à `speed` m/s autour d'un bloc, mesuré depuis `origin`.
fn walk(origin: DVec3, speed: f32, ticks: u32) -> Vec<Vec3> {
    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    let mut history = CommandHistory::default();
    let (x, z) = (origin.x, origin.z);
    create(
        &mut engine,
        &mut history,
        json!({"Transform3d": {"translation": [x + 10.0, 0, z + 10.0]},
               "NavObstacle": {"shape": {"box": {"half_extents": [3.0, 3.0]}}}}),
    );
    let config = NavConfig {
        min: [x as f32 - 20.0, z as f32 - 20.0],
        max: [x as f32 + 40.0, z as f32 + 40.0],
        ..NavConfig::default()
    };
    build_nav_world(&mut engine.world, config, CrowdSettings::default()).unwrap();
    let id = create(
        &mut engine,
        &mut history,
        json!({"Transform3d": {"translation": [x + 3.0, 0, z + 9.0]},
               "NavAgent": {"speed": speed, "destination": [x + 18.0, 0, z + 11.0]}}),
    );
    let entity = engine
        .world
        .query::<(bevy_ecs::entity::Entity, &se_command::EntityId)>()
        .iter(&engine.world)
        .find(|(_, i)| i.0 == id)
        .unwrap()
        .0;
    (0..ticks)
        .map(|_| {
            engine.tick();
            let t = engine.world.get::<Transform3d>(entity).unwrap();
            (t.position() - origin).as_vec3()
        })
        .collect()
}

#[test]
fn an_agent_walks_far_away_as_it_does_in_the_centre() {
    let far = DVec3::new(98_304.0, 0.0, -65_536.0);
    for speed in [0.05f32, 0.1, 0.3, 1.4, 5.0] {
        let ticks = if speed < 1.0 { 600 } else { 300 };
        let (near, away) = (walk(DVec3::ZERO, speed, ticks), walk(far, speed, ticks));
        let gap = near
            .iter()
            .zip(&away)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0, f32::max);
        // Deux pas d'arrondi pour un pas lent ; à vive allure, l'arrivée peut tomber un tick
        // plus tôt.
        let most = if speed < 1.0 {
            0.02
        } else {
            speed * 0.05 + 0.02
        };
        assert!(gap < most, "{speed} m/s : écart de {gap} m");
        assert!(
            away[ticks as usize - 1].distance(away[0]) > 1.0,
            "{speed} m/s : il n'avance pas"
        );
    }
}
