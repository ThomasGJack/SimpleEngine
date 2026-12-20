//! Phase 66 pilotée par l'IA : par MCP seulement, l'IA crée une mini IA (cerveau), la donne
//! à des PNJ, les regarde décider, lit le cerveau, refuse d'écraser sans confirmation, et
//! annule. Un fichier de poids modifié à la main est refusé avec un message clair.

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
    fn new(name: &str) -> Self {
        let assets =
            std::env::temp_dir().join(format!("se_brain_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets: assets.canonicalize().unwrap(),
        }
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

    fn ok(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        json_of(&self.ok(tool, args))
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

#[test]
fn ai_creates_and_runs_a_brain() {
    let mut h = Harness::new("run");
    for (name, x) in [("Puits", -20.0), ("Village", 20.0)] {
        h.ok("create_entity", json!({ "components": { "Name": name, "Transform3d": { "translation": [x, 0.0, 0.0] } } }));
    }
    let mut npcs = Vec::new();
    for i in 0..5 {
        let out = h.json("create_entity", json!({ "components": { "Name": format!("pnj_{i}"), "Transform3d": { "translation": [i as f32, 0.0, 3.0] } } }));
        npcs.push(out["id"].as_u64().unwrap());
    }
    let created = h.json(
        "brain_create",
        json!({
            "path": "brains/porteur.sebrain",
            "senses": [
                { "kind": "target", "target": "Puits" },
                { "kind": "target", "target": [20.0, 0.0, 0.0], "scale": 30.0 },
                { "kind": "nearby", "radius": 5.0 },
                { "kind": "clock", "period_s": 60.0 },
                { "kind": "bias" }
            ],
            "actions": [
                { "kind": "move_to", "targets": ["Puits", "Village"] },
                { "kind": "choice", "name": "humeur", "options": ["calme", "presse"] }
            ],
            "hidden": [16],
            "kind": "gru",
            "seed": 7
        }),
    );
    assert_eq!(created["inputs"], 12);
    assert_eq!(created["outputs"], 4);
    assert!(h.assets.join("brains/porteur.sebrain.bin").exists());

    // Écraser sans confirmation : refusé.
    let e = h.call("brain_create", json!({ "path": "brains/porteur.sebrain", "senses": [{ "kind": "bias" }], "actions": [{ "kind": "flag", "name": "x" }] })).unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    // Sens inconnu : la liste est donnée.
    let e = h.call("brain_create", json!({ "path": "brains/b.sebrain", "senses": [{ "kind": "faim" }], "actions": [{ "kind": "flag", "name": "x" }] })).unwrap_err();
    assert!(e.contains("nav_distance"), "{e}");

    h.ok(
        "brain_attach",
        json!({ "ids": npcs, "path": "brains/porteur.sebrain" }),
    );
    h.ok("pause", json!({}));
    h.ok("step", json!({ "n": 3 }));
    let status = h.json("brain_status", json!({}));
    assert_eq!(status["stats"]["brains"], 5, "{status}");
    assert!(
        status["stats"]["total_decisions"].as_u64().unwrap() >= 10,
        "{status}"
    );

    let run = h.json("brain_run", json!({ "ids": [npcs[0]] }));
    let d = &run["decisions"][0];
    assert_eq!(d["senses"].as_array().unwrap().len(), 5, "{run}");
    assert!(
        ["Puits", "Village"].contains(&d["choices"]["move_to"].as_str().unwrap()),
        "{run}"
    );
    assert!(d["destination"].is_array());

    let info = h.json("brain_get", json!({ "path": "brains/porteur.sebrain" }));
    assert_eq!(info["used_by"].as_array().unwrap().len(), 5);
    assert_eq!(info["memory_size"], 16);

    // Changer les sens demande une confirmation, puis refait les poids.
    let e = h
        .call(
            "brain_set_senses",
            json!({ "path": "brains/porteur.sebrain", "senses": [{ "kind": "bias" }] }),
        )
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    let changed = h.json("brain_set_senses", json!({ "path": "brains/porteur.sebrain", "senses": [{ "kind": "bias" }, { "kind": "rays", "count": 4, "range": 3.0 }], "confirm": true }));
    assert_eq!(changed["inputs"], 5);
    h.ok("undo", json!({}));
    let info = h.json("brain_get", json!({ "path": "brains/porteur.sebrain" }));
    assert_eq!(info["inputs"], 12, "undo rend l'ancien cerveau");

    // Poids modifiés à la main : refusé, avec la marche à suivre.
    let bin = h.assets.join("brains/porteur.sebrain.bin");
    let mut bytes = std::fs::read(&bin).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&bin, bytes).unwrap();
    let e = h
        .call("brain_get", json!({ "path": "brains/porteur.sebrain" }))
        .unwrap_err();
    assert!(e.contains("refusé") && e.contains("ré-exportez"), "{e}");

    // Undo du brain_attach : plus de cerveau sur les PNJ.
    h.ok("undo", json!({}));
    let e = h.call("brain_run", json!({})).unwrap_err();
    assert!(e.contains("brain_attach"), "{e}");
}
