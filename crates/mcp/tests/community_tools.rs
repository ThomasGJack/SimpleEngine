//! Phase 62 : l'IA tient la boutique, la modération et les actualités uniquement par MCP.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Duration;

use se_command::CommandHistory;
use se_community::{DirectoryOptions, DirectoryServer, ModerationList, NewsFeed, ServerEntry};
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
fn ai_runs_store_moderation_and_news() {
    let assets = std::env::temp_dir().join(format!("se_mcp_community_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(&assets).unwrap();
    let mut rig = Rig {
        engine: Engine::new(20.0).unwrap(),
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

    let out = rig
        .call(
            "create_entity",
            json!({ "components": { "Name": "joueur" } }),
        )
        .unwrap();
    assert!(out.contains("\"id\": 1"), "{out}");
    rig.call("store_grant_currency", json!({ "id": 1, "amount": 30 }))
        .unwrap();
    let err = rig
        .call("store_purchase", json!({ "id": 1, "item": "chapeau" }))
        .unwrap_err();
    assert!(err.contains("solde 30") && err.contains("prix 50"), "{err}");
    rig.call("store_grant_currency", json!({ "id": 1, "amount": 40 }))
        .unwrap();
    let ok = rig
        .call("store_purchase", json!({ "id": 1, "item": "chapeau" }))
        .unwrap();
    assert!(ok.contains("solde 70 → 20"), "{ok}");
    let inv = rig
        .call("get_component", json!({ "id": 1, "name": "Inventory" }))
        .unwrap();
    assert!(inv.contains("chapeau"), "{inv}");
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

    // Modération : bannissement, confirmation, annulation.
    rig.call(
        "ban_player",
        json!({ "player": "Troll", "reason": "insultes", "minutes": 60 }),
    )
    .unwrap();
    let err = rig
        .call("ban_player", json!({ "player": "troll", "reason": "x" }))
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let list = ModerationList::load(&assets.join("moderation.json")).unwrap();
    assert!(list.refusal("troll", se_community::unix_now()).is_some());
    rig.call("undo", json!({})).unwrap();
    assert!(
        !assets.join("moderation.json").exists(),
        "undo retire le fichier créé"
    );
    rig.call(
        "ban_player",
        json!({ "player": "Troll", "reason": "insultes" }),
    )
    .unwrap();
    let reports = rig.call("list_reports", json!({})).unwrap();
    assert!(reports.contains("Troll"), "{reports}");
    rig.call("unban_player", json!({ "player": "troll" }))
        .unwrap();
    let err = rig
        .call("unban_player", json!({ "player": "troll" }))
        .unwrap_err();
    assert!(err.contains("aucun"), "{err}");

    // Actualités.
    rig.call("post_news", json!({ "title": "Boutique ouverte", "body": "Chapeaux à 50 pièces", "tags": ["boutique"] }))
        .unwrap();
    let feed = NewsFeed::load(&assets.join("news.json")).unwrap();
    assert_eq!(feed.items[0].title, "Boutique ouverte");

    // Annuaire.
    let directory = DirectoryServer::start(
        "127.0.0.1:0".parse().unwrap(),
        DirectoryOptions {
            ttl: Duration::from_secs(30),
            ..DirectoryOptions::default()
        },
    )
    .unwrap();
    se_community::DirectoryClient::new(&directory.url())
        .register(&ServerEntry {
            name: "Serveur FR".into(),
            address: "127.0.0.1:7777".into(),
            players: 12,
            max_players: 1000,
            version: "0.1.0".into(),
            tags: vec![],
        })
        .unwrap();
    let servers = rig
        .call("list_servers", json!({ "url": directory.url() }))
        .unwrap();
    assert!(
        servers.contains("Serveur FR") && servers.contains("12 joueur(s)"),
        "{servers}"
    );
    std::fs::remove_dir_all(&assets).ok();
}
