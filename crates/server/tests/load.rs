//! Validation de la phase 9 : 200 bots stables à 20 Hz, puis 1000 bots avec un tick moyen
//! < 25 ms et < 20 Ko/s par client, **mesurés par l'outil MCP `server_metrics`** appelé en
//! HTTP comme le ferait une IA. Deux vrais clients UDP sont connectés pendant la mesure.
//!
//! Le seuil de 25 ms n'est exigé qu'en `--release` (le serveur réel tourne en release) :
//! `cargo test --release -p server --test load -- --nocapture`.

#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use se_command::CommandHistory;
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, server_tool_defs};

fn post(
    addr: SocketAddr,
    token: &str,
    session: Option<&str>,
    body: &Value,
) -> (Option<String>, Vec<Value>) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\
         Authorization: Bearer {token}\r\n",
        addr.port(),
        body.len()
    );
    if let Some(s) = session {
        head.push_str(&format!("Mcp-Session-Id: {s}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
        let text = String::from_utf8_lossy(&raw);
        if text.contains("\"jsonrpc\"") && text.ends_with("\n\n") {
            break;
        }
        if text.starts_with("HTTP/1.1 202")
            && text.contains("\r\n\r\n")
            && !text.contains("chunked")
        {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let session_id = text.lines().find_map(|l| {
        l.to_ascii_lowercase()
            .starts_with("mcp-session-id:")
            .then(|| l[15..].trim().to_owned())
    });
    let messages = text
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str(d.trim()).ok())
        .collect();
    (session_id, messages)
}

struct Ai {
    addr: SocketAddr,
    token: String,
    session: Option<String>,
    id: u64,
}

impl Ai {
    fn new(addr: SocketAddr, token: String) -> Self {
        let (session, msgs) = post(
            addr,
            &token,
            None,
            &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}}}),
        );
        assert_eq!(msgs[0]["result"]["serverInfo"]["name"], "simpleengine");
        post(
            addr,
            &token,
            session.as_deref(),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        Self {
            addr,
            token,
            session,
            id: 1,
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let (_, msgs) = post(
            self.addr,
            &self.token,
            self.session.as_deref(),
            &json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}),
        );
        msgs.into_iter().find(|m| m["id"] == self.id).unwrap()["result"].clone()
    }

    /// Appelle un outil et renvoie son résultat JSON.
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let result = self.request("tools/call", json!({"name": tool, "arguments": args}));
        assert_eq!(result["isError"], json!(false), "{tool} : {result}");
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        serde_json::from_str(text).unwrap()
    }
}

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
        thread::sleep(Duration::from_secs(5));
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
    assert!(
        f(m200, "tick_ms_max") < 50.0,
        "200 bots : tick trop long {m200}"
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
