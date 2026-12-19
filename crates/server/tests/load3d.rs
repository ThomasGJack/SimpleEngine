//! Validation de la phase 18 : **200 bots en 3D stables à 20 Hz**, mesurés par l'outil MCP
//! `server_metrics` appelé en HTTP comme le ferait une IA.
//!
//! Le serveur charge `assets/server3d.seserver` (village 3D, avatars `personnage.glb`) :
//! bots et joueurs sont des modèles animés avec un corps `rapier3d`, l'AOI tourne dans le
//! plan au sol et les instantanés sont en 3D (hauteur + lacet). Deux vrais clients UDP
//! reçoivent le monde dans un miroir ECS, comme le client graphique.
//!
//! `cargo test --release -p server --test load3d -- --nocapture`

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use se_command::CommandHistory;
use se_ecs::{Animator, ComponentRegistry, Model3d, Transform3d};
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

use common::Ai;

#[test]
fn bots_3d_stable_at_20_hz() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server3d.seserver")).unwrap();
    assert!(config.is_3d());
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::new(&config).unwrap();
    let mut mcp_config = McpConfig::with_client("claude-code");
    mcp_config.port = 0;
    let token = mcp_config.clients[0].token.clone();
    let server = McpServer::start_http_with_tools(mcp_config, server_tool_defs()).unwrap();
    let mcp_addr = server.addr().unwrap();
    game.mcp = Some(ServerMcp {
        server,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: assets,
    });
    let udp = game.net.local_addr().unwrap();
    let mut players: Vec<NetClient> = ["Alice", "Bob"]
        .iter()
        .map(|name| NetClient::connect(ClientOptions::new(udp, *name)).unwrap())
        .collect();
    // Monde miroir de chaque client (ce que le client graphique affiche).
    let registry = ComponentRegistry::with_base_components();
    let mut mirrors: Vec<bevy_ecs::world::World> =
        (0..2).map(|_| bevy_ecs::world::World::new()).collect();

    let (tx, rx) = mpsc::channel::<Value>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let start = Instant::now();
        while ai.call("list_players", json!({}))["total"] != 2 {
            assert!(start.elapsed() < Duration::from_secs(10), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        }
        let added = ai.call("spawn_bots", json!({"n": 200}));
        assert_eq!(added["bots"], 200);
        thread::sleep(Duration::from_secs(6));
        tx.send(ai.call("server_metrics", json!({}))).unwrap();
        tx.send(ai.call("list_players", json!({"bots": false})))
            .unwrap();
    });

    let mut results = Vec::new();
    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ai.is_finished() {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        for (i, p) in players.iter_mut().enumerate() {
            // Alice marche vers −Z (« haut ») ; Bob reste immobile.
            let input = if i == 0 {
                MoveInput::new(0, 1)
            } else {
                MoveInput::default()
            };
            p.update(dt, input);
            p.sync_world(&mut mirrors[i], &registry);
        }
        while let Ok(v) = rx.try_recv() {
            results.push(v);
        }
        assert!(Instant::now() < deadline, "test trop long");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    while let Ok(v) = rx.try_recv() {
        results.push(v);
    }
    for p in &players {
        assert_eq!(p.state(), &ClientState::Connected);
    }
    let (metrics, humans) = (&results[0], &results[1]);
    println!("200 bots 3D : {metrics}");
    println!("vrais joueurs : {humans}");

    // Côté serveur : chaque avatar a son corps rapier3d (cinématique).
    let physics = game.engine.world.resource::<se_physics::Physics3d>();
    assert_eq!(physics.body_count(), 202, "{:?}", physics.warnings());
    assert!(physics.warnings().is_empty(), "{:?}", physics.warnings());

    // Côté client : avatars 3D animés, placés au sol, avec la bonne orientation.
    let alice_id = players[0].player().unwrap();
    let mut q = mirrors[0].query::<(&Transform3d, &Model3d, &Animator)>();
    let avatars: Vec<_> = q.iter(&mirrors[0]).collect();
    assert!(avatars.len() > 20, "{} avatars visibles", avatars.len());
    assert!(
        avatars
            .iter()
            .all(|(_, m, _)| m.model == "models/personnage.glb")
    );
    assert!(avatars.iter().any(|(_, _, a)| a.clip == "marche"));
    // Le temps d'animation est calculé par le client (champ local) : il n'est pas envoyé.
    let alice = players[0].display_pose(alice_id).unwrap();
    assert!(
        alice.transform.translation.y > 3.0,
        "Alice a marché vers −Z : {alice:?}"
    );
    assert!(alice.transform.rotation.abs() < 0.05, "lacet {alice:?}");
    assert!(
        players[0].stats().corrections < 20,
        "{:?}",
        players[0].stats()
    );

    let f = |k: &str| metrics[k].as_f64().unwrap();
    assert_eq!(metrics["bots"], 200);
    assert!(f("kb_per_client_max") < 20.0, "{metrics}");
    if cfg!(debug_assertions) {
        // rapier3d et la réplication non optimisés : la cadence n'est exigée qu'en release.
        println!("(compilation de débogage : 20 Hz vérifiés seulement en --release)");
    } else {
        assert!(f("tick_rate_measured") > 19.0, "{metrics}");
        assert!(f("tick_ms_max") < 50.0, "tick trop long : {metrics}");
        assert_eq!(metrics["tick_overruns"], 0, "{metrics}");
        assert!(f("tick_ms_avg") < 10.0, "{metrics}");
        assert_eq!(metrics["within_targets"], true, "{metrics}");
    }
    for player in humans["players"].as_array().unwrap() {
        assert!(
            player["bytes_per_sec"].as_u64().unwrap() < 20_000,
            "{player}"
        );
    }
}
