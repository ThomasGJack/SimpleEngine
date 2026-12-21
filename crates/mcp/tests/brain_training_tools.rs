//! Phase 67 pilotée par l'IA : par MCP seulement, l'IA règle l'entraînement d'une mini IA,
//! le lance en arrière-plan, suit la courbe, compare avant / après, gèle le résultat (avec
//! confirmation, annulable) et enregistre des démonstrations.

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
fn ai_trains_compares_and_freezes_a_brain() {
    let mut h = Harness::new("train");
    let created = h.json(
        "brain_create",
        json!({
            "path": "brains/porteur.sebrain",
            "senses": [
                { "kind": "nav_direction", "target": { "var": "but", "of": ["Puits", "Village"] } },
                { "kind": "rays", "count": 8, "range": 2.0 },
                { "kind": "bias" }
            ],
            "actions": [{ "kind": "steer", "speed": 3.0 }],
            "hidden": [8],
            "precision": "f32",
            "rate_hz": 10.0
        }),
    );
    assert_eq!(created["inputs"], 11);

    // Sans terrain : message clair.
    let e = h
        .call("brain_train", json!({ "path": "brains/porteur.sebrain" }))
        .unwrap_err();
    assert!(e.contains("brain_set_reward"), "{e}");
    // Récompense Luau invalide refusée avec le nom du fichier.
    let e = h
        .call("brain_set_reward", json!({ "path": "brains/porteur.sebrain", "training": { "goals": ["Puits", "Village"] }, "reward_source": "function pas_reward() end" }))
        .unwrap_err();
    assert!(e.contains("reward"), "{e}");

    let set = h.json(
        "brain_set_reward",
        json!({
            "path": "brains/porteur.sebrain",
            "training": { "goals": ["Puits", "Village"], "area": [24.0, 24.0], "obstacles": [2, 4], "episode_s": 20.0, "maps": 4, "generations": 10, "population": 8, "sigma": 0.1, "learning_rate": 0.05, "threads": 2 },
            "reward_source": "function reward(before, after)\n  local r = before.dist - after.dist - 0.002\n  if after.reached then r = r + 5 end\n  return r\nend\n"
        }),
    );
    assert_eq!(set["training"]["reward"], "brains/porteur.reward.luau");
    assert!(h.assets.join("brains/porteur.reward.luau").exists());

    h.ok("brain_train", json!({ "path": "brains/porteur.sebrain" }));
    let e = h
        .call("brain_train", json!({ "path": "brains/porteur.sebrain" }))
        .unwrap_err();
    assert!(
        e.contains("déjà") || e.contains("deja") || e.contains("s'entraîne"),
        "{e}"
    );
    let mut status = Value::Null;
    for _ in 0..600 {
        status = h.json(
            "brain_train_status",
            json!({ "path": "brains/porteur.sebrain" }),
        );
        if status["jobs"][0]["progress"]["state"] != "running" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let progress = &status["jobs"][0]["progress"];
    assert_eq!(progress["state"], "done", "{status}");
    assert!(!progress["curve"].as_array().unwrap().is_empty());

    let cmp = h.json(
        "brain_compare",
        json!({ "a": "brains/porteur.sebrain", "maps": 4 }),
    );
    assert_eq!(cmp["maps"], 4);
    assert!(cmp["b"]["brain"].as_str().unwrap().contains("entraîné"));

    let before = std::fs::read(h.assets.join("brains/porteur.sebrain.bin")).unwrap();
    let e = h
        .call("brain_freeze", json!({ "path": "brains/porteur.sebrain" }))
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    h.ok(
        "brain_freeze",
        json!({ "path": "brains/porteur.sebrain", "confirm": true }),
    );
    let after = std::fs::read(h.assets.join("brains/porteur.sebrain.bin")).unwrap();
    assert_ne!(before, after);
    let eval = h.json(
        "brain_eval",
        json!({ "path": "brains/porteur.sebrain", "maps": 4 }),
    );
    assert_eq!(eval["report"]["episodes"], 4);
    // Annuler le gel rend les anciens poids.
    h.ok("undo", json!({}));
    assert_eq!(
        std::fs::read(h.assets.join("brains/porteur.sebrain.bin")).unwrap(),
        before
    );
}

#[test]
fn ai_records_demonstrations() {
    let mut h = Harness::new("demo");
    h.ok(
        "brain_create",
        json!({
            "path": "brains/marchand.sebrain",
            "senses": [{ "kind": "var", "name": "faim" }, { "kind": "bias" }],
            "actions": [{ "kind": "choice", "name": "humeur", "options": ["calme", "fache"] }],
            "hidden": [4]
        }),
    );
    let npc = h.json(
        "create_entity",
        json!({ "components": { "Transform3d": { "translation": [0.0, 0.0, 0.0] } } }),
    );
    let id = npc["id"].as_u64().unwrap();
    // Sans cerveau : refusé avec la marche à suivre.
    let e = h
        .call("brain_record_demo", json!({ "path": "brains/marchand.sebrain", "demo": "brains/marchand.sedemo", "ids": [id], "ticks": 20 }))
        .unwrap_err();
    assert!(e.contains("brain_attach"), "{e}");
    h.ok(
        "brain_attach",
        json!({ "ids": [id], "path": "brains/marchand.sebrain" }),
    );
    // Le script du marchand règle ses variables ; le cerveau regarde.
    h.ok(
        "set_component",
        json!({ "id": id, "name": "BrainVars", "value": { "values": { "faim": 0.8, "humeur": 1.0 } } }),
    );
    let out = h.json("brain_record_demo", json!({ "path": "brains/marchand.sebrain", "demo": "brains/marchand.sedemo", "ids": [id], "ticks": 20 }));
    assert!(out["samples"].as_u64().unwrap() >= 1);
    let text = std::fs::read_to_string(h.assets.join("brains/marchand.sedemo")).unwrap();
    let demo: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(demo["samples"][0]["targets"][0], 1);
    // Écraser demande confirmation.
    let e = h
        .call("brain_record_demo", json!({ "path": "brains/marchand.sebrain", "demo": "brains/marchand.sedemo", "ids": [id] }))
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
}
