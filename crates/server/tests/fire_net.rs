//! Phase 154 : dix clients voient le même incendie, sous 20 Ko/s par joueur.
//!
//! Vrai serveur et vrais clients UDP ; le temps du jeu avance plus vite que l'horloge, le
//! débit est donc compté par seconde de jeu.
//!
//! `cargo test -p server --test fire_net -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use bevy_ecs::world::World;
use se_command::{CommandHistory, EntityId};
use se_ecs::{ComponentRegistry, Heat, find_entity};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_net::{ClientOptions, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::GameServer;

const PLAYERS: usize = 10;
const TICK: Duration = Duration::from_millis(50);

/// Objets de la pièce : ce qui brûle, puis le mur en béton.
const ROOM: [(&str, &str, [f32; 3], [f32; 3]); 7] = [
    (
        "table",
        "wood_oak_white_white",
        [0.0, 0.75, 0.0],
        [1.2, 0.03, 0.8],
    ),
    (
        "rideau",
        "cotton_curtain",
        [0.7, 1.3, 0.0],
        [0.002, 2.2, 1.4],
    ),
    (
        "étagère",
        "wood_oak_white_white",
        [0.0, 1.5, -0.6],
        [1.2, 0.03, 0.3],
    ),
    (
        "chaise",
        "wood_oak_white_white",
        [0.2, 0.45, 0.6],
        [0.4, 0.03, 0.4],
    ),
    (
        "planche",
        "wood_oak_white_white",
        [-0.3, 1.2, 0.0],
        [0.4, 0.02, 0.6],
    ),
    (
        "nappe",
        "cotton_curtain",
        [0.0, 0.78, 0.45],
        [1.2, 0.3, 0.002],
    ),
    ("mur", "concrete", [-0.8, 1.25, 0.0], [0.2, 2.5, 3.0]),
];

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

    fn heats(&mut self) -> Vec<(String, Heat)> {
        heats(&mut self.game.engine.world)
    }
}

/// Chaleur visible de chaque objet nommé.
fn heats(world: &mut World) -> Vec<(String, Heat)> {
    let mut query = world.query::<(&se_ecs::Name, &Heat)>();
    let mut found: Vec<_> = query
        .iter(world)
        .map(|(n, h)| (n.0.clone(), h.clone()))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[test]
fn ten_clients_see_the_same_fire_under_20_kb_per_second() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se-fire-net-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    let mut entities = vec![json!({ "components": {
        "Name": "sol",
        "Transform3d": { "translation": [0, -0.5, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [30, 0.5, 30] } } }
    }})];
    for (name, material, at, size) in &ROOM {
        entities.push(json!({ "components": {
            "Name": name,
            "Transform3d": { "translation": at },
            "RealMaterial": { "material": material },
            "Collider3d": { "shape": { "box": { "half_extents": size.map(|s| s / 2.0) } } }
        }}));
    }
    let scene = dir.join("scenes/feu.sescene");
    std::fs::write(
        &scene,
        json!({ "version": 1, "entities": entities }).to_string(),
    )
    .unwrap();
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    config.slots = 16;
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
    let mut registry = ComponentRegistry::with_base_components();
    se_physics::register_physics3d_components(&mut registry).unwrap();
    let mut players: Vec<(NetClient, World)> = (0..PLAYERS)
        .map(|i| {
            let options = ClientOptions::new(udp, format!("joueur{i}"));
            (NetClient::connect(options).unwrap(), World::new())
        })
        .collect();
    let step = |room: &mut Room, players: &mut Vec<(NetClient, World)>| -> usize {
        room.game.net.receive(TICK, &mut room.game.engine.world);
        room.game.tick();
        for (client, _) in players.iter_mut() {
            client.update(TICK, MoveInput::default());
        }
        room.game.net.bytes_sent_last_tick()
    };
    // Connexion, à la vitesse de l'horloge.
    for _ in 0..60 {
        step(&mut room, &mut players);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(room.game.net.viewers_info().len(), PLAYERS);

    let mut id = |name: &str| {
        let found = room.tool("query_entities", json!({ "name_contains": name }));
        found["entities"][0]["id"]
            .as_u64()
            .unwrap_or_else(|| panic!("« {name} » introuvable : {found}"))
    };
    let (table, wall) = (id("table"), id("mur"));
    room.tool("heat_object", json!({ "id": table, "ignite": true }));
    let (mut total, mut seconds, mut worst, mut most) = (0, 0, 0, 0);
    while seconds < 600 {
        let sent: usize = (0..20).map(|_| step(&mut room, &mut players)).sum();
        // Laisse les paquets arriver : le système d'exploitation, lui, n'accélère pas.
        std::thread::sleep(Duration::from_millis(5));
        seconds += 1;
        total += sent;
        worst = worst.max(sent);
        let burning = room.heats().iter().filter(|h| h.1.burning()).count();
        most = most.max(burning);
        if seconds % 100 == 0 {
            println!("{seconds} s : {burning} objets en flammes, {sent} o/s pour tous");
        }
        // Au plus fort du feu, tout le monde s'arrête et compare.
        if seconds % 100 == 50 {
            let before = room.heats();
            for _ in 0..10 {
                for (client, world) in &mut players {
                    client.update(Duration::ZERO, MoveInput::default());
                    client.sync_world(world, &registry);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            for (i, (_, world)) in players.iter_mut().enumerate() {
                assert_eq!(heats(world), before, "joueur{i}, {seconds} s");
            }
        }
    }
    let kb = |bytes: usize| bytes as f64 / PLAYERS as f64 / 1000.0;
    println!(
        "{most} objets en flammes au plus ; par joueur : {:.2} Ko/s en moyenne, {:.2} Ko/s au pire",
        kb(total) / f64::from(seconds),
        kb(worst)
    );
    assert!(most >= 3, "{most}");
    assert!(kb(worst) < 20.0);
    let wall = find_entity(&mut room.game.engine.world, EntityId(wall)).unwrap();
    let wall = room.game.engine.world.get::<Heat>(wall);
    assert!(wall.is_none_or(|h| !h.burning()));
    let _ = std::fs::remove_dir_all(&dir);
}
