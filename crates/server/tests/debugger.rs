//! Validation phase 58 (débogueur) : **un point d'arrêt arrête un script serveur**.
//!
//! Un vrai serveur de jeu (UDP + ressources + MCP HTTP) exécute le script serveur d'une
//! ressource qui déplace un PNJ. Une IA, uniquement par MCP, pose un point d'arrêt : le PNJ
//! s'immobilise alors que le serveur continue de répondre ; elle lit la pile, évalue une
//! expression, reprend (`debug_continue`), avance pas à pas, puis retire le point d'arrêt.

#![allow(clippy::unwrap_used)]

mod common;

use std::thread;
use std::time::{Duration, Instant};

use common::Ai;
use se_command::CommandHistory;
use se_mcp::{McpConfig, McpLog, McpServer, RunState};
use se_net::ServerConfig;
use serde_json::{Value, json};
use server::{GameServer, ServerMcp, ServerSetup, server_tool_defs};

const MANIFEST: &str = r#"version = 1
name = "demo"
server_scripts = ["server/pnj.luau"]
"#;

const PNJ: &str = r#"--!strict
-- Script serveur : déplace le PNJ vers la droite.
function on_tick(dt: number)
    for _, id in world.query("Name", "Transform") do
        if entity.get(id, "Name") == "pnj" then
            local t = entity.get(id, "Transform")
            t.translation[1] += 2 * dt
            entity.set(id, "Transform", t)
        end
    end
end
"#;

const SCRIPT: &str = "demo/server/pnj.luau";

fn x_of(ai: &mut Ai, id: &Value) -> f64 {
    ai.call("get_component", json!({"id": id, "name": "Transform"}))["translation"][0]
        .as_f64()
        .unwrap()
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "attente trop longue : {what}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn breakpoint_stops_a_server_script() {
    let root = std::env::temp_dir().join(format!("se_server_debug_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let res = root.join("resources/demo");
    std::fs::create_dir_all(res.join("server")).unwrap();
    std::fs::write(res.join("demo.seres"), MANIFEST).unwrap();
    std::fs::write(res.join("server/pnj.luau"), PNJ).unwrap();

    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut game = GameServer::with_setup(
        &config,
        ServerSetup {
            resources: Some(&root.join("resources")),
            ..ServerSetup::default()
        },
    )
    .unwrap();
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
        assets_root: root.clone(),
    });

    let ai = thread::spawn(move || {
        let mut ai = Ai::new(mcp_addr, token);
        let created = ai.call(
            "create_entity",
            json!({"components": {"Name": "pnj", "Transform": {"translation": [0, 0]}}}),
        );
        let id = created["id"].clone();
        wait_until("le PNJ avance", || x_of(&mut ai, &id) > 0.2);

        // Lignes possibles, puis point d'arrêt sur `entity.set` (ligne 8).
        let lines = ai.call("debug_lines", json!({"path": SCRIPT}));
        assert_eq!(lines["lines"], json!([3, 4, 5, 6, 7, 8]));
        let refused = ai.request(
            "tools/call",
            json!({"name": "debug_set_breakpoint", "arguments": {"path": SCRIPT, "line": 9}}),
        );
        assert_eq!(refused["isError"], json!(true));
        let text = refused["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("lignes possibles les plus proches : 8"),
            "{text}"
        );
        ai.call("debug_set_breakpoint", json!({"path": SCRIPT, "line": 8}));

        let mut state = Value::Null;
        wait_until("arrêt au point d'arrêt", || {
            state = ai.call("debug_state", json!({}));
            !state["paused"].is_null()
        });
        let paused = &state["paused"];
        assert_eq!(paused["file"], SCRIPT);
        assert_eq!(paused["line"], 8);
        assert_eq!(paused["reason"], "breakpoint");
        assert_eq!(paused["stack"][0]["function"], "on_tick");

        // Le script est figé : le PNJ ne bouge plus, mais le serveur répond toujours.
        let frozen = x_of(&mut ai, &id);
        let ticks_before = ai.call("server_metrics", json!({}))["ticks"].clone();
        thread::sleep(Duration::from_millis(600));
        assert_eq!(x_of(&mut ai, &id), frozen, "le PNJ a bougé pendant l'arrêt");
        let ticks_after = ai.call("server_metrics", json!({}))["ticks"].clone();
        assert_ne!(
            ticks_before, ticks_after,
            "le serveur doit continuer à tourner"
        );

        // Évaluation dans l'environnement du script serveur, avec l'API du moteur.
        let v = ai.call("debug_eval", json!({"expression": "type(on_tick)"}));
        assert_eq!(v["value"], "function");
        let v = ai.call(
            "debug_eval",
            json!({"expression": format!("entity.get({id}, \"Name\")")}),
        );
        assert_eq!(v["value"], "pnj");

        // Reprise : le tick se termine (le PNJ avance) puis on s'arrête de nouveau.
        ai.call("debug_continue", json!({}));
        wait_until("le PNJ avance après reprise", || {
            x_of(&mut ai, &id) > frozen
        });
        wait_until("nouvel arrêt", || {
            !ai.call("debug_state", json!({}))["paused"].is_null()
        });

        // Pas à pas : prochaine ligne exécutée (fin de la boucle, ligne 4 suivante).
        ai.call("debug_step", json!({}));
        let mut line = Value::Null;
        wait_until("arrêt pas à pas", || {
            let s = ai.call("debug_state", json!({}));
            line = s["paused"]["line"].clone();
            s["paused"]["reason"] == "step"
        });
        assert!(line.as_u64().unwrap() >= 3, "{line}");

        // On retire tout : le script repart.
        let cleared = ai.call("debug_clear_breakpoint", json!({}));
        assert_eq!(cleared["breakpoints"], json!([]));
        ai.call("debug_continue", json!({}));
        let resumed = x_of(&mut ai, &id);
        wait_until("le PNJ repart", || x_of(&mut ai, &id) > resumed + 0.2);
        assert!(ai.call("debug_state", json!({}))["paused"].is_null());
    });

    let deadline = Instant::now() + Duration::from_secs(60);
    while !ai.is_finished() {
        game.poll();
        assert!(Instant::now() < deadline, "test trop long");
        thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    ai.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
}
