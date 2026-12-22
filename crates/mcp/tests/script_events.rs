//! Phase 135 par MCP : une IA crée la porte automatique, la teste et la règle sans jouer.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_script::{ScriptHost, register_script_component, run_scripts};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_mcp_events_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scripts")).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        register_script_component(&mut engine.registry).unwrap();
        let host = ScriptHost::new(assets.join("scripts"), engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(run_scripts);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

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
        rx.try_recv().unwrap().map(|content| {
            content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let text = self.call(tool, args).unwrap();
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("{tool} : JSON attendu : {text}"))
    }

    fn door_height(&mut self) -> f64 {
        self.json("get_component", json!({ "id": 1, "name": "Transform3d" }))["translation"][1]
            .as_f64()
            .unwrap()
    }
}

#[test]
fn an_ai_builds_and_checks_an_automatic_door() {
    let mut rig = Rig::new();
    let door = include_str!("../../../assets/scripts/porte_auto.luau");
    rig.call(
        "write_script",
        json!({ "path": "porte.luau", "source": door }),
    )
    .unwrap();
    rig.call(
        "create_entity",
        json!({ "components": {
            "Name": "porte",
            "Transform3d": { "translation": [0, 1.5, 0] },
            "Script": { "path": "porte.luau" },
            "Zone": { "size": [4, 3, 4], "center": [0, 1.5, 0] },
            "Data": { "open": [0, 4.5, 0], "closed": [0, 1.5, 0] }
        }}),
    )
    .unwrap();
    rig.call(
        "create_entity",
        json!({ "components": {
            "Name": "visiteur", "Player": {}, "Transform3d": { "translation": [9, 0, 0] }
        }}),
    )
    .unwrap();
    rig.call("step", json!({ "n": 2 })).unwrap();
    assert_eq!(rig.door_height(), 1.5);

    let walk =
        |x: f64| json!({ "id": 2, "name": "Transform3d", "value": { "translation": [x, 0, 0] } });
    rig.call("set_component", walk(1.0)).unwrap();
    rig.call("step", json!({ "n": 1 })).unwrap();
    assert_eq!(rig.door_height(), 4.5, "ouverte");
    let state = rig.json("script_events", json!({ "id": 1 }));
    assert_eq!(state["entities"][0]["zone_inside"], json!([2]));

    rig.call("set_component", walk(9.0)).unwrap();
    rig.call("step", json!({ "n": 11 })).unwrap();
    let state = rig.json("script_events", json!({}));
    let timer = &state["entities"][0]["state"]["timers"][0];
    assert_eq!(timer["function"], "close");
    assert!(
        (timer["remaining"].as_f64().unwrap() - 1.5).abs() < 0.01,
        "{timer}"
    );
    rig.call("step", json!({ "n": 30 })).unwrap();
    assert_eq!(rig.door_height(), 1.5, "refermée");

    // Événement provoqué à la main, et erreurs lisibles.
    rig.call(
        "send_script_event",
        json!({ "event": "enter", "id": 1, "other": 2 }),
    )
    .unwrap();
    rig.call("step", json!({ "n": 1 })).unwrap();
    assert_eq!(rig.door_height(), 4.5);
    let e = rig
        .call("send_script_event", json!({ "event": "enter", "id": 1 }))
        .unwrap_err();
    assert!(e.contains("« other » requis"), "{e}");
    let e = rig
        .call("send_script_event", json!({ "event": "click", "id": 77 }))
        .unwrap_err();
    assert!(e.contains("77") && e.contains('2'), "{e}");
    let _ = std::fs::remove_dir_all(&rig.assets);
}
