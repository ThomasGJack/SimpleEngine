//! Phase 43 : bots pilotés par une IA (« bots LLM ») — l'IA envoie un bot à un point par
//! l'outil MCP `bot_goto`, il y marche comme un joueur et s'arrête.

#![allow(clippy::unwrap_used)]

use se_net::ServerConfig;
use serde_json::{Value, json};
use server::GameServer;

fn text(out: &[se_mcp::ToolContent]) -> String {
    out.iter()
        .map(|c| match c {
            se_mcp::ToolContent::Text(t) => t.clone(),
            se_mcp::ToolContent::Json(v) => v.to_string(),
            se_mcp::ToolContent::Png(_) => String::new(),
        })
        .collect()
}

fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn ai_walks_a_bot_to_a_point() {
    let config = ServerConfig {
        port: free_port(),
        bind: [127, 0, 0, 1].into(),
        ..ServerConfig::default()
    };
    let mut game = GameServer::new(&config).unwrap();
    let call = |game: &mut GameServer, tool: &str, args: Value| {
        let Value::Object(map) = args else { panic!() };
        server::mcp::call(game, tool, &map).map(|(c, _)| text(&c))
    };
    call(&mut game, "spawn_bots", json!({ "n": 3 })).unwrap();
    let players: Value =
        serde_json::from_str(&call(&mut game, "list_players", json!({})).unwrap()).unwrap();
    let bot = players["players"][0]["id"].as_u64().unwrap();
    let start = &players["players"][0]["position"];
    let goal = [
        (start[0].as_f64().unwrap() + 6.0).round(),
        (start[1].as_f64().unwrap() - 4.0).round(),
    ];

    let err = call(
        &mut game,
        "bot_goto",
        json!({ "id": 99_999, "target": [0, 0] }),
    )
    .unwrap_err();
    assert!(err.contains("bots existants"), "{err}");

    call(&mut game, "bot_goto", json!({ "id": bot, "target": goal })).unwrap();
    for _ in 0..400 {
        game.tick();
    }
    let players: Value =
        serde_json::from_str(&call(&mut game, "list_players", json!({})).unwrap()).unwrap();
    let row = players["players"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"].as_u64() == Some(bot))
        .unwrap()
        .clone();
    let pos = &row["position"];
    let (x, y) = (pos[0].as_f64().unwrap(), pos[1].as_f64().unwrap());
    assert!(
        (x - goal[0]).abs() < 0.6 && (y - goal[1]).abs() < 0.6,
        "le bot devait être en {goal:?}, il est en [{x}, {y}]"
    );
    assert_eq!(row["goal"], json!(goal));
    call(&mut game, "bot_goto", json!({ "id": bot, "target": null })).unwrap();
}
