//! Phase 112, par MCP : une ville avec des piétons, des caisses qui tombent et des objets
//! immobiles donne le même état, au bit près, sur un seul fil et sur tous les cœurs.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_physics::{Physics3dConfig, install_physics3d};
use serde_json::{Value, json};

struct Ai {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Ai {
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (request, rx) = McpRequest::new("test", tool, args);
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
        rx.blocking_recv()
            .unwrap()
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }
}

fn assets() -> PathBuf {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::temp_dir().join(format!("se_tick_fils_{}", std::process::id()));
    for rel in [
        "models/personnage_lod0.glb",
        "models/personnage_lod1.glb",
        "models/personnage_lod2.glb",
        "crowd.toml",
    ] {
        let to = dir.join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(repo.join(rel), to).unwrap();
    }
    dir
}

#[test]
fn a_city_is_identical_with_one_or_all_threads() {
    let mut ai = Ai {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: assets(),
    };
    install_physics3d(&mut ai.engine, Physics3dConfig::default()).unwrap();
    ai.call(
        "city_generate",
        json!({ "params": { "seed": 7, "size": [200, 200], "floors": [2, 4] }, "confirm": true }),
    );
    ai.call("nav_build", json!({}));
    // Assez de piétons pour que les passes se partagent entre les fils ; un quart suit un
    // flow field commun.
    for (seed, count, mode) in [(1, 900, "path"), (2, 300, "flow")] {
        ai.call(
            "crowd_spawn",
            json!({ "count": count, "seed": seed, "model": "models/personnage_lod0.glb",
                    "mode": mode, "min": [-100, -100], "max": [100, 100] }),
        );
    }
    for i in 0..60 {
        ai.call(
            "create_entity",
            json!({ "components": {
                "Transform3d": { "translation": [f64::from(i % 8) * 1.1, 3.0 + f64::from(i) * 0.6, 150.0],
                                 "rotation": [0.0, f64::from(i) * 9.0, 0.0], "scale": [1.0, 1.0, 1.0] },
                "RigidBody3d": { "kind": "dynamic" },
                "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
            }}),
        );
    }
    let report = ai.call(
        "tick_threads",
        json!({ "systems": "always", "check_ticks": 60 }),
    );
    assert_eq!(report["check"]["identical"], true, "{report}");
    assert_eq!(report["check"]["ticks"], 60, "{report}");
    let _ = std::fs::remove_dir_all(&ai.assets);
}
