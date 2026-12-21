//! Phase 62 : l'IA tient la boutique et les actualités du launcher uniquement par MCP. La
//! boutique débite le porte-monnaie du gameplay (phase 48) : `wallet_grant` crédite, l'audit
//! de l'économie reste exact.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::{CommandHistory, assign_ids};
use se_community::NewsFeed;
use se_core::Engine;
use se_gameplay::{GameplayConfig, Inventory, Wallet, audit, install};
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
    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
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
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    }
}

#[test]
fn ai_runs_store_and_news() {
    let assets = std::env::temp_dir().join(format!("se_mcp_community_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(assets.join("boutique/data")).unwrap();
    std::fs::write(
        assets.join("boutique/data/objets.json"),
        json!({ "version": 1, "items": [{ "id": "chapeau" }, { "id": "pack_or" }] }).to_string(),
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    let errors = install(&mut engine, GameplayConfig::new(&assets)).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    engine
        .world
        .spawn((Wallet { coins: 0 }, Inventory::new(20)));
    assign_ids(&mut engine.world, &engine.registry);
    let mut rig = Rig {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets: assets.clone(),
    };

    // Boutique.
    rig.call(
        "store_add_item",
        json!({ "item": { "id": "chapeau", "name": "Chapeau rouge", "category": "cosmétiques", "price": 50 },
                "currency": { "id": "gold", "name": "pièces d'or" } }),
    )
    .unwrap();
    rig.call(
        "store_add_item",
        json!({ "item": { "id": "pack_or", "name": "1000 pièces", "category": "monnaie",
                          "real_money": { "sku": "gold_1000", "price_cents": 499, "currency": "EUR" } } }),
    )
    .unwrap();
    let err = rig
        .call(
            "store_add_item",
            json!({ "item": { "id": "chapeau", "name": "x", "price": 1 } }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let list = rig.call("store_list_items", json!({})).unwrap();
    assert!(
        list.contains("\"real_money_enabled\": false") && list.contains("pièces d'or"),
        "{list}"
    );

    rig.call("wallet_grant", json!({ "entity": 1, "coins": 30 }))
        .unwrap();
    let err = rig
        .call("store_purchase", json!({ "id": 1, "item": "chapeau" }))
        .unwrap_err();
    assert!(err.contains("solde 30") && err.contains("prix 50"), "{err}");
    rig.call("wallet_grant", json!({ "entity": 1, "coins": 40 }))
        .unwrap();
    let ok = rig
        .call("store_purchase", json!({ "id": 1, "item": "chapeau" }))
        .unwrap();
    assert!(ok.contains("solde 70 → 20"), "{ok}");
    let inv = rig
        .call("get_component", json!({ "id": 1, "name": "Inventory" }))
        .unwrap();
    assert!(inv.contains("chapeau"), "{inv}");
    let report = audit(&mut rig.engine.world);
    assert!(report.is_clean(), "{report:?}");
    rig.call("undo", json!({})).unwrap();
    let wallet = rig
        .call("get_component", json!({ "id": 1, "name": "Wallet" }))
        .unwrap();
    assert!(wallet.contains("70"), "{wallet}");
    let err = rig
        .call("store_purchase", json!({ "id": 1, "item": "pack_or" }))
        .unwrap_err();
    assert!(
        err.contains("non activé") && err.contains("Thomas"),
        "{err}"
    );

    // Actualités.
    rig.call("post_news", json!({ "title": "Boutique ouverte", "body": "Chapeaux à 50 pièces", "tags": ["boutique"] }))
        .unwrap();
    let feed = NewsFeed::load(&assets.join("news.json")).unwrap();
    assert_eq!(feed.items[0].title, "Boutique ouverte");

    std::fs::remove_dir_all(&assets).ok();
}
