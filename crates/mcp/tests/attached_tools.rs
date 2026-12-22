//! Validation de la phase 110 par MCP : une voiture avec quatre roues, deux phares et un
//! passager se monte, se déplace, se sauvegarde, devient un prefab et se supprime d'un bloc.

#![allow(clippy::unwrap_used)]

use se_command::{CommandHistory, existing_ids};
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
        let root = std::env::temp_dir().join(format!("se_attached_mcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets,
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

const PARTS: [(&str, [f64; 3]); 7] = [
    ("roue_1", [-0.8, 0.3, -1.4]),
    ("roue_2", [0.8, 0.3, -1.4]),
    ("roue_3", [-0.8, 0.3, 1.4]),
    ("roue_4", [0.8, 0.3, 1.4]),
    ("phare_1", [-0.6, 0.6, -2.0]),
    ("phare_2", [0.6, 0.6, -2.0]),
    ("passager", [0.4, 0.5, 0.0]),
];

impl Harness {
    fn create(&mut self, name: &str, at: [f64; 3]) -> u64 {
        let out = self.ok(
            "create_entity",
            json!({ "components": { "Name": name, "Transform3d": { "translation": at } } }),
        );
        out["id"]
            .as_u64()
            .or_else(|| out["entity"].as_u64())
            .unwrap_or_else(|| panic!("pas d'ID dans {out}"))
    }

    fn position(&mut self, id: u64) -> Vec<f64> {
        let out = self.ok("get_component", json!({ "id": id, "name": "Transform3d" }));
        serde_json::from_value(out["translation"].clone()).unwrap()
    }

    fn count(&mut self) -> usize {
        existing_ids(&mut self.engine.world).len()
    }
}

fn close(a: &[f64], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn ai_builds_moves_saves_and_deletes_a_car() {
    let mut h = Harness::new();
    let car = h.create("voiture", [10.0, 0.0, 0.0]);
    let mut parts = Vec::new();
    for (name, local) in PARTS {
        let id = h.create(name, [0.0, 0.0, 0.0]);
        let out = h.ok(
            "attach_entity",
            json!({ "id": id, "parent": car, "local": { "translation": local } }),
        );
        assert!(out["local"].is_object(), "{out}");
        parts.push(id);
    }
    let tree = h.ok("get_hierarchy", json!({ "id": car }));
    assert_eq!(tree["children"].as_array().unwrap().len(), PARTS.len());

    // Déplacer la voiture déplace tout, annuler ramène tout.
    h.ok(
        "set_component",
        json!({ "id": car, "name": "Transform3d", "value": { "translation": [20.0, 1.0, 5.0] } }),
    );
    for (id, (name, l)) in parts.clone().into_iter().zip(PARTS) {
        let p = h.position(id);
        assert!(
            close(&p, [20.0 + l[0], 1.0 + l[1], 5.0 + l[2]]),
            "{name} : {p:?}"
        );
    }
    h.ok("undo", json!({}));
    assert!(close(&h.position(parts[6]), [10.4, 0.5, 0.0]));

    // Une boucle est refusée avec un message clair.
    let error = h
        .call("attach_entity", json!({ "id": car, "parent": parts[0] }))
        .unwrap_err();
    assert!(
        error.contains("voiture") || error.contains(&car.to_string()),
        "{error}"
    );

    // Sauvegarde puis relecture.
    h.ok("save_scene", json!({ "path": "scenes/voiture.sescene" }));
    h.ok("load_scene", json!({ "path": "scenes/voiture.sescene" }));
    assert_eq!(h.count(), 1 + PARTS.len());
    let tree = h.ok("get_hierarchy", json!({}));
    let root = &tree["roots"][0];
    assert_eq!(
        root["children"].as_array().unwrap().len(),
        PARTS.len(),
        "{tree}"
    );
    let car = root["id"].as_u64().unwrap();

    // Supprimer la voiture supprime ses pièces ; annuler les recrée, toujours attachées.
    h.ok("delete_entity", json!({ "id": car, "confirm": true }));
    assert_eq!(h.count(), 0);
    h.ok("undo", json!({}));
    let tree = h.ok("get_hierarchy", json!({ "id": car }));
    assert_eq!(tree["children"].as_array().unwrap().len(), PARTS.len());

    // Le passager descend : la voiture peut partir sans lui.
    let passenger = tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "passager")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    h.ok("detach_entity", json!({ "id": passenger }));
    h.ok("delete_entity", json!({ "id": car, "confirm": true }));
    assert_eq!(h.count(), 1);
    assert!(close(&h.position(passenger), [10.4, 0.5, 0.0]));
}
