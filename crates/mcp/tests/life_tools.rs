//! Phase 52 : l'IA pilote la life sim (besoins, activités, relations) uniquement par MCP,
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
fn l_ia_pilote_la_life_sim_par_mcp() {
    let names: Vec<&str> = tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "life_spawn",
        "life_status",
        "life_do",
        "life_interact",
        "life_relations",
        "life_make_object",
    ] {
        assert!(names.contains(&t), "outil {t} absent");
    }
    let mut rig = rig();
    let mut new = |name: &str| {
        let id = rig.ok("create_entity", json!({ "components": { "Name": name } }))["id"]
            .as_u64()
            .unwrap();
        rig.ok("life_spawn", json!({ "entity": id, "autonomy": false }));
        id
    };
    let ana = new("ana");
    let leo = new("leo");
    let bed = rig.ok("create_entity", json!({ "components": { "Name": "lit" } }))["id"]
        .as_u64()
        .unwrap();
    rig.ok(
        "life_make_object",
        json!({ "entity": bed, "activities": ["dormir"] }),
    );
    // Dormir demande un lit ; le lit est ensuite occupé.
    let err = rig
        .call("life_do", json!({ "entity": ana, "activity": "dormir" }))
        .unwrap_err();
    assert!(err.contains("objet"), "{err}");
    rig.ok(
        "life_do",
        json!({ "entity": ana, "activity": "dormir", "object": bed }),
    );
    let err = rig
        .call(
            "life_do",
            json!({ "entity": leo, "activity": "dormir", "object": bed }),
        )
        .unwrap_err();
    assert!(err.contains("occupé"), "{err}");
    rig.ok("undo", json!({}));
    let status = rig.ok("life_status", json!({ "entity": ana }));
    assert!(status["activity"].is_null(), "{status}");
    // Flirter trop tôt est refusé ; discuter crée le lien.
    let r = rig.ok(
        "life_interact",
        json!({ "entity": ana, "target": leo, "interaction": "flirter" }),
    );
    assert_eq!(r["accepted"], json!(false));
    let r = rig.ok(
        "life_interact",
        json!({ "entity": ana, "target": leo, "interaction": "discuter" }),
    );
    assert_eq!(r["accepted"], json!(true));
    let rel = rig.ok("life_relations", json!({ "entity": leo }));
    assert!(
        rel[ana.to_string()]["friendship"].as_f64().unwrap() > 0.0,
        "{rel}"
    );
    let defs = rig.ok("life_definitions", json!({}));
    assert!(defs["activities"].as_array().unwrap().len() >= 5);
}
