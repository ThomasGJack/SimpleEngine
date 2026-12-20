//! Phase 48 : l'IA pilote l'inventaire, la fabrication et l'économie uniquement par MCP,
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

fn rig() -> (Rig, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_gameplay_mcp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("ferme/data")).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    install(&mut engine, GameplayConfig::new(&dir)).unwrap();
    (
        Rig {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets: dir.clone(),
        },
        dir,
    )
}

#[test]
fn l_ia_cree_une_economie_par_mcp() {
    let names: Vec<&str> = tool_defs().iter().map(|t| t.name).collect();
    for t in [
        "inventory_give",
        "trade_exchange",
        "craft_start",
        "shop_buy",
        "economy_audit",
        "data_define_item",
    ] {
        assert!(names.contains(&t), "outil {t} absent");
    }

    let (mut rig, dir) = rig();
    // L'IA invente ses objets et une recette (fichier de données écrit, actif tout de suite).
    for (id, value) in [("bois", 2), ("planche", 1), ("pomme", 3)] {
        rig.ok(
            "data_define_item",
            json!({ "file": "ferme/data/objets.json", "item": { "id": id, "value": value } }),
        );
    }
    rig.ok("data_define_recipe", json!({ "file": "ferme/data/objets.json", "recipe": {
        "id": "planches", "inputs": [{ "item": "bois", "count": 1 }], "outputs": [{ "item": "planche", "count": 4 }] } }));
    let saved = std::fs::read_to_string(dir.join("ferme/data/objets.json")).unwrap();
    assert!(saved.contains("\"planches\"") && saved.contains("\"version\": 1"));

    let alice = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "alice", "Inventory": { "capacity": 4 } } }),
    )["id"]
        .as_u64()
        .unwrap();
    let bob = rig.ok("create_entity", json!({ "components": { "Name": "bob" } }))["id"]
        .as_u64()
        .unwrap();
    rig.ok("inventory_open", json!({ "entity": bob, "capacity": 4 }));
    rig.ok(
        "inventory_give",
        json!({ "entity": alice, "item": "bois", "count": 3 }),
    );
    rig.ok("wallet_grant", json!({ "entity": bob, "coins": 50 }));
    rig.ok("wallet_grant", json!({ "entity": alice, "coins": 1 }));

    // Fabrication immédiate.
    let made = rig.ok(
        "craft_start",
        json!({ "entity": alice, "recipe": "planches", "times": 2 }),
    );
    assert_eq!(made["done"], json!(true));
    assert_eq!(
        rig.ok(
            "inventory_count",
            json!({ "entity": alice, "item": "planche" })
        ),
        json!(8)
    );

    // Échange atomique, puis tentative impossible : rien ne bouge.
    rig.ok("trade_exchange", json!({ "a": alice, "b": bob, "a_items": [{ "item": "planche", "count": 5 }], "b_coins": 20 }));
    let err = rig
        .call("trade_exchange", json!({ "a": alice, "b": bob, "a_items": [{ "item": "planche", "count": 50 }], "b_coins": 1 }))
        .unwrap_err();
    assert!(err.contains("pas assez de « planche »"), "{err}");
    assert_eq!(rig.ok("wallet_get", json!({ "entity": alice })), json!(21));
    assert_eq!(
        rig.ok(
            "inventory_count",
            json!({ "entity": bob, "item": "planche" })
        ),
        json!(5)
    );

    // Erreur lisible : objet inconnu → liste des objets existants.
    let err = rig
        .call("inventory_give", json!({ "entity": alice, "item": "epee" }))
        .unwrap_err();
    assert!(err.contains("bois, planche, pomme"), "{err}");

    // Boutique.
    let shop = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "marchand" } }),
    )["id"]
        .as_u64()
        .unwrap();
    rig.ok(
        "shop_open",
        json!({ "entity": shop, "entries": [{ "item": "pomme", "stock": 10 }], "coins": 30 }),
    );
    let bought = rig.ok(
        "shop_buy",
        json!({ "buyer": bob, "shop": shop, "item": "pomme", "count": 2 }),
    );
    assert!(bought["cost"].as_i64().unwrap() >= 6);
    let audit = rig.ok("economy_audit", json!({}));
    assert_eq!(audit["item_mismatches"], json!({}), "{audit}");
    assert_eq!(audit["coin_mismatch"], json!(0));

    // Annuler l'achat : pièces et pommes reviennent, l'audit reste propre.
    rig.ok("undo", json!({}));
    assert_eq!(
        rig.ok("inventory_count", json!({ "entity": bob, "item": "pomme" })),
        json!(0)
    );
    assert_eq!(rig.ok("wallet_get", json!({ "entity": bob })), json!(30));
    let audit = rig.ok("economy_audit", json!({}));
    assert_eq!(audit["coin_mismatch"], json!(0), "{audit}");

    // Les évènements sont lisibles par l'IA.
    let ev = rig.ok("events_since", json!({ "kind": "trade" }));
    assert_eq!(ev["events"].as_array().unwrap().len(), 1);
    // Le journal IA a tout noté.
    assert!(rig.log.entries().any(|e| e.tool == "trade_exchange"));
    let _ = std::fs::remove_dir_all(dir);
}
