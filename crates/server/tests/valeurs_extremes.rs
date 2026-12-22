//! Phase 107 : une scène aux valeurs extrêmes ne fait pas tomber le serveur (voir
//! `common/extremes.rs`). Toutes les entités sont répliquées : l'encodage réseau est couvert.

#![allow(clippy::unwrap_used)]

#[path = "common/extremes.rs"]
mod extremes;

use std::path::{Path, PathBuf};

use se_net::ServerConfig;
use server::{GameServer, ServerSetup};

struct Server(GameServer);

impl Server {
    fn new() -> Self {
        let assets: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let resources = assets.join("resources");
        let config = ServerConfig {
            port: 0,
            // Donne aussi le dossier des modèles et des animations.
            scene: Some(assets.join("scenes/empty.sescene")),
            ..ServerConfig::default()
        };
        let setup = ServerSetup {
            resources: Some(&resources),
            ..ServerSetup::default()
        };
        Self(GameServer::with_setup(&config, setup).unwrap())
    }
}

impl extremes::Target for Server {
    fn fresh(&self) -> Self {
        Self::new()
    }

    fn engine(&mut self) -> &mut se_core::Engine {
        &mut self.0.engine
    }

    fn loaded(&mut self) {
        let engine = &mut self.0.engine;
        for entity in se_core::scene_entities(&mut engine.world, &engine.registry) {
            engine.world.entity_mut(entity).insert(se_net::Replicated);
        }
    }

    fn extra_samples(&self) -> Vec<serde_json::Map<String, serde_json::Value>> {
        se_vehicle::VehicleKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let sample = serde_json::json!({
                    "Transform": { "translation": [0.0, 0.0] },
                    "Transform3d": { "translation": [0.0, 1.0, 0.0] },
                    "Vehicle": se_vehicle::Vehicle::new(kind),
                });
                sample.as_object().cloned()
            })
            .chain(std::iter::once({
                // Un orage : sans phénomène, le ciel par défaut laissait ces nombres de côté.
                let mut storm = se_ecs::WeatherSystem::of_kind(
                    se_ecs::WeatherSystemKind::Storm,
                    [100.0, 200.0],
                );
                storm.velocity = Some([10.0, 5.0]);
                let sky = se_ecs::LivingSky {
                    clock: 900.0,
                    cover: Some(se_ecs::CloudCover::default()),
                    systems: vec![storm],
                    ..se_ecs::LivingSky::default()
                };
                let sample = serde_json::json!({
                    "Environment": se_ecs::Environment::default(),
                    "LivingSky": sky,
                });
                sample.as_object().cloned().unwrap_or_default()
            }))
            .chain(
                [
                    ("Held", serde_json::json!({ "holder": 1, "slot": "carry" })),
                    (
                        "NavObstacle",
                        serde_json::json!({ "shape": { "box": { "half_extents": [1, 1] } } }),
                    ),
                    (
                        "NavObstacle",
                        serde_json::json!({ "shape": { "circle": { "radius": 1 } } }),
                    ),
                ]
                .into_iter()
                .map(|(name, value)| {
                    let mut sample = serde_json::Map::new();
                    let place = serde_json::json!({ "translation": [0.0, 1.0, 0.0] });
                    sample.insert("Transform3d".into(), place);
                    sample.insert(name.into(), value);
                    sample
                }),
            )
            .collect()
    }

    fn tick(&mut self) {
        self.0.tick();
    }
}

#[test]
fn extreme_numbers_never_crash_a_server_0() {
    extremes::check_part(Server::new(), 0, 4);
}

#[test]
fn extreme_numbers_never_crash_a_server_1() {
    extremes::check_part(Server::new(), 1, 4);
}

#[test]
fn extreme_numbers_never_crash_a_server_2() {
    extremes::check_part(Server::new(), 2, 4);
}

#[test]
fn extreme_numbers_never_crash_a_server_3() {
    extremes::check_part(Server::new(), 3, 4);
}
