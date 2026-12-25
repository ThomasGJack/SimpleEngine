//! Phase 205 en ligne : chaque joueur voit la même corde, le même pont, et les voit bouger puis
//! casser. Vrai serveur et vrais clients UDP.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use glam::Vec3;
use se_command::CommandHistory;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Name, RopeLine};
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
        let dir = std::env::temp_dir().join(format!("se-cordes-net-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let scene = dir.join("scenes/cordes.sescene");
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

/// Ligne de l'objet nommé `name`.
fn line(world: &mut World, name: &str) -> Option<RopeLine> {
    let mut query = world.query::<(&Name, &RopeLine)>();
    query
        .iter(world)
        .find(|(n, _)| n.0 == name)
        .map(|(_, l)| l.clone())
}

fn lowest(line: &RopeLine) -> f32 {
    let points = line.points();
    points
        .iter()
        .flatten()
        .fold(0.0, |m: f32, p: &Vec3| m.min(p.y))
}

#[test]
fn every_player_sees_the_rope_move_then_break_and_the_bridge() {
    let mut room = Room::new("treuil");
    let udp = room.game.net.local_addr().unwrap();
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..3)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let id = |v: &Value| v["id"].as_u64().unwrap();
    let mut rope = 0;
    let mut depths = Vec::new();
    for tick in 0..420 {
        match tick {
            // Posés en pleine partie.
            60 => {
                let rope_value = room.tool(
                    "rope_create",
                    json!({"name": "treuil", "from": [0, 12, 0], "length": 4, "kind": "chain"}),
                );
                rope = id(&rope_value);
                room.tool(
                    "bridge_create",
                    json!({"name": "pont", "from": [-20, 6, 8], "to": [20, 6, 8]}),
                );
            }
            140 => {
                room.tool(
                    "rope_set",
                    json!({"id": rope, "winch": -0.5, "winch_min": 2}),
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
        if let Some(l) = line(&mut players[0].1, "treuil") {
            depths.push(lowest(&l));
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    let world = &mut room.game.engine.world;
    let (truth, bridge) = (line(world, "treuil").unwrap(), line(world, "pont").unwrap());
    for (i, (_, world)) in players.iter_mut().enumerate() {
        let seen = line(world, "treuil").unwrap();
        assert!((lowest(&seen) - lowest(&truth)).abs() < 0.02, "joueur{i}");
        assert_eq!(seen.kind, truth.kind);
        let seen = line(world, "pont").unwrap();
        assert_eq!(seen.points().len(), bridge.points().len(), "joueur{i}");
        assert!(seen.points().len() > 20 && seen.widths.len() == seen.points().len());
    }
    let first = depths.iter().copied().fold(0.0, f32::min);
    assert!((first + 4.0).abs() < 0.1, "longue de 4 m : {first}");
    let last = *depths.last().unwrap();
    assert!((last + 2.0).abs() < 0.1, "remontée à 2 m : {last}");
}
