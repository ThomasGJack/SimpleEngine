//! Validation de la phase 164 par MCP : l'IA relie le jeu à un serveur d'essai, cite le niveau
//! le plus abandonné, lit la ligne d'un plantage et le marque corrigé ; parties enregistrées.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::Duration;

use se_build::ProjectFile;
use se_command::CommandHistory;
use se_core::Engine;
use se_creator::CreatorLink;
use se_creator::studio::Studio;
use se_mcp::{
    CreatorStudio, McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request,
};
use se_script_api::creator::PlayerData;
use serde_json::{Value, json};

const PROJECT: &str = "version = 1\nengine = \"0.1.0\"\nname = \"Les Coffres\"\n\
    executable = \"Les_Coffres\"\nassets = \"assets\"\nstart_scene = \"scenes/cave.sescene\"\n";
const LONG: Duration = Duration::from_secs(10);

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    assets: PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("se_creator_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("jeu/assets");
        std::fs::create_dir_all(assets.join("scenes")).unwrap();
        std::fs::write(root.join("jeu/coffres.seproj"), PROJECT).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        // Rien dans le dossier de la personne qui lance les tests.
        engine
            .world
            .insert_resource(CreatorStudio(Studio::new(&root.join("createur"))));
        let mut player = PlayerData::default();
        player.set_dir(root.join("parties"));
        engine.world.insert_resource(player);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            root,
            assets,
        }
    }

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
        rx.try_recv().unwrap().map(|content| {
            content
                .iter()
                .find_map(|c| match c {
                    ToolContent::Text(t) => serde_json::from_str(t).ok(),
                    _ => None,
                })
                .unwrap_or(Value::Null)
        })
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn project(&self) -> ProjectFile {
        ProjectFile::load(&self.root.join("jeu/coffres.seproj")).unwrap()
    }

    fn names(&mut self) -> Vec<String> {
        let mut query = self.engine.world.query::<&se_ecs::Name>();
        query
            .iter(&self.engine.world)
            .map(|n| n.0.clone())
            .collect()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_ai_names_the_most_abandoned_level_and_the_line_of_a_crash() {
    let mut h = Harness::new("tableau");
    let e = h.call("creator_dashboard", json!({})).unwrap_err();
    assert!(e.contains("creator_setup"), "{e}");
    let set = h.ok("creator_setup", json!({ "local": true, "port": 0 }));
    let url = set["creator"]["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    assert_eq!(h.project().creator.game, "les_coffres");
    assert_eq!(h.project().name, "Les Coffres");

    // Quatre joueurs acceptent : trois s'arrêtent dans le marais, un au volcan.
    for (pc, last) in [
        ("a", "marais"),
        ("b", "marais"),
        ("c", "marais"),
        ("d", "volcan"),
    ] {
        let dir = h.root.join(pc);
        let mut game = CreatorLink::open(h.project().creator, &dir, &dir.join("crashes"), "1.0")
            .unwrap()
            .unwrap();
        game.answer(true, true).unwrap();
        game.start_session().unwrap();
        for level in ["plage", last] {
            game.level(level);
            for _ in 0..60 {
                game.frame(1.0 / 60.0);
            }
        }
        game.script_error("scripts/marais.luau:12: attempt to index nil with 'vie'")
            .unwrap();
        game.finish(LONG).unwrap();
        assert_eq!(game.sent().last_error, None);
    }
    let board = h.ok("creator_dashboard", json!({ "inactive_days": 0 }));
    assert_eq!(board["players"], 4, "{board}");
    assert_eq!(board["worst_level"], "marais");
    let summary = h.log.entries().next_back().unwrap().result.clone().unwrap();
    assert!(
        summary.contains("« marais » (3 joueur(s) sur 3)"),
        "{summary}"
    );

    let cards = h.ok("creator_crashes", json!({}));
    assert_eq!(cards["crashes"].as_array().unwrap().len(), 1, "{cards}");
    assert_eq!(cards["crashes"][0]["line"], "scripts/marais.luau:12");
    let id = cards["crashes"][0]["id"].clone();
    let card = h.ok("creator_crash", json!({ "id": id }));
    assert_eq!(card["count"], 4);
    h.ok("creator_crash_fixed", json!({ "id": id }));
    let count = |v: Value| v["crashes"].as_array().unwrap().len();
    assert_eq!(count(h.ok("creator_crashes", json!({}))), 0);
    assert_eq!(count(h.ok("creator_crashes", json!({ "all": true }))), 1);

    // L'éditeur rouvert retrouve ses données : le serveur d'essai se relance tout seul.
    h.engine
        .world
        .insert_resource(CreatorStudio(Studio::new(&h.root.join("createur"))));
    let board = h.ok("creator_dashboard", json!({ "inactive_days": 0 }));
    assert_eq!(board["worst_level"], "marais");
}

#[test]
fn secrets_stay_out_of_the_project_and_the_journal() {
    let mut h = Harness::new("secrets");
    for (args, expected) in [
        (json!({}), "local"),
        (json!({ "url": "http://jeux.example" }), "https"),
        (json!({ "local": true, "game": "../x" }), "../x"),
    ] {
        let e = h.call("creator_setup", args).unwrap_err();
        assert!(e.contains(expected), "{e}");
    }
    h.ok(
        "creator_setup",
        json!({ "url": "https://jeux.example/stats", "token": "jeton-tres-secret", "cloud_saves": false }),
    );
    let text = std::fs::read_to_string(h.root.join("jeu/coffres.seproj")).unwrap();
    assert!(text.contains("https://jeux.example/stats"), "{text}");
    assert!(!text.contains("secret"), "{text}");
    for entry in h.log.entries() {
        let line = serde_json::to_string(entry).unwrap();
        assert!(!line.contains("tres-secret"), "{line}");
    }
    h.ok("creator_setup", json!({ "off": true }));
    let text = std::fs::read_to_string(h.root.join("jeu/coffres.seproj")).unwrap();
    assert!(!text.contains("[creator]"), "{text}");
}

#[test]
fn a_saved_game_is_restored_and_can_be_undone() {
    let mut h = Harness::new("parties");
    h.ok(
        "create_entity",
        json!({ "components": { "Name": "Coffre", "Transform": { "translation": [1, 2] } } }),
    );
    h.ok(
        "save_write",
        json!({ "slot": "debut", "title": "Début", "data": { "niveau": 2 } }),
    );
    let e = h
        .call("save_write", json!({ "slot": "debut" }))
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    h.ok(
        "create_entity",
        json!({ "components": { "Name": "Monstre" } }),
    );
    assert_eq!(h.names().len(), 2);
    let loaded = h.ok("save_load", json!({ "slot": "debut" }));
    assert_eq!(loaded["data"]["niveau"], 2);
    assert_eq!(h.names(), ["Coffre"]);
    h.ok("undo", json!({}));
    assert_eq!(h.names().len(), 2);

    assert_eq!(
        h.ok("save_list", json!({}))["saves"][0]["meta"]["title"],
        "Début"
    );
    let e = h
        .call("save_delete", json!({ "slot": "debut" }))
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    h.ok("save_delete", json!({ "slot": "debut", "confirm": true }));
    let e = h.call("save_load", json!({ "slot": "debut" })).unwrap_err();
    assert!(e.contains("debut"), "{e}");
}
