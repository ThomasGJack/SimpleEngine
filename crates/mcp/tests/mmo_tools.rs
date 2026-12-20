//! Phase 53 : l'IA pilote le MMO (groupe, donjon instancié, hôtel des ventes) uniquement par MCP,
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
fn l_ia_pilote_le_mmo_par_mcp() {
    let names: Vec<&str> = tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "party_create",
        "dungeon_enter",
        "dungeon_status",
        "mmo_attack",
        "mmo_heal",
        "auction_list",
        "auction_buy",
    ] {
        assert!(names.contains(&t), "outil {t} absent");
    }
    let mut rig = rig();
    let hero = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "heros", "Inventory": { "capacity": 10 } } }),
    )["id"]
        .as_u64()
        .unwrap();
    rig.ok(
        "mmo_set_class",
        json!({ "entity": hero, "class": "guerrier" }),
    );
    let party = rig.ok("party_create", json!({ "leader": hero }))["party"]
        .as_u64()
        .unwrap();
    let inst = rig.ok(
        "dungeon_enter",
        json!({ "party": party, "dungeon": "caverne" }),
    );
    let instance = inst["instance"].as_u64().unwrap();
    let wolf = inst["monsters"][0].as_u64().unwrap();
    let hit = rig.ok("mmo_attack", json!({ "entity": hero, "target": wolf }));
    assert_eq!(hit["health"], json!(232.0));
    // Recharge d'une seconde ; l'annulation rend ses PV au loup.
    let err = rig
        .call("mmo_attack", json!({ "entity": hero, "target": wolf }))
        .unwrap_err();
    assert!(err.contains("recharge"), "{err}");
    rig.ok("undo", json!({}));
    let st = rig.ok("dungeon_status", json!({ "instance": instance }));
    assert_eq!(st["monsters"][0]["health"], json!(250.0), "{st}");
    rig.ok("dungeon_leave", json!({ "entity": hero }));
    // Hôtel des ventes.
    rig.ok(
        "inventory_give",
        json!({ "entity": hero, "item": "os", "count": 5 }),
    );
    rig.ok("wallet_grant", json!({ "entity": hero, "coins": 100 }));
    let l = rig.ok(
        "auction_list",
        json!({ "seller": hero, "item": "os", "count": 5, "price": 40 }),
    );
    assert_eq!(l["deposit"], json!(2));
    assert_eq!(
        rig.ok("inventory_count", json!({ "entity": hero, "item": "os" })),
        json!(0)
    );
    let buyer = rig.ok("create_entity", json!({ "components": { "Name": "acheteur", "Inventory": { "capacity": 5 }, "Wallet": { "coins": 50 } } }))["id"]
        .as_u64()
        .unwrap();
    rig.ok(
        "auction_buy",
        json!({ "buyer": buyer, "listing": l["listing"] }),
    );
    assert_eq!(
        rig.ok("inventory_count", json!({ "entity": buyer, "item": "os" })),
        json!(5)
    );
    assert_eq!(rig.ok("wallet_get", json!({ "entity": hero })), json!(138));
}
