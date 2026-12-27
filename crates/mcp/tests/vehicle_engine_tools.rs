//! Blocs moteur par MCP (phase 219) : une phrase suffit, puis pièce par pièce.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
}

impl Session {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let assets = std::env::temp_dir();
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx.try_recv().unwrap()?;
        let found = content.into_iter().find_map(|c| match c {
            ToolContent::Json(v) => Some(v),
            ToolContent::Text(t) => serde_json::from_str(&t).ok(),
            ToolContent::Png(_) => None,
        });
        Ok(found.unwrap_or_default())
    }

    fn engine(&mut self, args: Value) -> Value {
        self.call("vehicle_engine", args.clone())
            .unwrap_or_else(|e| panic!("{args} : {e}"))
    }
}

#[test]
fn a_beginner_gets_a_v8_from_one_sentence() {
    let mut s = Session::new();
    let car = json!({ "preset": "propulsion", "position": [0, 0, 0] });
    let id = s.call("vehicle_spawn", car).unwrap()["id"].clone();
    let before = s.engine(json!({ "id": id }));
    let v8 = s.engine(json!({ "id": id, "describe": "un V8 6,2 L avec double sortie sport" }));
    assert_eq!(v8["engine"], "V8 6,2 L");
    assert_eq!(v8["settings"]["exhaust"]["outlets"], 2);
    assert!(v8["power_ch"].as_f64() > before["power_ch"].as_f64());
    for m in v8["sound"].as_array().unwrap() {
        let (hz, heard) = (
            m["firing_hz"].as_f64().unwrap(),
            m["heard_hz"].as_f64().unwrap(),
        );
        assert!((heard / hz - 1.0).abs() < 0.01, "{m}");
    }
    // La pièce 3D est la même : huit cylindres, deux silencieux.
    let seen = s
        .call("vehicle_mechanics", json!({ "id": id, "parts": "exhaust" }))
        .unwrap();
    assert_eq!(seen["engine"]["type"], "V8");
    assert!(
        seen["parts"].to_string().contains("chassis.silencer_2"),
        "{seen}"
    );

    let blown = s.engine(
        json!({ "id": id, "change": { "supercharger": 1, "exhaust": { "muffler_l": 0 } } }),
    );
    assert!(blown["power_ch"].as_f64().unwrap() > 1.3 * v8["power_ch"].as_f64().unwrap());
    s.call("undo", json!({})).unwrap();
    assert_eq!(s.engine(json!({ "id": id }))["power_ch"], v8["power_ch"]);
    s.call("undo", json!({})).unwrap();
    assert_eq!(
        s.engine(json!({ "id": id }))["power_ch"],
        before["power_ch"]
    );

    // Froid, il chauffe dès qu'il tourne.
    let cold = s.engine(json!({ "id": id, "celsius": 5 }));
    assert_eq!(cold["celsius"], 5);
}

#[test]
fn a_moto_a_bare_engine_and_the_list() {
    let mut s = Session::new();
    let list = s.engine(json!({}));
    assert_eq!(list["blocks"].as_array().unwrap().len(), 19);
    let alone = s.engine(json!({ "block": "v8-sport", "position": [3, 0, 0] }));
    let seen = s
        .call(
            "get_component",
            json!({ "id": alone["id"], "name": "Model3d" }),
        )
        .unwrap();
    assert!(seen.to_string().contains("@atelier/moteur-1-1-8"), "{seen}");

    let moto =
        json!({ "name": "essai", "example": "moto", "position": [0, 1, 0], "confirm": true });
    let id = s.call("vehicle_design", moto).unwrap()["id"].clone();
    s.engine(json!({ "id": id, "block": "moto-v2" }));
    let count = |s: &mut Session| {
        let all = s
            .call("query_entities", json!({ "with": ["Parent", "Model3d"] }))
            .unwrap()
            .to_string();
        all.matches("\"id\":").count()
    };
    assert_eq!(count(&mut s), 1);
    // Changer de moteur garde un seul objet.
    let quick = s.engine(json!({ "id": id, "describe": "4 cylindres 1000 cm3 sport" }));
    assert_eq!(quick["engine"], "4 cylindres en ligne 1,0 L");
    assert_eq!(count(&mut s), 1);

    let error = s
        .call("vehicle_engine", json!({ "change": { "wear": 1 } }))
        .unwrap_err();
    assert!(error.contains("id"), "{error}");
    let error = s
        .call("vehicle_engine", json!({ "id": id, "describe": "bleu" }))
        .unwrap_err();
    assert!(error.contains("V8 6,2 L"), "{error}");
}
