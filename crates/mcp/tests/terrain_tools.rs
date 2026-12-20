//! Phase 26 : outils MCP du terrain sur une petite carte (recette JSON écrite par l'IA),
//! modifications annulables, erreurs lisibles.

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
            content
                .into_iter()
                .find_map(|c| match c {
                    ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                    _ => None,
                })
                .unwrap_or(Value::Null)
        })
    }

    fn height(&mut self, x: f32, z: f32) -> f64 {
        let v = self
            .call(
                "terrain_height_at",
                json!({"path": "t/ile.seterrain", "points": [[x, z]]}),
            )
            .unwrap();
        v["samples"][0]["height"].as_f64().unwrap()
    }
}

#[test]
fn ai_edits_terrain_with_recipe_and_undo() {
    let assets = std::env::temp_dir().join(format!("se_mcp_terrain_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    let mut rig = Rig {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: assets.clone(),
    };
    let path = "t/ile.seterrain";
    let recipe = json!({
        "size": [512, 512], "resolution": 4, "seed": 7, "water_level": 0,
        "features": [
            {"type": "island", "center": [0, 0], "radius": 200},
            {"type": "hill", "center": [0, 0], "radius": 120, "height": 60.5}
        ]
    });
    let created = rig
        .call("terrain_create", json!({"path": path, "recipe": recipe}))
        .unwrap();
    assert_eq!(created["recipe"]["features"][1]["type"], "hill");
    assert!(rig.height(0.0, 0.0) > 50.0, "sommet de la colline");
    assert!(rig.height(240.0, 240.0) < 0.0, "mer autour de l'île");

    // Erreurs lisibles.
    let err = rig
        .call("terrain_info", json!({"path": "t/absent.seterrain"}))
        .unwrap_err();
    assert!(
        err.contains("introuvable") && err.contains("t/ile.seterrain"),
        "{err}"
    );
    let err = rig
        .call(
            "terrain_create",
            json!({"path": "t/x.seterrain", "recipe": {"features": [{"type": "volcan"}]}}),
        )
        .unwrap_err();
    assert!(err.contains("mountain"), "{err}");
    let err = rig
        .call(
            "terrain_paint",
            json!({"path": path, "layer": "lave", "points": [[0, 0]], "radius": 5}),
        )
        .unwrap_err();
    assert!(err.contains("grass"), "{err}");

    // Route, rivière, peinture, grotte, sculpture.
    rig.call(
        "terrain_add_spline",
        json!({"path": path, "kind": "road", "points": [[-150, 40], [150, 40]], "width": 6}),
    )
    .unwrap();
    let road = rig
        .call(
            "terrain_height_at",
            json!({"path": path, "points": [[0, 40]]}),
        )
        .unwrap();
    assert_eq!(road["samples"][0]["layer"], "road");
    rig.call(
        "terrain_paint",
        json!({"path": path, "layer": "snow", "points": [[0, -60]], "radius": 20}),
    )
    .unwrap();
    let cave = rig
        .call(
            "terrain_add_cave",
            json!({"path": path, "near": [0, 0], "length": 40, "radius": 4}),
        )
        .unwrap();
    assert!(cave["result"]["holes"].as_u64().unwrap() > 0, "{cave}");
    let before = rig.height(-100.0, -100.0);
    rig.call("terrain_sculpt", json!({"path": path, "kind": "raise", "points": [[-100, -100]], "radius": 30, "strength": 12.5})).unwrap();
    assert!((rig.height(-100.0, -100.0) - before - 12.5).abs() < 0.5);
    let info = rig.call("terrain_info", json!({"path": path})).unwrap();
    assert_eq!(info["roads"], 1);
    assert_eq!(info["caves"].as_array().unwrap().len(), 1);

    // Undo de l'éditeur : la sculpture disparaît du fichier (et du cache).
    rig.history
        .undo(
            &mut rig.engine.world,
            &rig.engine.registry,
            CommandSource::Editor,
        )
        .unwrap();
    assert!((rig.height(-100.0, -100.0) - before).abs() < 0.01);

    // Cuisson : entités créées, recuire demande confirmation.
    let baked = rig
        .call(
            "terrain_bake",
            json!({"path": path, "chunk_size": 256, "texture_size": 32, "lods": 2}),
        )
        .unwrap();
    assert_eq!(baked["chunks"].as_array().unwrap().len(), 4);
    assert!(baked["entities"].as_array().unwrap().len() >= 6, "{baked}");
    assert!(assets.join("t/ile_baked/chunk_0_0_lod1.glb").exists());
    let err = rig.call("terrain_bake", json!({"path": path})).unwrap_err();
    assert!(err.contains("confirmation requise"), "{err}");
    let again = rig.call("terrain_bake", json!({"path": path, "chunk_size": 256, "texture_size": 32, "lods": 2, "confirm": true})).unwrap();
    assert_eq!(
        again["entities"].as_array().unwrap().len(),
        baked["entities"].as_array().unwrap().len(),
        "pas de doublons"
    );
    std::fs::remove_dir_all(&assets).ok();
}
