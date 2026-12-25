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

/// Le JSON d'une réponse, sans le résumé qui le suit.
fn first_json(text: &str) -> Value {
    serde_json::Deserializer::from_str(text)
        .into_iter()
        .next()
        .unwrap()
        .unwrap()
}

const CAR_LINES: [(&str, &str); 3] = [
    ("voiture/freinage", "/stop_m/measured"),
    ("voiture/virage", "/corner_g/measured"),
    ("voiture/rayon", "/corner_radius_m/measured"),
];

/// Les bancs lancés un par un et le tableau rendent les mêmes valeurs.
#[test]
fn the_board_gives_the_values_of_each_tool() {
    let base = std::env::temp_dir().join(format!("se-fidelite-pareil-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("assets")).unwrap();
    let mut rig = Rig {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: base.join("assets"),
    };
    let lines = |rig: &mut Rig, subject: &str| -> Vec<Value> {
        rig.board(json!({ "subject": subject }));
        let text = rig
            .call("fidelity_board", json!({ "subject": subject }))
            .unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        value["lines"].as_array().unwrap().clone()
    };
    let same = |a: f64, b: &Value| (a - b.as_f64().unwrap()).abs() <= 1e-3 * a.abs().max(1e-3);

    let car = lines(&mut rig, "voiture");
    let of = |lines: &[Value], id: &str| {
        lines
            .iter()
            .find(|l| l["id"] == id)
            .unwrap_or_else(|| panic!("{id} : {lines:?}"))["measured"]
            .as_f64()
            .unwrap()
    };
    let bench = first_json(&rig.call("vehicle_bench", json!({})).unwrap());
    for (id, value) in CAR_LINES {
        let value = bench.pointer(value).unwrap();
        assert!(same(of(&car, id), value), "{id} : {value}");
    }

    let sounds = lines(&mut rig, "sons");
    let check = first_json(&rig.call("world_sound_check", json!({})).unwrap());
    let mut found = 0;
    for measure in check["measures"].as_array().unwrap() {
        found += usize::from(sounds.iter().any(|l| {
            l["measured"]
                .as_f64()
                .is_some_and(|m| same(m, &measure["measured"]))
        }));
    }
    assert_eq!(found, check["measures"].as_array().unwrap().len());

    // Dix essais de la phase 179.
    let trials = lines(&mut rig, "essais");
    let reports = se_trials::run(
        "all",
        se_trials::REFERENCE_RATE,
        &se_physics::Physics3dConfig::default(),
    )
    .unwrap();
    let mut wanted: Vec<f64> = reports
        .iter()
        .flat_map(|r| &r.lines)
        .filter(|l| l.kind != se_trials::Kind::Indicative)
        .map(|l| l.measured)
        .collect();
    let mut found: Vec<f64> = (trials.iter())
        .map(|l| l["measured"].as_f64().unwrap())
        .collect();
    wanted.sort_by(f64::total_cmp);
    found.sort_by(f64::total_cmp);
    assert_eq!(wanted.len(), found.len());
    for (a, b) in wanted.iter().zip(&found) {
        assert!((a - b).abs() < 1e-3, "{a} {b}");
    }
    let _ = std::fs::remove_dir_all(&base);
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
