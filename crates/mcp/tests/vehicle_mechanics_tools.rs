//! Mécanique visible par MCP (phase 183) : voir, démonter, mettre en panne, réparer, annuler.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Session {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets: std::env::temp_dir(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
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
        let found = content.into_iter().find_map(|c| match c {
            ToolContent::Json(v) => Some(v),
            ToolContent::Text(t) => serde_json::from_str(&t).ok(),
            ToolContent::Png(_) => None,
        });
        Ok(found.unwrap_or_default())
    }

    fn see(&mut self, id: &Value, mut args: Value) -> Value {
        args["id"] = id.clone();
        self.call("vehicle_mechanics", args.clone())
            .unwrap_or_else(|e| panic!("{args} : {e}"))
    }

    fn run_a_second(&mut self) {
        self.engine.run_ticks(20);
    }

    fn refused(&mut self, id: &Value, mut args: Value) -> String {
        args["id"] = id.clone();
        self.call("vehicle_mechanics", args).unwrap_err()
    }
}

#[test]
fn a_whole_repair_by_voice() {
    let mut s = Session::new();
    let car = json!({ "preset": "propulsion", "position": [0, 0, 0] });
    let id = s.call("vehicle_spawn", car).unwrap()["id"].clone();
    // Vue éclatée, puis la troisième au ralenti.
    let seen = s.see(&id, json!({ "view": "exploded" }));
    assert_eq!(seen["view"]["exploded"], 1.0);
    assert_eq!(seen["view"]["labels"], true);
    let seen = s.see(&id, json!({ "gear": 3, "slow_motion": 0.05 }));
    assert_eq!(seen["gearbox"]["asked_gear"], 3);
    s.run_a_second();
    let seen = s.see(&id, json!({}));
    assert_eq!(seen["gearbox"]["gear"], 3);
    assert_eq!(seen["view"]["exploded"], 1.0, "la vue reste ouverte");
    // Un moteur au choix, dans les limites annoncées.
    let seen = s.see(&id, json!({ "cylinders": 8, "layout": "v" }));
    assert_eq!(seen["engine"]["type"], "V8");
    let error = s.refused(&id, json!({ "cylinders": 40 }));
    assert!(error.contains("12"), "{error}");
    // Une pièce se nomme en court ; une faute de frappe rend les pièces proches.
    let error = s.refused(&id, json!({ "remove": "pistn_2" }));
    assert!(error.contains("engine.piston_2"), "{error}");
    let seen = s.see(&id, json!({ "remove": "piston_2" }));
    assert_eq!(seen["removed"], json!(["engine.piston_2"]));
    let broken = s.see(&id, json!({ "faults": { "belt": true, "gear": 2 } }));
    assert!(broken["health"]["power_steering"] == false);
    s.call("undo", json!({})).unwrap();
    let back = s.see(&id, json!({}));
    assert_eq!(back["faults"]["belt"], false, "{back}");
    let fixed = s.see(&id, json!({ "repair": true }));
    assert_eq!(fixed["health"]["torque_percent"], 100.0);
    // Seules les voitures en ont une, et une boîte n'a que ses rapports.
    let error = s.refused(&id, json!({ "gear": 8 }));
    assert!(error.contains("5 rapports"), "{error}");
    let boat = json!({ "kind": "boat", "position": [30, 0, 0] });
    if let Ok(boat) = s.call("vehicle_spawn", boat) {
        let error = s.refused(&boat["id"].clone(), json!({ "view": "hood" }));
        assert!(error.contains("voitures"), "{error}");
    }
}
