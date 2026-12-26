//! Phase 197 : « une rivière qui descend de la montagne à la mer », puis une crue, puis mille ans,
//! le tout par MCP.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::{CommandHistory, CommandSource};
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
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("ia", tool, args);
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
            (content.into_iter())
                .find_map(|c| match c {
                    ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                    _ => None,
                })
                .unwrap_or(Value::Null)
        })
    }

    fn play(&mut self, seconds: u32) {
        for _ in 0..seconds * 20 {
            self.engine.tick();
        }
        let faults = self.engine.take_new_faults();
        assert!(faults.is_empty(), "{faults:?}");
    }
}

fn within(of: &Value) -> bool {
    let value = of["value"].as_f64().unwrap();
    (of["expected"][0].as_f64().unwrap()..=of["expected"][1].as_f64().unwrap()).contains(&value)
}

#[test]
fn a_sentence_a_flood_and_a_thousand_years() {
    let assets = std::env::temp_dir().join(format!("se_mcp_riviere_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(&assets).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_terrain::install_terrain_solids(&mut engine, assets.clone()).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    let mut rig = Rig {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: assets.clone(),
    };
    let none = rig.call("river_flood", json!({})).unwrap_err();
    assert!(none.contains("river_create"), "{none}");

    let made = rig
        .call(
            "river_create",
            json!({ "description": "une rivière qui descend de la montagne à la mer", "seed": 3 }),
        )
        .unwrap();
    println!("{:#}", made["river"]);
    println!("{:#}", made["suggested_screenshots"]);
    let river = &made["river"];
    assert_eq!(river["flows_uphill_at"], 0);
    assert_eq!(made["flows_in_game"], true, "{}", made["understood"]);
    assert!(river["source_altitude"].as_f64().unwrap() > 60.0);
    assert!(within(&river["bend_radius_over_width"]), "{river}");
    assert_eq!(made["suggested_screenshots"].as_array().unwrap().len(), 2);
    let again = rig.call("river_create", json!({})).unwrap_err();
    assert!(again.contains("confirm"), "{again}");

    rig.play(5);
    let state = rig.call("river_check", json!({})).unwrap();
    println!("{:#}", state["in_game"]);
    assert!(state["in_game"]["bed_under_water"].as_f64().unwrap() > 0.95);

    rig.call("river_flood", json!({ "minutes": 0.5, "strength": 3 }))
        .unwrap();
    rig.play(30);
    let state = rig.call("river_check", json!({})).unwrap();
    println!("{:#}", state["in_game"]);
    let ground = &state["in_game"]["ground"];
    assert!(ground["dug_cubic_meters"].as_f64().unwrap() > 50.0);
    assert!(ground["lost_share"].as_f64().unwrap().abs() < 0.01);

    let aged = rig.call("river_age", json!({ "years": 1000 })).unwrap();
    println!("{} s, {}", aged["seconds"], aged["river"]);
    assert!(aged["lost_share"].as_f64().unwrap() < 0.01);
    assert_eq!(aged["river"]["years"], 1000.0);
    rig.play(2);

    // Chaque geste s'annule d'un coup.
    for _ in 0..3 {
        rig.history
            .undo(
                &mut rig.engine.world,
                &rig.engine.registry,
                CommandSource::Editor,
            )
            .unwrap();
    }
    assert!(!assets.join("terrains/riviere.seterrain").exists());
    let _ = std::fs::remove_dir_all(&assets);
}
