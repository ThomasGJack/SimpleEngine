//! Phase 192 : « est-ce que mon moteur est toujours fidèle ? », uniquement par les outils MCP.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx.try_recv().unwrap()?;
        Ok(content
            .into_iter()
            .filter_map(|c| match c {
                ToolContent::Text(t) => Some(t),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// Lance les mesures et attend le tableau.
    fn board(&mut self, args: Value) -> Value {
        self.call("fidelity_check", args).unwrap();
        let start = Instant::now();
        loop {
            let value: Value =
                serde_json::from_str(&self.call("fidelity_board", json!({})).unwrap()).unwrap();
            if value["running"] != json!(true) {
                return value;
            }
            // Le moteur n'attend pas : il continue ses ticks pendant les mesures.
            self.engine.tick();
            assert!(start.elapsed() < Duration::from_secs(120));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn an_ai_learns_what_is_wrong_and_why() {
    let base = std::env::temp_dir().join(format!("se-fidelite-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("assets")).unwrap();
    std::fs::create_dir_all(base.join("fidelity")).unwrap();
    // Une référence propre au jeu, fausse exprès.
    std::fs::write(
        base.join("fidelity/jeu.seref"),
        r#"
version = 1
id = "jeu"
title = "Mon jeu"

[[line]]
id = "chute"
title = "Chute de deux secondes"
expected = 25.0
unit = "m"
tolerance = "2 %"
source = "essai"
probe = "physics"
measure = "fall/distance"
"#,
    )
    .unwrap();
    let mut rig = Rig {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: base.join("assets"),
    };
    let nothing = rig.call("fidelity_board", json!({})).unwrap_err();
    assert!(nothing.contains("fidelity_check"), "{nothing}");

    let board = rig.board(json!({ "subject": "physique" }));
    assert_eq!(board["subjects"][0]["verdict"], "fidèle", "{board}");
    assert_eq!(board["red_lines"], json!([]));

    let board = rig.board(json!({ "subject": "jeu" }));
    let red = &board["red_lines"][0];
    assert_eq!(red["id"], "jeu/chute", "{board}");
    assert!(red["probable_cause"].as_str().unwrap().len() > 10);

    // Frottement trop fort : deux lignes, avec la dernière version juste.
    let board = rig.board(json!({ "subject": "physique", "defect": "friction" }));
    let red: Vec<&str> = board["red_lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(red, ["physique/pente-angle", "physique/pente-frottement"]);
    let lines: Value = serde_json::from_str(
        &rig.call("fidelity_board", json!({ "subject": "physique" }))
            .unwrap(),
    )
    .unwrap();
    assert!(lines["lines"].as_array().unwrap().len() > 15);

    let refused = rig
        .call(
            "fidelity_accept",
            json!({ "line": "physique/pente-angle", "reason": "essai", "confirm": true }),
        )
        .unwrap_err();
    assert!(refused.contains("hors tolérance"), "{refused}");
    for (args, hint) in [
        (json!({ "mode": "lent" }), "short, full"),
        (json!({ "defect": "vent" }), "friction, lamp, sound"),
        (json!({ "qualities": ["parfaite"] }), "ultra"),
    ] {
        let error = rig.call("fidelity_check", args).unwrap_err();
        assert!(error.contains(hint), "{error}");
    }
    rig.call("fidelity_check", json!({ "subject": "lune" }))
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let error = rig.call("fidelity_board", json!({})).unwrap_err();
    assert!(error.contains("physique"), "{error}");
    let _ = std::fs::remove_dir_all(&base);
}
