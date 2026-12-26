//! Phase 206 en ligne : deux joueurs voient la même rouille et la même rayure, faite par une IA ou
//! par une caisse traînée. Vrai serveur et vrais clients UDP.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use glam::Vec3;
use se_command::CommandHistory;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Name, Wear};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;

const TICK: Duration = Duration::from_millis(50);

struct Room {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Room {
    /// Serveur vide, avec un sol.
    fn new(name: &str) -> Self {
        let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
        config.bind = [127, 0, 0, 1].into();
        config.port = 0;
        config.slots = 16;
        // Un sol en 3D : c'est lui qui fait naître les joueurs dans le même espace.
        let dir = std::env::temp_dir().join(format!("se-usure-net-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let scene = dir.join("scenes/usure.sescene");
        let floor = json!({ "Name": "sol", "Transform3d": { "translation": [0, -0.5, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [30, 0.5, 30] } } } });
        std::fs::write(
            &scene,
            json!({ "version": 1, "entities": [{ "components": floor }] }).to_string(),
        )
        .unwrap();
        config.scene = Some(scene);
        let game = GameServer::new(&config).unwrap();
        Self {
            game,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn tool(&mut self, name: &str, args: Value) -> Value {
        let (request, rx) = McpRequest::new("ia", name, args);
        let mut ctx = ToolContext {
            engine: &mut self.game.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        match rx.blocking_recv().unwrap().unwrap().remove(0) {
            ToolContent::Json(v) => v,
            ToolContent::Text(t) => serde_json::from_str(&t).unwrap_or(Value::Null),
            ToolContent::Png(_) => Value::Null,
        }
    }
}

fn worn(world: &mut World, name: &str) -> Option<Wear> {
    let mut query = world.query::<(&Name, &Wear)>();
    query
        .iter(world)
        .find(|(n, _)| n.0 == name)
        .map(|(_, w)| w.clone())
}

#[test]
fn two_players_see_the_same_scratch() {
    let mut room = Room::new("rayure");
    let udp = room.game.net.local_addr().unwrap();
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..2)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let block = |name: &str, at: Value, half: Value, kind: &str, speed: f32, density: f32| {
        json!({"components": {
            "Name": name,
            "Model3d": {"model": "@cube"},
            "Transform3d": {"translation": at},
            "Collider3d": {"shape": {"box": {"half_extents": half}}, "density": density},
            "RigidBody3d": {"kind": kind, "velocity": [speed, 0, 0]},
            "RealMaterial": {"material": if name == "caisse" { "steel" } else { "aluminium" }}
        }})
    };
    for tick in 0..220 {
        match tick {
            60 => {
                room.tool(
                    "create_entity",
                    block(
                        "tole",
                        json!([0, 0.02, 4]),
                        json!([3, 0.02, 1]),
                        "fixed",
                        0.0,
                        2700.0,
                    ),
                );
                let wall = room.tool(
                    "create_entity",
                    block(
                        "mur",
                        json!([0, 1, -4]),
                        json!([1, 1, 0.1]),
                        "fixed",
                        0.0,
                        2700.0,
                    ),
                );
                room.tool(
                    "wear_scratch",
                    json!({"id": wall["id"], "tool": "key", "side": "rear", "length": 0.8}),
                );
            }
            // Une caisse d'acier glisse sur la tôle.
            80 => {
                let half = json!([0.15, 0.15, 0.15]);
                let at = json!([-2, 0.2, 4]);
                room.tool(
                    "create_entity",
                    block("caisse", at, half, "dynamic", 4.0, 7850.0),
                );
            }
            _ => {}
        }
        room.game.net.receive(TICK, &mut room.game.engine.world);
        room.game.tick();
        for (client, world) in &mut players {
            client.update(TICK, MoveInput::default());
            client.sync_world(world, &registry);
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    for name in ["mur", "tole"] {
        let truth = worn(&mut room.game.engine.world, name).unwrap();
        assert!(!truth.scratches.is_empty(), "{name} : {truth:?}");
        // Ce qui voyage est la forme courte, arrondie : la même pour tous.
        let short = serde_json::to_string(&truth).unwrap();
        for (i, (_, world)) in players.iter_mut().enumerate() {
            let seen = worn(world, name).unwrap_or_else(|| panic!("joueur{i} ne voit pas {name}"));
            assert_eq!(serde_json::to_string(&seen).unwrap(), short, "joueur{i}");
        }
    }
}
