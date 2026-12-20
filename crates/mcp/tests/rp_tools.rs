//! Phase 51 : l'IA pilote le RP (propriétés, téléphone, centrale, police, soins) uniquement par MCP,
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
fn l_ia_pilote_le_rp_par_mcp() {
    let names: Vec<&str> = tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "estate_buy",
        "phone_sms",
        "phone_emergency",
        "dispatch_accept",
        "police_fine",
        "police_arrest",
        "medic_revive",
    ] {
        assert!(names.contains(&t), "outil {t} absent");
    }
    // Les outils de parcelles du monde modifiable (phase 29) restent distincts.
    assert!(names.contains(&"property_create"));
    let mut rig = rig();
    let new = |rig: &mut Rig, name: &str| {
        let id = rig.ok("create_entity", json!({ "components": { "Name": name } }))["id"]
            .as_u64()
            .unwrap();
        rig.ok("phone_give", json!({ "entity": id }));
        rig.ok("wallet_grant", json!({ "entity": id, "coins": 2000 }));
        id
    };
    let alice = new(&mut rig, "alice");
    let bob = new(&mut rig, "bob");
    let cop = new(&mut rig, "agent");
    rig.ok("job_join", json!({ "entity": cop, "job": "policier" }));
    let house = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "villa" } }),
    )["id"]
        .as_u64()
        .unwrap();
    rig.ok(
        "estate_create",
        json!({ "entity": house, "price": 1500, "name": "Villa" }),
    );
    rig.ok("estate_buy", json!({ "buyer": alice, "estate": house }));
    assert_eq!(rig.ok("wallet_get", json!({ "entity": alice })), json!(500));
    // Fermée à clé : Bob ne rentre pas, la police peut perquisitionner.
    let err = rig
        .call("estate_enter", json!({ "entity": bob, "estate": house }))
        .unwrap_err();
    assert!(err.contains("fermée"), "{err}");
    let raid = rig.ok(
        "estate_enter",
        json!({ "entity": cop, "estate": house, "force": true }),
    );
    assert_eq!(raid["forced"], json!(true));
    // SMS et appel d'urgence traité par la police.
    rig.ok(
        "phone_sms",
        json!({ "entity": bob, "to": format!("555-{alice:04}"), "text": "Belle maison !" }),
    );
    let inbox = rig.ok("phone_get", json!({ "entity": alice }));
    assert_eq!(inbox["messages"], json!(1));
    let call = rig.ok(
        "phone_emergency",
        json!({ "entity": alice, "service": "police", "suspect": bob }),
    )["call"]
        .as_u64()
        .unwrap();
    let err = rig
        .call("dispatch_accept", json!({ "responder": bob, "call": call }))
        .unwrap_err();
    assert!(err.contains("policier"), "{err}");
    rig.ok("dispatch_accept", json!({ "responder": cop, "call": call }));
    rig.ok(
        "police_fine",
        json!({ "officer": cop, "target": bob, "amount": 100 }),
    );
    assert_eq!(rig.ok("wallet_get", json!({ "entity": bob })), json!(1900));
    rig.ok("undo", json!({}));
    assert_eq!(rig.ok("wallet_get", json!({ "entity": bob })), json!(2000));
    rig.ok(
        "police_arrest",
        json!({ "officer": cop, "target": bob, "seconds": 30 }),
    );
    let err = rig
        .call("estate_buy", json!({ "buyer": bob, "estate": house }))
        .unwrap_err();
    assert!(err.contains("prison"), "{err}");
    rig.ok("dispatch_close", json!({ "responder": cop, "call": call }));
    let audit = rig.ok("economy_audit", json!({}));
    assert_eq!(audit["coin_mismatch"], json!(0), "{audit}");
}
