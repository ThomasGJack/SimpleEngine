//! Phase 58 : outils MCP du code Luau et de Git, appelés comme le ferait une IA.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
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
    fn new(name: &str) -> Self {
        let assets =
            std::env::temp_dir().join(format!("se_mcp_code_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("scripts")).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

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

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let text = self.call(tool, args).unwrap();
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("{tool} : JSON attendu : {text}"))
    }
}

#[test]
fn ai_checks_completes_and_tests_luau() {
    let mut rig = Rig::new("luau");
    let ok = rig.json("check_script", json!({ "source": "local x = 1\n" }));
    assert_eq!(ok["ok"], true);
    let bad = rig.json(
        "check_script",
        json!({ "source": "local x = \n", "path": "a.luau" }),
    );
    assert_eq!(bad["ok"], false);
    assert!(bad["line"].as_u64().is_some(), "{bad}");

    let c = rig.json(
        "complete_script",
        json!({ "source": "entity.get(self, \"Tr", "line": 1, "column": 21 }),
    );
    let labels: Vec<&str> = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, vec!["Transform", "Transform3d"]);

    std::fs::write(
        rig.assets.join("scripts/move.luau"),
        "function on_tick(self: number, dt: number)\n  local t = entity.get(self, \"Transform\")\n  t.translation[1] += 2 * dt\n  entity.set(self, \"Transform\", t)\nend\n",
    )
    .unwrap();
    std::fs::write(
        rig.assets.join("scripts/move.test.luau"),
        "local m = use_script(\"move.luau\")\ntest(\"avance\", function()\n  local id = entity.create({ Transform = { translation = { 0, 0 } } })\n  m.on_tick(id, 0.5)\n  expect(entity.get(id, \"Transform\").translation[1]).to_be_near(1)\nend)\ntest(\"faux\", function()\n  expect(1).to_be(2)\nend)\n",
    )
    .unwrap();
    let report = rig.json("run_script_tests", json!({}));
    assert_eq!(report["passed"], 1, "{report}");
    assert_eq!(report["failed"], 1, "{report}");
    let failed = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["passed"] == false)
        .unwrap();
    assert_eq!(failed["line"], 8);
    let only = rig.json("run_script_tests", json!({ "filter": "avance" }));
    assert_eq!(
        (only["passed"].as_u64(), only["failed"].as_u64()),
        (Some(1), Some(0))
    );
    let err = rig
        .call("run_script_tests", json!({ "file": "absent.test.luau" }))
        .unwrap_err();
    assert!(err.contains("move.test.luau"), "{err}");
}

/// Critère de la phase 136 vu par une IA : elle découvre chaque fonction par `script_api`,
/// avec son type, son explication et un exemple dont la syntaxe est juste.
#[test]
fn ai_reads_the_whole_script_api() {
    let mut rig = Rig::new("api");
    se_script_api::install(&mut rig.engine).unwrap();
    let root = rig.assets.join("resources");
    se_gameplay::install(&mut rig.engine, se_gameplay::GameplayConfig::new(root)).unwrap();
    let index = rig.json("script_api", json!({}));
    let events = index["events"].as_array().unwrap();
    assert!(events.iter().any(|e| {
        let signature = e["signature"].as_str().unwrap();
        signature.starts_with("function on_contact(")
    }));
    let modules = index["modules"].as_array().unwrap().clone();
    assert!(modules.iter().any(|m| m["module"] == "physics"), "{index}");
    let mut seen = 0;
    for m in &modules {
        // Le module vide regroupe les fonctions globales, lues par la recherche.
        if m["module"] == "" {
            continue;
        }
        let page = rig.json("script_api", json!({ "module": m["module"] }));
        let functions = page["functions"].as_array().unwrap();
        assert_eq!(functions.len() as u64, m["functions"], "{m}");
        for f in functions {
            for field in ["signature", "doc", "example"] {
                assert!(!f[field].as_str().unwrap().is_empty(), "{f}");
            }
            let check = rig.json("check_script", json!({ "source": f["example"] }));
            assert_eq!(check["ok"], true, "{f} : {check}");
            seen += 1;
        }
    }
    assert!(seen > 250, "{seen} fonction(s)");

    let ray = rig.json("script_api", json!({ "search": "Raycast" }));
    assert_eq!(ray["functions"][0]["name"], "physics.raycast", "{ray}");
    let types = rig
        .call("script_api", json!({ "definitions": true }))
        .unwrap();
    assert!(types.contains("declare physics:"), "{types}");
    let err = rig
        .call("script_api", json!({ "module": "fisique" }))
        .unwrap_err();
    assert!(err.contains("physics"), "{err}");
}

#[test]
fn ai_uses_git() {
    let mut rig = Rig::new("git");
    let err = rig.call("git_status", json!({})).unwrap_err();
    assert!(err.contains("pas un dépôt git"), "{err}");
    se_vcs::Repo::init(&rig.assets).unwrap();
    std::fs::write(rig.assets.join("scripts/a.luau"), "print(1)\n").unwrap();
    let st = rig.json("git_status", json!({}));
    assert_eq!(st["files"][0]["state"], "untracked");
    let diff = rig.call("git_diff", json!({})).unwrap();
    assert!(diff.contains("+print(1)"), "{diff}");
    let commit = rig.json("git_commit", json!({ "message": "ajout du script a" }));
    assert_eq!(commit["subject"], "ajout du script a");
    let log = rig.json("git_log", json!({ "n": 5 }));
    assert_eq!(log["commits"].as_array().unwrap().len(), 1);
    assert_eq!(
        rig.call("git_diff", json!({})).unwrap(),
        "aucun changement non validé"
    );
    let err = rig
        .call("git_commit", json!({ "message": "rien" }))
        .unwrap_err();
    assert!(err.contains("rien à valider"), "{err}");
}
