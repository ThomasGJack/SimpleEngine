//! Phase 209 par MCP : « un moulin à eau qui fait tourner une scie », puis « pourquoi elle
//! ralentit ? » ; une pièce remplacée, une pièce posée contre une autre, un montage impossible.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_physics::Physics3dConfig;
use serde_json::{Value, json};

struct Ai {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
}

impl Ai {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        se_rope::install_ropes(&mut engine);
        se_machine::install_machines(&mut engine);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
        }
    }

    fn ask(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let mut log = McpLog::default();
        let (request, mut rx) = McpRequest::new("ia", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut log,
            assets_root: &std::env::temp_dir(),
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        Ok(match rx.try_recv().unwrap()?.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        })
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.ask(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn seconds(&mut self, s: usize) {
        for _ in 0..s {
            self.call("step", json!({ "n": 20 }));
        }
    }
}

fn part<'a>(state: &'a Value, kind: &str) -> &'a Value {
    (state["machines"][0]["parts"].as_array().unwrap())
        .iter()
        .find(|p| p["kind"] == kind)
        .unwrap_or_else(|| panic!("{kind} : {state:#}"))
}

#[test]
fn a_water_mill_saws_then_says_why_it_slows() {
    let mut ai = Ai::new();
    let made = ai.call(
        "machine_create",
        json!({ "what": "un moulin à eau qui fait tourner une scie", "position": [4, 0, 2] }),
    );
    assert_eq!(made["problems"], json!([]), "{made:#}");
    let source = made["source"].clone();
    let saw = (made["parts"].as_array().unwrap().iter())
        .find(|p| p["kind"] == "tool")
        .unwrap()["id"]
        .clone();
    ai.seconds(30);
    let free = ai.call("machine_state", json!({ "id": saw }));
    let rpm = |s: &Value| {
        (s["machines"][0]["parts"].as_array().unwrap().iter())
            .find(|p| p["id"] == saw)
            .unwrap()["rpm"]
            .as_f64()
            .unwrap()
    };
    println!("{free:#}");
    assert!(rpm(&free) > 300.0);
    assert!(part(&free, "roue à eau")["ratio_to_source"] == 1.0);
    // Un bois deux fois plus dur : la scie ralentit, et la machine dit pourquoi.
    ai.call("machine_set", json!({ "id": saw, "size": { "load": 2.5 } }));
    ai.seconds(30);
    let hard = ai.call("machine_state", json!({ "id": source }));
    let why = hard["machines"][0]["why"].as_str().unwrap().to_owned();
    println!("{why}\n{hard:#}");
    assert!(rpm(&hard) < 0.95 * rpm(&free) && !why.is_empty());
    // La scie remplacée par une meule : la machine repart.
    ai.call(
        "machine_set",
        json!({ "id": saw, "kind": "tool", "size": { "kind": "millstone", "radius": 0.5 } }),
    );
    ai.seconds(20);
    assert!(rpm(&ai.call("machine_state", json!({ "id": saw }))) > 10.0);
}

#[test]
fn parts_snap_tell_their_ratio_and_explain_a_jam() {
    let mut ai = Ai::new();
    let motor = ai.call(
        "machine_part",
        json!({ "kind": "motor", "position": [0, 1, 0] }),
    )["id"]
        .clone();
    let gear = |ai: &mut Ai, teeth: u32, to: &Value, side: [f64; 3]| {
        ai.call(
            "machine_part",
            json!({ "kind": "gear", "size": { "teeth": teeth }, "to": to, "side": side }),
        )
    };
    let a = gear(&mut ai, 12, &motor, [0.0, 0.0, 1.0]);
    assert_eq!(a["ratio_to_source"], 1.0, "{a:#}");
    let b = gear(&mut ai, 36, &a["id"], [1.0, 0.0, 0.0]);
    let c = gear(&mut ai, 60, &b["id"], [1.0, 0.0, 0.0]);
    assert_eq!(b["ratio_to_source"], -0.333, "{b:#}");
    assert_eq!(c["ratio_to_source"], 0.2, "{c:#}");
    assert_eq!(c["machine_parts"], 4);
    // La roue du milieu grandit : celle d'après recule, tout tourne encore.
    let grown = ai.call(
        "machine_set",
        json!({ "id": b["id"], "size": { "teeth": 48 } }),
    );
    assert_eq!(grown["problems"], json!([]), "{grown:#}");
    assert_eq!(grown["moved"].as_array().unwrap().len(), 2, "{grown:#}");
    // Une roue poussée de deux centimètres : la machine le dit, puis la recale.
    let at = c["position"][0].as_f64().unwrap() + 0.24 + 0.012;
    ai.call(
        "set_component",
        json!({ "id": c["id"], "name": "Transform3d",
                "value": { "translation": [at, c["position"][1], c["position"][2]] } }),
    );
    let state = ai.call("machine_state", json!({}));
    assert_eq!(state["problems"][0]["snap"], true, "{state:#}");
    let snapped = ai.call("machine_snap", json!({}));
    assert_eq!(snapped["problems"], json!([]), "{snapped:#}");
    ai.seconds(3);
    // Trois roues qui se touchent toutes ne peuvent pas tourner.
    let jam = ai.call(
        "machine_part",
        json!({ "kind": "gear", "size": { "teeth": 24 }, "to": a["id"], "side": [0, 1, 0] }),
    );
    let d = jam["id"].clone();
    let mut spec = ai.call("get_component", json!({ "id": d, "name": "MachinePart" }));
    spec["links"] = json!([{ "to": a["id"], "by": "belt" }, { "to": b["id"], "by": "belt" }]);
    let set = ai.ask(
        "set_component",
        json!({ "id": d, "name": "MachinePart", "value": spec }),
    );
    println!("{set:?}");
    let state = ai.call("machine_state", json!({}));
    println!("{:#}", state["problems"]);
    assert!(!state["problems"].as_array().unwrap().is_empty());
    // Une pièce inconnue nomme celles qui existent.
    let error = ai
        .ask("machine_part", json!({ "kind": "roue" }))
        .unwrap_err();
    assert!(error.contains("gear"), "{error}");
    let error = ai
        .ask("machine_create", json!({ "what": "un grille-pain" }))
        .unwrap_err();
    assert!(error.contains("moulin"), "{error}");
}

#[test]
fn a_crane_from_one_word_lifts_and_undoes_in_one_go() {
    let mut ai = Ai::new();
    let before = se_command::existing_ids(&mut ai.engine.world).len();
    let made = ai.call("machine_create", json!({ "what": "une grue" }));
    assert_eq!(made["problems"], json!([]), "{made:#}");
    let args = made["how"]["lever"]["args"].clone();
    ai.call("machine_set", args);
    ai.seconds(10);
    let state = ai.call("machine_state", json!({}));
    println!("{}", state["machines"][0]["why"]);
    let drum = part(&state, "tambour")["rpm"].as_f64().unwrap();
    assert!(drum.abs() > 1.0, "{state:#}");
    ai.call("undo", json!({}));
    ai.call("undo", json!({}));
    assert_eq!(se_command::existing_ids(&mut ai.engine.world).len(), before);
}
