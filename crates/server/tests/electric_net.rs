//! Phase 155 : une coupure éteint le même quartier chez dix clients, sous 20 Ko/s par joueur.
//!
//! Vrai serveur et vrais clients UDP ; le temps du jeu avance plus vite que l'horloge.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use bevy_ecs::world::World;
use se_command::CommandHistory;
use se_ecs::{Bolt, ComponentRegistry, Power};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, MoveInput, NetClient, NetId, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;

const PLAYERS: usize = 10;
const TICK: Duration = Duration::from_millis(50);
/// Logements par quartier.
const HOMES: usize = 12;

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
        let dir =
            std::env::temp_dir().join(format!("se-electric-net-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let scene = dir.join("scenes/quartiers.sescene");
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

/// Mesures de chaque appareil ou câble nommé.
fn powers(world: &mut World) -> Vec<(String, Power)> {
    let mut query = world.query::<(&se_ecs::Name, &Power)>();
    let mut found: Vec<_> = query.iter(world).map(|(n, p)| (n.0.clone(), *p)).collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// Chaque câble du client relie bien l'objet qui porte son nom : « câble x » va à « lampe x ».
fn assert_cables_reach_their_lamps(world: &mut World, expected: usize) {
    let mut query = world.query::<(&NetId, &se_ecs::Name)>();
    let names: std::collections::HashMap<u64, String> = query
        .iter(world)
        .map(|(id, name)| (u64::from(id.0), name.0.clone()))
        .collect();
    let mut query = world.query::<(&se_ecs::Name, &se_ecs::Cable)>();
    let mut count = 0;
    for (name, cable) in query.iter(world) {
        if let Some(which) = name.0.strip_prefix("câble ") {
            let end = names.get(&cable.to.id);
            assert_eq!(end, Some(&format!("lampe {which}")), "{cable:?}");
            count += 1;
        }
    }
    assert_eq!(count, expected);
}

#[test]
fn a_cut_turns_off_the_same_district_for_ten_clients() {
    let mut room = Room::new("quartiers");
    let udp = room.game.net.local_addr().unwrap();
    let id = |v: Value| v["id"].as_u64().unwrap();
    let source = id(room.tool(
        "electric_device",
        json!({ "kind": "generator", "name": "centrale", "watts": 1e6 }),
    ));
    let mut breakers = Vec::new();
    for district in 0..2 {
        let z = f64::from(district) * 6.0;
        let breaker = id(room.tool("electric_device", json!({ "kind": "breaker", "amps": 100, "name": format!("disjoncteur {district}"), "position": [1, 0, z] })));
        room.tool("electric_cable", json!({ "from": source, "to": breaker, "section": 50, "name": format!("ligne {district}") }));
        let mut last = breaker;
        for home in 0..HOMES {
            let lamp = id(room.tool("electric_device", json!({ "kind": "lamp", "name": format!("lampe {district}.{home}"), "position": [2 + home, 0, z] })));
            room.tool(
                "electric_cable",
                json!({ "from": last, "to": lamp, "name": format!("câble {district}.{home}") }),
            );
            last = lamp;
        }
        breakers.push(breaker);
    }
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..PLAYERS)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let run = |room: &mut Room, players: &mut Vec<(NetClient, World)>, ticks: usize| -> usize {
        let mut worst = 0;
        for _ in 0..ticks {
            room.game.net.receive(TICK, &mut room.game.engine.world);
            room.game.tick();
            for (client, world) in players.iter_mut() {
                client.update(TICK, MoveInput::default());
                client.sync_world(world, &registry);
            }
            worst = worst.max(room.game.net.bytes_sent_last_tick());
            std::thread::sleep(Duration::from_millis(15));
        }
        worst
    };
    run(&mut room, &mut players, 80);
    assert_eq!(room.game.net.viewers_info().len(), PLAYERS);
    // Les objets arrivent petit à petit : le temps que tout le monde ait tout reçu.
    run(&mut room, &mut players, 40);
    for (_, world) in &mut players {
        assert_cables_reach_their_lamps(world, 2 * HOMES);
    }
    // Un câble posé en pleine partie, dans le même tick que l'une des lampes qu'il relie.
    let late = id(room.tool(
        "electric_device",
        json!({ "kind": "lamp", "name": "lampe 2.0", "position": [2, 0, 3] }),
    ));
    room.tool(
        "electric_cable",
        json!({ "from": breakers[0], "to": late, "name": "câble 2.0" }),
    );
    run(&mut room, &mut players, 40);
    for (_, world) in &mut players {
        assert_cables_reach_their_lamps(world, 2 * HOMES + 1);
    }
    for (cut, lit) in [
        (None, [true, true]),
        (Some(0), [false, true]),
        (Some(1), [false, false]),
    ] {
        if let Some(cut) = cut {
            room.tool(
                "electric_device",
                json!({ "id": breakers[cut], "closed": false }),
            );
        }
        let worst = run(&mut room, &mut players, 40);
        let truth = powers(&mut room.game.engine.world);
        assert!(truth.len() > 4 * HOMES, "{}", truth.len());
        for (district, lit) in lit.into_iter().enumerate() {
            let lamps = truth
                .iter()
                .filter(|(n, _)| n.starts_with(&format!("lampe {district}.")));
            assert!(lamps.clone().count() == HOMES);
            assert!(
                lamps.clone().all(|(_, p)| (p.level > 0.9) == lit),
                "quartier {district}"
            );
        }
        for (i, (_, world)) in players.iter_mut().enumerate() {
            assert_eq!(powers(world), truth, "joueur{i}");
        }
        let kb = worst as f64 * 20.0 / PLAYERS as f64 / 1000.0;
        println!("quartiers allumés {lit:?} : pire tick {kb:.2} Ko/s par joueur");
        if cut.is_some() {
            assert!(kb < 20.0, "{kb}");
        }
    }
}

#[test]
fn every_player_sees_a_cord_break_strand_by_strand() {
    let mut room = Room::new("cordon");
    let udp = room.game.net.local_addr().unwrap();
    let id = |v: Value| v["id"].as_u64().unwrap();
    let source = id(room.tool("electric_device", json!({ "kind": "generator" })));
    let lamp = id(room.tool(
        "electric_device",
        json!({ "kind": "lamp", "position": [1.9, 0, 0] }),
    ));
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..3)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let cord = |world: &mut World| -> Option<(u16, bool)> {
        let mut query = world.query::<&se_ecs::Cable>();
        query.iter(world).next().map(|c| (c.broken, c.cut))
    };
    let mut seen = std::collections::BTreeSet::new();
    for tick in 0..340 {
        if tick == 80 {
            // Posé en pleine partie, comme par un joueur qui branche une lampe.
            room.tool(
                "electric_cable",
                json!({ "from": source, "to": lamp, "section": 1, "length": 2, "flexible": true }),
            );
        }
        if (120..280).contains(&tick) {
            let x = 1.9 + 0.003 * f64::from(tick - 120);
            room.tool(
                "set_component",
                json!({ "id": lamp, "name": "Transform3d", "value": { "translation": [x, 0, 0] } }),
            );
        }
        room.game.net.receive(TICK, &mut room.game.engine.world);
        room.game.tick();
        for (client, world) in &mut players {
            client.update(TICK, MoveInput::default());
            client.sync_world(world, &registry);
            seen.extend(cord(world).map(|c| c.0));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let truth = cord(&mut room.game.engine.world);
    println!("serveur {truth:?}, valeurs vues par les joueurs : {seen:?}");
    let (broken, cut) = truth.unwrap();
    assert!(broken > 5 && !cut, "{broken}");
    assert!(seen.len() > 5, "les brins cassent un à un à l'écran");
    for (i, (_, world)) in players.iter_mut().enumerate() {
        assert_eq!(cord(world), truth, "joueur{i}");
    }
}

#[test]
fn everyone_sees_the_same_storm_strike_the_same_places() {
    let mut room = Room::new("orage");
    let udp = room.game.net.local_addr().unwrap();
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..2)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let bolts = |world: &mut World| -> Vec<[f32; 3]> {
        let mut query = world.query::<&Bolt>();
        query.iter(world).filter_map(|b| b.to).collect()
    };
    let mut told: Vec<[f32; 3]> = Vec::new();
    let mut seen = vec![Vec::new(); players.len()];
    for tick in 0..700 {
        if tick == 80 {
            assert_eq!(room.game.net.viewers_info().len(), players.len());
            room.tool(
                "add_weather",
                json!({ "kind": "storm", "x": 0, "z": 0, "to_x": 1, "to_z": 0, "speed": 0,
                    "radius": 200, "rain": 0, "lightning": 120, "minutes": 0, "grown": true }),
            );
        }
        if tick == 670 {
            // Le temps que les derniers éclairs arrivent.
            room.tool("remove_weather", json!({}));
        }
        room.game.net.receive(TICK, &mut room.game.engine.world);
        room.game.tick();
        let note = |list: &mut Vec<[f32; 3]>, world: &mut World| {
            for at in bolts(world) {
                if !list.contains(&at) {
                    list.push(at);
                }
            }
        };
        note(&mut told, &mut room.game.engine.world);
        for ((client, world), list) in players.iter_mut().zip(&mut seen) {
            client.update(TICK, MoveInput::default());
            client.sync_world(world, &registry);
            note(list, world);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    println!("{} coups de foudre", told.len());
    assert!(told.len() >= 4, "{told:?}");
    for (i, list) in seen.iter_mut().enumerate() {
        list.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[2].total_cmp(&b[2])));
        let mut truth = told.clone();
        truth.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[2].total_cmp(&b[2])));
        assert_eq!(*list, truth, "joueur{i}");
    }
}
