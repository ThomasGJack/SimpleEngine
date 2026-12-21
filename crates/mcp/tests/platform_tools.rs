//! Phase 61 pilotée par l'IA : appareil et profil, vérification Steam Deck d'un input.toml,
//! présence enrichie, statistiques, classements et amis (mode local, même API qu'avec Steam).

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_platform::{Platform, PlatformConfig};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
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
        rx.try_recv().unwrap().map(|out| json_of(&out))
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            _ => None,
        })
        .unwrap()
}

#[test]
fn ai_drives_platform_and_steam_features() {
    let root = std::env::temp_dir().join(format!("se_mcp_platform_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let assets = root.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(
        assets.join("input.toml"),
        "version = 1\n[actions]\nui_accept = [\"Key:Enter\", \"Pad:South\"]\n\
         ui_up = [\"Key:ArrowUp\", \"PadAxis:LeftStickY+\"]\ninventaire = [\"Key:KeyI\"]\n",
    )
    .unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    let (platform, _) = Platform::init(&PlatformConfig {
        game: "test".to_owned(),
        steam_app_id: Some(480),
        require_steam: false,
        local_dir: Some(root.join("joueur")),
    });
    engine.world.insert_resource(platform);
    let mut h = Harness {
        engine,
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        assets,
    };

    let info = h.ok("platform_info", json!({}));
    assert_eq!(info["steam_deck_profile"]["width"], 1280);
    assert_eq!(info["steam_deck_profile"]["height"], 800);
    assert_eq!(info["steam"]["active"], false);
    assert!(
        info["build_platforms"]
            .as_array()
            .unwrap()
            .contains(&json!("steamdeck"))
    );

    // Une action clavier seule : refus lisible, puis correction et nouvelle vérification.
    let check = h.ok("deck_check", json!({}));
    assert_eq!(check["ok"], false);
    assert_eq!(check["actions_without_gamepad"][0]["action"], "inventaire");
    std::fs::write(
        h.assets.join("input.toml"),
        "version = 1\n[actions]\nui_accept = [\"Pad:South\"]\ninventaire = [\"Key:KeyI\", \"Pad:North\"]\n",
    )
    .unwrap();
    assert_eq!(h.ok("deck_check", json!({}))["ok"], true);
    assert!(
        h.call("deck_check", json!({ "input": "../x.toml" }))
            .unwrap_err()
            .contains("refusé")
    );

    let presence = h.ok(
        "steam_set_presence",
        json!({ "key": "steam_display", "value": "#EnPartie" }),
    );
    assert_eq!(presence["presence"]["steam_display"], "#EnPartie");
    assert_eq!(
        h.ok("steam_set_stat", json!({ "name": "parties", "add": 1 }))["value"],
        1
    );
    assert_eq!(
        h.ok("steam_set_stat", json!({ "name": "parties", "add": 2 }))["value"],
        3
    );
    assert!(
        h.call(
            "steam_set_stat",
            json!({ "name": "mauvais nom", "value": 1 })
        )
        .unwrap_err()
        .contains("invalide")
    );
    h.ok(
        "steam_submit_score",
        json!({ "board": "meilleur_score", "score": 120, "player": "Ana" }),
    );
    let best = h.ok(
        "steam_submit_score",
        json!({ "board": "meilleur_score", "score": 300, "player": "Bo" }),
    );
    assert_eq!(best["result"]["rank"], 1);
    let board = h.ok("steam_leaderboard", json!({ "board": "meilleur_score" }));
    assert_eq!(board["entries"][1]["player"], "Ana");
    assert!(
        h.call("steam_leaderboard", json!({ "board": "inconnu" }))
            .unwrap_err()
            .contains("meilleur_score")
    );
    let friends = h.ok("steam_friends", json!({}));
    assert_eq!(friends["friends"], json!([]));
    let _ = std::fs::remove_dir_all(&root);
}
