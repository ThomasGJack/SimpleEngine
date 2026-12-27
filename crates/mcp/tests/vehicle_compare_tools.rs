//! Phase 208 par MCP : « compare cet avion à la référence » rend la table et l'image.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

fn call(engine: &mut Engine, args: Value) -> Result<(Value, Vec<u8>), String> {
    let (request, mut rx) = McpRequest::new("test", "vehicle_compare", args);
    let mut ctx = ToolContext {
        engine,
        history: &mut CommandHistory::default(),
        run: &mut RunState { paused: true },
        log: &mut McpLog::default(),
        assets_root: &PathBuf::from("."),
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, request);
    let (mut table, mut image) = (Value::Null, Vec::new());
    for content in rx.try_recv().unwrap()? {
        match content {
            ToolContent::Json(v) => table = v,
            ToolContent::Text(t) => table = serde_json::from_str(&t).unwrap(),
            ToolContent::Png(png) => image = png,
        }
    }
    Ok((table, image))
}

#[test]
fn crafts_are_compared_with_real_trials() {
    let mut engine = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut engine).unwrap();
    let dir = std::env::var_os("SE_COMPARE_CAPTURES").map(PathBuf::from);
    for (args, lines, overlays) in [
        (json!({ "preset": "chasseur" }), 7, 5),
        (json!({ "trial": "sections" }), 6, 2),
        (json!({ "trial": "tanker" }), 2, 1),
        (json!({ "preset": "cargo" }), 4, 2),
        (json!({ "preset": "avion-ecole" }), 11, 3),
        (json!({ "preset": "voilier" }), 8, 3),
    ] {
        let (table, image) = call(&mut engine, args.clone()).unwrap();
        println!("{args} {table:#}");
        assert_eq!(table["passed"], true, "{table:#}");
        assert_eq!(table["lines"].as_array().unwrap().len(), lines, "{args}");
        assert_eq!(table["overlays"].as_array().unwrap().len(), overlays);
        assert!(image.starts_with(b"\x89PNG"));
        if let Some(dir) = &dir {
            let name = table["vehicle"].as_str().unwrap();
            std::fs::write(dir.join(format!("{name}-{lines}.png")), &image).unwrap();
        }
    }
    let error = call(&mut engine, json!({ "preset": "berline" })).unwrap_err();
    assert!(error.contains("sections"), "{error}");
}
