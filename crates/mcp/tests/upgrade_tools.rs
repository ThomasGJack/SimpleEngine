//! Phase 157 : une IA voit ce qui date dans un projet, le met à jour, annule et revient en
//! arrière, par MCP.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("se_upgrade_mcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(
            root.join("jeu.seproj"),
            "version = 1\nname = \"Test\"\nstart_scene = \"scenes/main.sescene\"\n",
        )
        .unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
        }
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.assets.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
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
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let content = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        content
            .iter()
            .rev()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }
}

#[test]
fn an_ai_upgrades_a_project_and_goes_back() {
    let mut h = Harness::new();
    let old = r#"{"version": 1, "entities": [{"components": {"Name": "arbre"}}]}"#;
    h.write("scenes/main.sescene", old.as_bytes());
    h.write("scripts/jeu.luau", b"function on_tick(dt) end\n");
    let project = h.assets.join("../jeu.seproj");
    let scene = h.assets.join("scenes/main.sescene");
    let read = |p: &std::path::Path| std::fs::read_to_string(p).unwrap();
    let before = read(&project);

    let compat = h.ok("project_compat", json!({}));
    assert_eq!(compat["engine"], se_core::ENGINE_VERSION);
    assert_eq!(compat["upgrade"]["from"], Value::Null);
    assert_eq!(compat["upgrade"]["files"].as_array().unwrap().len(), 2);

    let preview = h.ok("upgrade_project", json!({ "dry_run": true }));
    assert_eq!(preview["dry_run"], true);
    assert_eq!((read(&project), read(&scene)), (before.clone(), old.into()));

    // Mise à jour, puis `undo` : un seul geste.
    h.ok("upgrade_project", json!({}));
    assert!(read(&project).contains(&format!("engine = \"{}\"", se_core::ENGINE_VERSION)));
    assert!(read(&scene).contains(&format!("\"version\": {}", se_core::SCENE_VERSION)));
    h.call("undo", json!({})).unwrap();
    assert_eq!((read(&project), read(&scene)), (before.clone(), old.into()));

    // Mise à jour, retouche, retour arrière confirmé.
    h.ok("upgrade_project", json!({}));
    let clean = h.ok("project_compat", json!({}));
    assert!(clean["upgrade"]["files"].as_array().unwrap().is_empty());
    assert_eq!(clean["backups"].as_array().unwrap().len(), 1);
    let edited = read(&scene).replace("arbre", "chêne");
    h.write("scenes/main.sescene", edited.as_bytes());
    let err = h.call("rollback_project", json!({})).unwrap_err();
    assert!(
        err.contains("main.sescene") && err.contains("confirm"),
        "{err}"
    );
    h.ok("rollback_project", json!({ "confirm": true }));
    assert_eq!((read(&project), read(&scene)), (before, old.into()));
    let _ = std::fs::remove_dir_all(h.assets.parent().unwrap());
}
