//! Validation de la phase 39 : « l'IA bannit un bot tricheur sur demande et un rollback
//! restaure son inventaire ».
//!
//! Un bot triche (son inventaire passe de 10 à 999 999 pièces d'or). L'IA, par les outils
//! MCP appelés en HTTP comme le ferait Claude, le retrouve, lit son historique, choisit
//! l'état d'avant la triche, fait le rollback (inventaire restauré), puis le bannit. On
//! vérifie aussi : ban d'un vrai joueur UDP (expulsé, reconnexion refusée avec la raison),
//! console web (jetons, rôles, /metrics Prometheus), panneau en jeu (commande `/announce`
//! envoyée par un client avec son jeton d'admin), et `sanctions.json` sur disque.
//!
//! `cargo test -p server --test admin -- --nocapture`

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use common::Ai;
use se_command::CommandHistory;
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, NoticeKind, ServerConfig};
use serde_json::{Value, json};
use server::{AdminSetup, GameServer, ServerMcp, ServerSetup, server_tool_defs};

const OWNER: &str = "jeton-de-thomas";
const MODERATOR: &str = "jeton-du-modo";

/// Requête HTTP brute vers la console web : (code, corps).
fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> (u16, String) {
    let body = body.map(Value::to_string).unwrap_or_default();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n{auth}\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = stream.read_to_string(&mut raw);
    let code = raw[9..12].parse().unwrap();
    let body = raw
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_owned())
        .unwrap_or_default();
    (code, body)
}

fn gold(player: &Value) -> i64 {
    player["inventory"]["or"].as_i64().unwrap_or(-1)
}

enum Step {
    Ai(Value),
    WebCheck,
}

