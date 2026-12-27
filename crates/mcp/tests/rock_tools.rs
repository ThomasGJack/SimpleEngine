//! Phase 198 : « une vallée de montagne avec une falaise en strates » par MCP : créer, vérifier,
//! regarder, annuler d'un coup.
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
}

#[test]
fn a_sentence_makes_a_country_of_rock_and_undoes_in_one_go() {
    let assets = std::env::temp_dir().join(format!("se_mcp_roches_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(&assets).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_terrain::install_terrain_solids(&mut engine, assets.clone()).unwrap();
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    let mut rig = Rig {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: assets.clone(),
    };
    // Objets de la scène seulement : le monde range aussi ses ressources dans des entités.
    let count = |rig: &Rig| {
        let world = &rig.engine.world;
        (world.iter_entities())
            .filter(|e| rig.engine.registry.has_any(world, e.id()))
            .count()
    };
    let empty = count(&rig);

    let vague = rig
        .call("rock_create", json!({ "description": "une jolie prairie" }))
        .unwrap_err();
    assert!(vague.contains("basalte"), "{vague}");

    let made = rig
        .call(
            "rock_create",
            json!({
                "description": "une vallée de montagne avec une falaise en strates",
                "size": 1000, "seed": 2
            }),
        )
        .unwrap();
    println!("{:#}", made["rock"]);
    println!("{:#}", made["suggested_screenshots"]);
    assert_eq!(made["rock"]["landscape"], "vallée de montagne");
    assert!(made["rock"]["rocks"].as_array().unwrap().len() >= 4);
    assert_eq!(made["suggested_screenshots"].as_array().unwrap().len(), 3);
    assert!(count(&rig) > empty);

    let again = rig
        .call("rock_create", json!({ "description": "un canyon" }))
        .unwrap_err();
    assert!(again.contains("confirm"), "{again}");

    let state = rig.call("rock_check", json!({ "seconds": 5 })).unwrap();
    println!("{state:#}");
    assert!(state["blocks"].as_u64().unwrap() > 50);
    assert_eq!(state["blocks_floating"], 0);
    assert_eq!(state["blocks_that_moved"]["count"], 0);

    rig.history
        .undo(
            &mut rig.engine.world,
            &rig.engine.registry,
            CommandSource::Editor,
        )
        .unwrap();
    assert_eq!(count(&rig), empty);
    assert!(!assets.join("terrains/roches.seterrain").exists());
    let _ = std::fs::remove_dir_all(&assets);
}
