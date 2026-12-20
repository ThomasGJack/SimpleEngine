//! Phase 54 : l'IA pilote les PNJ (cerveaux, mémoire, dialogue) et le directeur uniquement par MCP,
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
fn l_ia_pilote_les_pnj_par_mcp() {
    let names: Vec<&str> = tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "npc_spawn",
        "npc_spawn_many",
        "npc_talk",
        "npc_say",
        "npc_stats",
        "director_trigger",
    ] {
        assert!(names.contains(&t), "outil {t} absent");
    }
    let mut rig = rig();
    let guard = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "garde" } }),
    )["id"]
        .as_u64()
        .unwrap();
    rig.ok("npc_spawn", json!({ "entity": guard, "brain": "garde", "persona": "Garde fatigué, méfiant envers les étrangers." }));
    let err = rig
        .call("npc_spawn", json!({ "entity": guard, "brain": "dragon" }))
        .unwrap_err();
    assert!(err.contains("villageois"), "{err}");
    // Le directeur alerte les gardes ; l'annulation remet la variable.
    let fired = rig.ok("director_trigger", json!({ "event": "brigands" }));
    assert_eq!(fired["npcs"], json!(1));
    assert_eq!(
        rig.ok("npc_status", json!({ "npc": guard }))["vars"]["alerte"],
        json!(100.0)
    );
    rig.ok("undo", json!({}));
    assert_eq!(
        rig.ok("npc_status", json!({ "npc": guard }))["vars"]["alerte"],
        json!(0.0)
    );
    // Mémoire et dialogue : le prompt contient le souvenir pertinent.
    rig.ok(
        "npc_remember",
        json!({ "npc": guard, "text": "Un voleur a fui vers le moulin", "importance": 8 }),
    );
    let talk = rig.ok(
        "npc_talk",
        json!({ "npc": guard, "speaker": "Ana", "text": "As-tu vu le voleur ?" }),
    );
    assert!(
        talk["prompt"].as_str().unwrap().contains("moulin"),
        "{talk}"
    );
    rig.ok(
        "npc_say",
        json!({ "npc": guard, "text": "Il est parti vers le moulin, file !" }),
    );
    let mem = rig.ok("npc_memories", json!({ "npc": guard, "query": "moulin" }));
    assert!(mem["memories"].as_array().unwrap().len() >= 3, "{mem}");
    // Une foule en un appel.
    let crowd = rig.ok(
        "npc_spawn_many",
        json!({ "brain": "villageois", "count": 200, "radius": 30.0 }),
    );
    assert_eq!(crowd["count"], json!(200));
}