#[test]
fn ai_bans_cheating_bot_and_rollback_restores_inventory() {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se_admin_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let admin_toml = dir.join("admin.toml");
    std::fs::write(
        &admin_toml,
        format!(
            "version = 1\nhistory_interval = 1\n\n[web]\nport = 0\n\n\
             [[admins]]\nname = \"Thomas\"\nrole = \"owner\"\ntoken_sha256 = \"{}\"\n\n\
             [[admins]]\nname = \"Modo\"\nrole = \"moderator\"\ntoken_sha256 = \"{}\"\n",
            se_admin::hash_token(OWNER),
            se_admin::hash_token(MODERATOR)
        ),
    )
    .unwrap();

    let mut config = ServerConfig::load(assets.join("server.seserver")).unwrap();
    config.bind = [127, 0, 0, 1].into();
    config.port = 0;
    let mut game = GameServer::with_setup(
        &config,
        ServerSetup {
            admin: AdminSetup {
                config: Some(admin_toml),
                data_dir: Some(dir.join("admin")),
                web_port: Some(0),
                web_bind: None,
                no_web: false,
            },
            ..ServerSetup::default()
        },
    )
    .unwrap();
    let web = game
        .admin
        .web
        .as_ref()
        .expect("console web démarrée")
        .addr();
    let mut mcp_config = McpConfig::with_client("claude-code");
    mcp_config.port = 0;
    let mcp_token = mcp_config.clients[0].token.clone();
    let mcp = McpServer::start_http_with_tools(mcp_config, server_tool_defs()).unwrap();
    let mcp_addr = mcp.addr().unwrap();
    game.mcp = Some(ServerMcp {
        server: mcp,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets_root: assets,
    });

    // 5 bots avec un inventaire honnête (composant Data, comme les scripts de jeu).
    let ids = game.net.spawn_bots(&mut game.engine.world, 5);
    let inventory = |or: i64, epee: i64| {
        let mut m = serde_json::Map::new();
        m.insert(
            "inventaire".into(),
            json!({ "or": or, "potions": 2, "épée légendaire": epee }),
        );
        se_script::Data(m)
    };
    for id in &ids {
        let entity = game.net.viewer_info(*id).unwrap().entity;
        game.engine
            .world
            .entity_mut(entity)
            .insert(inventory(10, 0));
    }
    let cheater = game.net.viewer_info(ids[2]).unwrap();
    println!("tricheur caché : {} (ID {})", cheater.name, cheater.net_id);

    let udp = game.net.local_addr().unwrap();
    let mut alice = NetClient::connect(ClientOptions::new(udp, "Alice")).unwrap();
    let mut bob = NetClient::connect(ClientOptions::new(udp, "Bob")).unwrap();
    let mut alice_again: Option<NetClient> = None;

    let mut last = Instant::now();
    let mut pump = |game: &mut GameServer, clients: &mut [&mut NetClient]| {
        game.poll();
        let now = Instant::now();
        for c in clients.iter_mut() {
            c.update(now - last, MoveInput::default());
        }
        last = now;
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    };
    // 2,5 s de jeu honnête : l'historique enregistre des états (un par seconde ici).
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2500) {
        pump(&mut game, &mut [&mut alice, &mut bob]);
    }
    assert_eq!(alice.state(), &ClientState::Connected);
    assert_eq!(bob.state(), &ClientState::Connected);
    // La triche : l'or du bot explose.
    game.engine
        .world
        .entity_mut(cheater.entity)
        .insert(inventory(999_999, 50));
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        pump(&mut game, &mut [&mut alice, &mut bob]);
    }

    // L'IA, en langage naturel : « trouve le tricheur, rends-lui son inventaire et bannis-le ».
    let (tx, rx) = mpsc::channel::<Step>();
    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, mcp_token);
        let tools = ai.request("tools/list", json!({}));
        let names: Vec<String> = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect();
        for t in [
            "admin_find_player",
            "admin_rollback",
            "admin_ban",
            "admin_player_history",
        ] {
            assert!(names.iter().any(|n| n == t), "{t} absent");
        }
        let all = ai.call("admin_find_player", json!({}));
        let players = all["players"].as_array().unwrap();
        let suspect = players.iter().max_by_key(|p| gold(p)).unwrap().clone();
        let name = suspect["name"].as_str().unwrap().to_owned();
        assert_eq!(gold(&suspect), 999_999);
        // Historique : dernier état où l'or était normal.
        let history = ai.call("admin_player_history", json!({ "player": name }));
        let states = history["states"].as_array().unwrap();
        let honest = states
            .iter()
            .rev()
            .find(|s| s["Data"]["inventaire"]["or"].as_i64() == Some(10))
            .expect("un état d'avant la triche")
            .clone();
        let rolled = ai.call(
            "admin_rollback",
            json!({ "player": name, "at": honest["at"] }),
        );
        assert_eq!(rolled["Data"]["inventaire"]["or"], 10, "{rolled}");
        let after = ai.call("admin_find_player", json!({ "query": name }));
        let restored = &after["players"][0];
        assert_eq!(gold(restored), 10, "inventaire restauré : {after}");
        assert_eq!(restored["inventory"]["épée légendaire"], 0);
        let banned = ai.call(
            "admin_ban",
            json!({ "player": name, "reason": "triche : or multiplié par 100 000" }),
        );
        assert_eq!(banned["sanction"]["kind"], "ban");
        // Un vrai joueur, banni 1 h.
        ai.call(
            "admin_ban",
            json!({ "player": "alice", "seconds": 3600, "reason": "insultes" }),
        );
        let sanctions = ai.call("admin_sanctions", json!({}));
        tx.send(Step::Ai(
            json!({ "cheater": name, "sanctions": sanctions, "rolled": rolled }),
        ))
        .unwrap();
        let alerts = ai.call("admin_alerts", json!({}));
        assert!(alerts["alerts"].as_array().unwrap().len() >= 2, "{alerts}");
        tx.send(Step::WebCheck).unwrap();
    });

    let deadline = Instant::now() + Duration::from_secs(60);
    let mut report: Option<Value> = None;
    let mut web_done = false;
    while !ai.is_finished() || !web_done {
        pump(&mut game, &mut [&mut alice, &mut bob]);
        if let Some(a2) = alice_again.as_mut() {
            game.poll();
            a2.update(Duration::from_millis(1), MoveInput::default());
        }
        match rx.try_recv() {
            Ok(Step::Ai(v)) => {
                report = Some(v);
                alice_again = Some(NetClient::connect(ClientOptions::new(udp, "Alice")).unwrap());
            }
            Ok(Step::WebCheck) => web_done = true,
            Err(_) => {}
        }
        assert!(Instant::now() < deadline, "test trop long");
    }
    ai.join().unwrap();
    let report = report.unwrap();
    println!("rapport IA : {report}");
    assert_eq!(report["cheater"], cheater.name);
    assert!(
        game.net.viewer_info(cheater.net_id).is_none(),
        "bot banni retiré du jeu"
    );

    // Alice : expulsée avec le message, puis reconnexion refusée (« banni … insultes »).
    let start = Instant::now();
    let mut alice_again = alice_again.unwrap();
    while start.elapsed() < Duration::from_secs(5)
        && !matches!(alice_again.state(), ClientState::Rejected(_))
    {
        pump(&mut game, &mut [&mut alice, &mut bob, &mut alice_again]);
    }
    match alice.state() {
        ClientState::Rejected(m) => assert!(m.contains("insultes"), "{m}"),
        other => panic!("Alice devait être expulsée : {other:?}"),
    }
    match alice_again.state() {
        ClientState::Rejected(m) => {
            println!("reconnexion d'Alice refusée : {m}");
            assert!(m.contains("banni") && m.contains("insultes"), "{m}");
        }
        other => panic!("Alice ne devait pas pouvoir revenir : {other:?}"),
    }

    // Panneau en jeu : Bob est modérateur (jeton) et fait une annonce ; un faux jeton est refusé.
    assert!(bob.send_admin(MODERATOR, "/announce Redémarrage à 4 h"));
    assert!(bob.send_admin("faux", "/kick Bob"));
    assert!(bob.send_admin(MODERATOR, "/ban Bob"));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) && bob.notices().len() < 4 {
        pump(&mut game, &mut [&mut bob]);
    }
    let notices: Vec<(NoticeKind, String)> = bob
        .notices()
        .iter()
        .map(|n| (n.kind, n.message.clone()))
        .collect();
    println!("messages reçus par Bob : {notices:?}");
    assert!(notices.contains(&(NoticeKind::Announce, "Redémarrage à 4 h".into())));
    assert!(
        notices
            .iter()
            .any(|(k, m)| *k == NoticeKind::Admin && m.contains("refusé"))
    );
    assert!(
        notices
            .iter()
            .any(|(k, m)| *k == NoticeKind::Admin && m.contains("ne permet pas"))
    );
    assert_eq!(bob.state(), &ClientState::Connected);

    // Console web : jetons et rôles, sur un fil à part (le jeu continue de tourner).
    let web_thread = thread::spawn(move || {
        assert_eq!(http(web, "GET", "/api/state", None, None).0, 401);
        let (code, page) = http(web, "GET", "/", None, None);
        assert_eq!(code, 200);
        assert!(page.contains("SimpleEngine · Administration"));
        let (code, state) = http(web, "GET", "/api/state", Some(OWNER), None);
        assert_eq!(code, 200, "{state}");
        let state: Value = serde_json::from_str(&state).unwrap();
        assert_eq!(state["me"]["role"], "owner");
        assert_eq!(state["sanctions"].as_array().unwrap().len(), 2);
        let (code, body) = http(
            web,
            "POST",
            "/api/call",
            Some(MODERATOR),
            Some(&json!({ "tool": "admin_unban", "args": { "player": "Alice" } })),
        );
        assert_eq!(code, 403, "{body}");
        assert!(body.contains("ne permet pas"), "{body}");
        let (code, body) = http(
            web,
            "POST",
            "/api/call",
            Some(OWNER),
            Some(&json!({ "tool": "admin_unban", "args": { "player": "Alice" } })),
        );
        assert_eq!(code, 200, "{body}");
        let (code, metrics) = http(web, "GET", "/metrics", Some(OWNER), None);
        assert_eq!(code, 200);
        metrics
    });
    while !web_thread.is_finished() {
        pump(&mut game, &mut [&mut bob]);
    }
    let metrics = web_thread.join().unwrap();
    assert!(metrics.contains("se_bans_total{server="), "{metrics}");
    assert!(
        metrics.contains("se_bans_active{server=\"Arène SimpleEngine\"} 1"),
        "{metrics}"
    );
    assert!(
        metrics.contains("se_rollbacks_total{server=\"Arène SimpleEngine\"} 1"),
        "{metrics}"
    );

    // Sanctions persistées sur disque (redémarrage du serveur = ban conservé).
    let file = std::fs::read_to_string(dir.join("admin/sanctions.json")).unwrap();
    assert!(
        file.contains(&cheater.name) && file.contains("\"version\": 1"),
        "{file}"
    );
    assert!(!file.contains("Alice"), "Alice débannie : {file}");
    let _ = std::fs::remove_dir_all(&dir);
}
