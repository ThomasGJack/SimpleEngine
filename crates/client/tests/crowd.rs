//! Phase 33 : l'IA crée une foule de 1000 personnages animés par MCP, la capture, lit les
//! statistiques (aucune pose CPU, peu d'appels de dessin), change les réglages (couleurs de
//! débogage, budget) puis annule.
//!
//! Rendu GPU réel (lavapipe en CI). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre `mcp_foule.png` et `mcp_foule_lod.png`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = assets();
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let reply = self.call(tool, args).unwrap();
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap()
    }

    fn screenshot(&mut self, name: &str) -> Option<Vec<u8>> {
        let reply = match self.call("screenshot", json!({"width": 1280, "height": 720})) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {err}");
                return None;
            }
            Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
        };
        let png = reply.into_iter().find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        })?;
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(png)
    }
}

#[test]
fn ai_spawns_and_tunes_a_thousand_character_crowd() {
    let mut session = Session {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(assets(), TextureFilter::Linear),
    };
    let err = session.call("crowd_stats", json!({})).unwrap_err();
    assert!(err.contains("crowd_spawn_test"), "{err}");
    let err = session
        .call("crowd_settings_set", json!({"settings": {"budget": 3}}))
        .unwrap_err();
    assert!(err.contains("detailed_budget"), "{err}");

    let settings = session.json("crowd_settings_get", json!({}));
    assert_eq!(settings["version"], 1);

    session
        .call("crowd_spawn_test", json!({"count": 1000, "friends": 3}))
        .unwrap();
    let Some(_) = session.screenshot("mcp_foule") else {
        return;
    };
    let stats = session.json("crowd_stats", json!({}));
    println!("{stats}");
    assert_eq!(stats["total"], 1000);
    assert_eq!(
        stats["cpu_pose_samples"], 0,
        "aucune pose calculée sur le CPU"
    );
    assert!(stats["draw_calls"].as_u64().unwrap() <= 7, "{stats}");
    assert!(stats["friends"].as_u64().unwrap() >= 1, "{stats}");

    // Amis : colonne centrale des 3 premiers rangs (32 colonnes, IDs dans l'ordre de
    // création), puis réglages de débogage relus à chaud.
    let reply = session
        .call(
            "crowd_set_friends",
            json!({"ids": [17, 49, 81], "clear": true}),
        )
        .unwrap();
    assert!(
        matches!(&reply[0], ToolContent::Text(t) if t.contains("3 marque(s) retirée(s)")),
        "{reply:?}"
    );
    let changed = session.json(
        "crowd_settings_set",
        json!({"settings": {"debug_colors": true, "detailed_budget": 20}}),
    );
    assert_eq!(changed["detailed_budget"], 20);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    session.screenshot("mcp_foule_lod").unwrap();
    let stats = session.json("crowd_stats", json!({}));
    assert!(stats["per_level"][0].as_u64().unwrap() <= 23, "{stats}");
    assert_eq!(stats["friends"], 3, "{stats}");
    // Annule l'écriture de crowd.toml : le fichier du dépôt revient à son contenu.
    session.call("undo", json!({})).unwrap();
    let text = std::fs::read_to_string(assets().join("crowd.toml")).unwrap();
    assert!(text.contains("debug_colors = false"), "{text}");
}
