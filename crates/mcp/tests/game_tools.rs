//! Phase 47 : l'IA crée un jeu entier par MCP depuis une phrase, puis l'enrichit.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

fn call(
    engine: &mut Engine,
    history: &mut CommandHistory,
    assets: &std::path::Path,
    tool: &str,
    args: Value,
) -> Result<String, String> {
    let mut run = RunState::default();
    let mut log = McpLog::default();
    let (req, mut rx) = McpRequest::new("ia", tool, args);
    let mut ctx = ToolContext {
        engine,
        history,
        run: &mut run,
        log: &mut log,
        assets_root: assets,
        screenshot: None,
        asset_server: None,
    };
    handle_request(&mut ctx, req);
    rx.try_recv().unwrap().map(|c| {
        c.into_iter()
            .filter_map(|c| match c {
                ToolContent::Text(t) => Some(t),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[test]
fn ai_builds_a_whole_game_from_one_sentence() {
    let root = std::env::temp_dir().join(format!("se_mcp_game_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let assets = root.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    let mut history = CommandHistory::default();
    let mut c = |tool: &str, args: Value| call(&mut engine, &mut history, &assets, tool, args);

    let templates = c("list_game_templates", json!({})).unwrap();
    assert!(
        templates.contains("survie") && templates.contains("pêcheur"),
        "{templates}"
    );
    let out = c(
        "create_game",
        json!({"description": "Un serveur RP de 32 joueurs sur la côte avec un policier et un médecin", "seed": 3}),
    )
    .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    let game = v["game"].as_str().unwrap().to_owned();
    assert_eq!(v["template"], "rp");
    assert_eq!(v["slots"], 32);
    assert!(v["issues"].as_array().unwrap().is_empty(), "{out}");
    let dir = root.join("games").join(&game);
    assert!(
        dir.join(format!("resources/{game}/server/coeur.luau"))
            .exists()
    );
    assert!(dir.join("assets/server.seserver").exists());
    // Recréer demande une confirmation.
    let err = c("create_game", json!({"description": "Un serveur RP de 32 joueurs sur la côte avec un policier et un médecin"})).unwrap_err();
    assert!(err.contains("confirm"), "{err}");

    let npc = c(
        "create_npc",
        json!({"game": game, "description": "Malik le pêcheur"}),
    )
    .unwrap();
    assert!(
        npc.contains("pnj_pecheur") && npc.contains("Malik"),
        "{npc}"
    );
    let quest = c(
        "create_quest",
        json!({"game": game, "description": "Parler au pêcheur puis aller voir le médecin", "giver": "pnj_policier"}),
    )
    .unwrap();
    let v: Value = serde_json::from_str(&quest).unwrap();
    let q = v["quests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| {
            q["title"]
                .as_str()
                .unwrap()
                .starts_with("Parler au pêcheur")
        })
        .unwrap();
    assert_eq!(q["steps"][0]["npc"], "pnj_pecheur", "{q}");
    assert_eq!(q["steps"][1]["npc"], "pnj_medecin", "{q}");
    assert!(q["reward"].as_u64().unwrap() > 0);
    let err = c(
        "create_quest",
        json!({"game": game, "description": "aider", "giver": "pnj_inconnu"}),
    )
    .unwrap_err();
    assert!(
        err.contains("pnj_inconnu") && err.contains("pnj_policier"),
        "{err}"
    );

    let err = c("generate_level", json!({"game": game, "setting": "desert"})).unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let level = c(
        "generate_level",
        json!({"game": game, "setting": "desert", "seed": 9, "confirm": true}),
    )
    .unwrap();
    let v: Value = serde_json::from_str(&level).unwrap();
    assert_eq!(v["setting"], "desert");
    assert!(
        v["zones"].as_array().unwrap().iter().any(|z| z == "port"),
        "{level}"
    );

    let bal = c(
        "balance_game",
        json!({"game": game, "pay_interval_secs": 10}),
    )
    .unwrap();
    let v: Value = serde_json::from_str(&bal).unwrap();
    assert_eq!(v["economy"]["pay_interval_secs"], 10);
    let script =
        std::fs::read_to_string(dir.join(format!("resources/{game}/server/coeur.luau"))).unwrap();
    assert!(
        script.contains("pnj_pecheur") && script.contains("Malik"),
        "script non régénéré"
    );

    let games = c("list_games", json!({})).unwrap();
    assert!(games.contains(&game), "{games}");
    let err = c("get_game", json!({"game": "nexistepas"})).unwrap_err();
    assert!(err.contains(&game), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}
