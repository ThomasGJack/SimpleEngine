//! Validation de la phase 9 : 200 bots stables à 20 Hz, puis 1000 bots avec un tick moyen
//! < 25 ms et < 20 Ko/s par client, **mesurés par l'outil MCP `server_metrics`** appelé en
//! HTTP comme le ferait une IA. Deux vrais clients UDP sont connectés pendant la mesure.
//!
//! Le seuil de 25 ms n'est exigé qu'en `--release` (le serveur réel tourne en release) :
//! `cargo test --release -p server --test load -- --nocapture`.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::Ai;
use se_command::CommandHistory;
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

#[test]
fn bots_load_measured_by_server_metrics() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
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

    let (tx, rx) = mpsc::channel::<Value>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let tools = ai.request("tools/list", json!({}));
        let names: Vec<&str> = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        for tool in [
            "list_players",
            "server_metrics",
            "spawn_bots",
            "kick_bots",
            "create_entity",
        ] {
            assert!(names.contains(&tool), "outil {tool} absent : {names:?}");
        }
        // Attendre les deux vrais joueurs.
        let start = Instant::now();
        while ai.call("list_players", json!({}))["total"] != 2 {
            assert!(start.elapsed() < Duration::from_secs(10), "joueurs absents");
            thread::sleep(Duration::from_millis(100));
        }
        let added = ai.call("spawn_bots", json!({"n": 200}));
        assert_eq!(added["bots"], 200);
        // Les mesures portent sur les 100 derniers ticks (5 s) : une seconde de plus en sort
        // toujours le tick où 200 joueurs arrivent d'un coup, au lieu d'une fois sur deux.
        thread::sleep(Duration::from_secs(6));
        let m200 = ai.call("server_metrics", json!({}));
        tx.send(m200).unwrap();
        let added = ai.call("spawn_bots", json!({"n": 800}));
        assert_eq!(added["bots"], 1000);
        thread::sleep(Duration::from_secs(6));
        let m1000 = ai.call("server_metrics", json!({}));
        tx.send(m1000).unwrap();
        let humans = ai.call("list_players", json!({"bots": false}));
        tx.send(humans).unwrap();
        let kicked = ai.call("kick_bots", json!({}));
        assert_eq!(kicked["removed"], 1000);
        assert_eq!(ai.call("server_metrics", json!({}))["bots"], 0);
    });

    // Fil du serveur (et des deux vrais clients).
    let mut results = Vec::new();
    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ai.is_finished() {
        game.poll();
        let now = Instant::now();
        let dt = now - last;
        last = now;
        for (i, p) in players.iter_mut().enumerate() {
            p.update(
                dt,
                if i == 0 {
                    MoveInput::new(1, 0)
                } else {
                    MoveInput::default()
                },
            );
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
    let (m200, m1000, humans) = (&results[0], &results[1], &results[2]);
    println!("200 bots : {m200}");
    println!("1000 bots : {m1000}");
    println!("vrais joueurs : {humans}");

    let f = |v: &Value, k: &str| v[k].as_f64().unwrap();
    // 200 bots : stables à 20 Hz (aucun retard de tick).
    assert_eq!(m200["bots"], 200);
    assert!(f(m200, "tick_rate_measured") > 19.0, "200 bots : {m200}");
    // Pic de tick : < 50 ms sur une machine au calme. Sur un runner de CI partagé (variable
    // `CI`, posée par GitHub Actions), d'autres jobs tournent sur la même machine et un pic
    // isolé de 50 à 65 ms a été vu sans que le serveur soit en retard (20 Hz tenus, vérifiés
    // juste au-dessus) : on y tolère 100 ms (phase 103).
    let max_tick_ms = if std::env::var_os("CI").is_some() {
        100.0
    } else {
        50.0
    };
    assert!(
        f(m200, "tick_ms_max") < max_tick_ms,
        "200 bots : tick trop long (limite {max_tick_ms} ms) {m200}"
    );
    // 1000 bots : < 20 Ko/s par client (même le plus servi) ; tick moyen < 25 ms en release.
    assert_eq!(m1000["bots"], 1000);
    assert!(f(m1000, "kb_per_client_max") < 20.0, "1000 bots : {m1000}");
    if cfg!(debug_assertions) {
        println!("(compilation de débogage : seuil de 25 ms vérifié seulement en --release)");
    } else {
        assert!(
            f(m200, "tick_ms_max") < 50.0,
            "200 bots : tick trop long {m200}"
        );
        assert_eq!(m200["tick_overruns"], 0, "200 bots : {m200}");
        assert!(f(m1000, "tick_ms_avg") < 25.0, "1000 bots : {m1000}");
        assert!(f(m1000, "tick_rate_measured") > 19.0, "1000 bots : {m1000}");
        assert_eq!(m1000["within_targets"], true);
    }
    for player in humans["players"].as_array().unwrap() {
        assert!(
            player["bytes_per_sec"].as_u64().unwrap() < 20_000,
            "{player}"
        );
    }
}
