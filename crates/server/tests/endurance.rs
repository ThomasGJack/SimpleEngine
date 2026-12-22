//! Phase 142 par MCP : une IA lance un court essai d'endurance (vrais processus, vraie base,
//! une coupure et un serveur tué), le suit, l'arrête et lit le rapport. Ignoré sans
//! `SE_TEST_DATABASE_URL` (obligatoire avec `SE_REQUIRE_DB=1`), voir `reconnect.rs`.

#![allow(clippy::unwrap_used)]

mod common;

use std::net::SocketAddr;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::Ai;
use se_mcp::McpConfig;
use serde_json::json;

#[test]
fn an_ai_runs_a_short_endurance_trial() {
    let Some(url) = std::env::var("SE_TEST_DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
    else {
        assert!(
            std::env::var("SE_REQUIRE_DB").as_deref() != Ok("1"),
            "SE_REQUIRE_DB=1 mais SE_TEST_DATABASE_URL est absente"
        );
        eprintln!("SE_TEST_DATABASE_URL absente : essai d'endurance ignoré");
        return;
    };
    let dir = std::env::temp_dir().join(format!("se_endurance_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = McpConfig::with_client("claude-code");
    config.save(&dir.join("mcp.toml")).unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_server"))
        .current_dir(&dir)
        .args(["--port", "0", "--no-database", "--no-admin-web", "--mcp"])
        .args(["--mcp-config", "mcp.toml", "--mcp-port", &port.to_string()])
        .args(["--save-dir", "sauvegarde", "--seconds", "170"])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let begin = Instant::now();
    while std::net::TcpStream::connect(addr).is_err() {
        assert!(begin.elapsed() < Duration::from_secs(30), "MCP absent");
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut ai = Ai::new(addr, config.clients[0].token.clone());
    let error = ai.call_error("endurance_status", json!({}));
    assert!(error.contains("endurance_start"), "{error}");
    let error = ai.call_error("endurance_start", json!({ "bots": 10 }));
    assert!(error.contains("database"), "{error}");
    let started = ai.call(
        "endurance_start",
        json!({ "hours": 0.02, "bots": 20, "players": 4, "cut_every": 40, "restarts": 1,
                "database": url }),
    );
    assert_eq!(started["plan"]["bots"], 20);
    assert!(started["cuts_planned"].as_u64().unwrap() >= 1, "{started}");
    // Arrêté dès que les joueurs sont revenus de la première coupure.
    let mut stopped = false;
    let report = loop {
        std::thread::sleep(Duration::from_secs(2));
        let ready = std::path::Path::new(started["dir"].as_str().unwrap())
            .join("rapport.json")
            .exists();
        if ready {
            let report = ai.call("endurance_status", json!({}));
            if report["finished"] == true {
                break report;
            }
            if !stopped && report["cuts"][0]["back_after"].is_number() {
                let stop = ai.call("endurance_stop", json!({}));
                assert_eq!(stop["dir"], started["dir"]);
                stopped = true;
            }
        }
        assert!(
            begin.elapsed() < Duration::from_secs(165),
            "essai trop long"
        );
    };
    server.kill().unwrap();
    server.wait().unwrap();
    println!("{report:#}");
    assert_eq!(report["items_lost"], 0, "{report:#}");
    assert_eq!(report["sessions_lost"], 0, "{report:#}");
    assert!(stopped, "{report:#}");
    assert_eq!(report["stopped_early"], true);
    assert_eq!(report["wrong_in_database"], 0, "{report:#}");
    assert!(report["items_seen"].as_u64().unwrap() > 100, "{report:#}");
    assert_ne!(report["passed"], false, "{report:#}");
    assert!(dir.join(".simpleengine/endurance").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}
