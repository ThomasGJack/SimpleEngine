//! Phase 50 : l'IA pilote la survie (récolte, chasse, besoins vitaux) uniquement par MCP,
//! et chaque action est annulable.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_gameplay::{GameplayConfig, install};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request, tool_defs};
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
            let text: String = content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    _ => None,
                })
                .collect();
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        })
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        match self.call(tool, args.clone()) {
            Ok(v) => v.get("result").cloned().unwrap_or(v),
            Err(e) => panic!("{tool} {args} : {e}"),
        }
    }
}

fn rig() -> Rig {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/resources");
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(&root)).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    Rig {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: root,
    }
}

#[test]
fn l_ia_pilote_la_survie_par_mcp() {
    let names: Vec<&str> = tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "survival_spawn_player",
        "survival_status",
        "survival_gather",
        "survival_attack",
        "survival_plant",
        "survival_time",
    ] {
        assert!(names.contains(&t), "outil {t} absent");
    }
    let mut rig = rig();
    let me = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "ia", "Transform": { "translation": [0.0, 0.0] } } }),
    )["id"]
        .as_u64()
        .unwrap();
    rig.ok("survival_spawn_player", json!({ "entity": me }));
    assert_eq!(
        rig.ok("survival_status", json!({ "entity": me }))["health"],
        json!(100.0)
    );

    // Trop loin : refus explicite ; à portée : récolte, puis annulation.
    let far = rig.ok(
        "survival_place",
        json!({ "what": "node", "kind": "arbre", "x": 10.0 }),
    )["entity"]
        .as_u64()
        .unwrap();
    let err = rig
        .call("survival_gather", json!({ "entity": me, "node": far }))
        .unwrap_err();
    assert!(err.contains("trop loin"), "{err}");
    let tree = rig.ok(
        "survival_place",
        json!({ "what": "node", "kind": "arbre", "x": 1.0 }),
    )["entity"]
        .as_u64()
        .unwrap();
    rig.ok("survival_gather", json!({ "entity": me, "node": tree }));
    assert_eq!(
        rig.ok("inventory_count", json!({ "entity": me, "item": "bois" })),
        json!(2)
    );
    rig.ok("undo", json!({}));
    assert_eq!(
        rig.ok("inventory_count", json!({ "entity": me, "item": "bois" })),
        json!(0)
    );

    // Chasse : butin, expérience, évènement « killed » pour les quêtes.
    let rabbit = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "lapin", "Creature": { "kind": "lapin", "health": 20.0 },
            "Transform": { "translation": [1.0, 1.0] } } }),
    )["id"]
        .as_u64()
        .unwrap();
    let hit = rig.ok("survival_attack", json!({ "entity": me, "target": rabbit }));
    assert_eq!(hit["killed"], json!(false));
    let hit = rig.ok("survival_attack", json!({ "entity": me, "target": rabbit }));
    assert_eq!(hit["killed"], json!(true), "{hit}");
    assert_eq!(
        rig.ok(
            "inventory_count",
            json!({ "entity": me, "item": "viande_crue" })
        ),
        json!(1)
    );
    let ev = rig.ok("events_since", json!({ "kind": "killed" }));
    assert_eq!(ev["events"].as_array().unwrap().len(), 1);

    // Manger fait remonter la faim ; l'heure est lisible.
    rig.ok(
        "inventory_give",
        json!({ "entity": me, "item": "pomme", "count": 1 }),
    );
    rig.ok("survival_eat", json!({ "entity": me, "item": "pomme" }));
    let t = rig.ok("survival_time", json!({}));
    assert_eq!(t["day"], json!(0));
    assert!(rig.log.entries().any(|e| e.tool == "survival_attack"));
}
