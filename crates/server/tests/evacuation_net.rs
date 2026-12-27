//! Phase 203 : deux joueurs voient la même évacuation.
//!
//! Vrai serveur et vrais clients UDP. `cargo test -p server --test evacuation_net -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::time::Duration;

use glam::Vec3;
use se_command::CommandHistory;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, CrowdLook, Name, Transform3d};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_nav::NavPress;
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;

const PEOPLE: usize = 60;
const TICK: Duration = Duration::from_millis(50);

struct Room {
    game: GameServer,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Room {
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

/// Les gens d'un monde : leur place, d'après leur nom.
fn people(world: &mut World) -> BTreeMap<String, Vec3> {
    let mut query = world.query::<(&Name, &Transform3d, &CrowdLook)>();
    query
        .iter(world)
        .map(|(n, t, _)| (n.0.clone(), t.translation))
        .collect()
}

#[test]
fn two_players_see_the_same_evacuation() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se-evacuation-net-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    let scene = dir.join("scenes/salle.sescene");
    // Un sol pour les joueurs, à côté de la salle.
    let ground = json!({ "version": 1, "entities": [{ "components": {
        "Name": "sol des joueurs",
        "Transform3d": { "translation": [0, -0.6, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [40, 0.5, 40] } } }
    }}]});
    std::fs::write(&scene, ground.to_string()).unwrap();
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.scene = Some(scene);
    let game = GameServer::new(&config).unwrap();
    let udp = game.net.local_addr().unwrap();
    let mut room = Room {
        game,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets,
    };
    room.tool(
        "crowd_venue",
        json!({ "width": 10, "depth": 10, "exits": 2 }),
    );
    let filled = room.tool("crowd_fill", json!({ "count": PEOPLE }));
    assert_eq!(filled["result"]["people"], PEOPLE, "{filled}");

    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..2)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let step = |room: &mut Room, players: &mut Vec<(NetClient, World)>| {
        room.game.net.receive(TICK, &mut room.game.engine.world);
        room.game.tick();
        for (client, world) in players.iter_mut() {
            client.update(TICK, MoveInput::default());
            client.sync_world(world, &registry);
        }
        std::thread::sleep(Duration::from_millis(4));
    };
    for _ in 0..100 {
        step(&mut room, &mut players);
        std::thread::sleep(Duration::from_millis(8));
    }
    assert_eq!(room.game.net.viewers_info().len(), 2);
    room.tool("crowd_alarm", json!({}));

    // Les joueurs voient le monde avec un peu de retard, le même pour les deux.
    let mut past: Vec<BTreeMap<String, Vec3>> = Vec::new();
    let mut compared = 0;
    for tick in 0..2400 {
        step(&mut room, &mut players);
        past.push(people(&mut room.game.engine.world));
        let seen: Vec<_> = players.iter_mut().map(|(_, w)| people(w)).collect();
        if tick % 40 == 39 {
            for (i, view) in seen.iter().enumerate() {
                assert!(!view.is_empty(), "joueur{i} ne voit personne");
                // Écart au passé proche du serveur : le meilleur des dernières 600 ms.
                let worst = past.iter().rev().take(12).map(|truth| {
                    view.iter()
                        .filter_map(|(n, p)| Some(truth.get(n)?.distance(*p)))
                        .fold(0.0_f32, f32::max)
                });
                let gap = worst.fold(f32::MAX, f32::min);
                assert!(gap < 0.25, "joueur{i}, tick {tick} : {gap:.2} m");
            }
            compared += 1;
        }
        let report = room.tool("crowd_evacuation", json!({}));
        if !report["result"]["total_s"].is_null() {
            println!("{compared} comparaisons ; {report}");
            assert_eq!(report["result"]["out"], PEOPLE);
            assert!(compared >= 5);
            // Les calculs de la foule restent au serveur.
            for (_, world) in &mut players {
                assert_eq!(world.query::<&NavPress>().iter(world).count(), 0);
            }
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
    }
    panic!("personne ne reste à l'intérieur");
}
