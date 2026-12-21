//! Phase 85 : l'IA crée, enregistre et rejoue des trajets (Sillage) uniquement par MCP.
//!
//! `trail_create` (points de passage) → `trail_play` en mode mixte avec un obstacle →
//! `trail_info` (évitement puis trajet rejoint) ; `trail_record_start` / `trail_record_stop`
//! sur une entité déplacée ; confirmation avant écrasement ; `undo`.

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
        let assets = std::env::temp_dir().join(format!("se_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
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
}

fn id_of(out: &str) -> u64 {
    let v: Value = serde_json::from_str(out).unwrap();
    v["id"].as_u64().unwrap()
}

#[test]
fn ai_creates_records_and_replays_trails_through_mcp() {
    let mut rig = Rig::new("trail");
    // 1. Trajet généré : 60 m tout droit vers −Z à 12 m/s.
    let out = rig
        .call(
            "trail_create",
            json!({
                "path": "trails/rue.setrail",
                "kind": "vehicle",
                "points": [[0, 0, 0], [0, 0, -30], [0, 0, -60]],
                "speed": 12
            }),
        )
        .unwrap();
    let info: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(info["source"], "generated");
    assert!(
        (info["length_m"].as_f64().unwrap() - 60.0).abs() < 0.1,
        "{info}"
    );
    assert!(rig.assets.join("trails/rue.setrail").exists());
    // Écraser demande une confirmation.
    let err = rig
        .call(
            "trail_create",
            json!({ "path": "trails/rue.setrail", "points": [[0, 0, 0], [5, 0, 0]] }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");

    // 2. Une voiture le rejoue en mode mixte ; une barrière est posée sur la route.
    let car = id_of(
        &rig.call(
            "create_entity",
            json!({ "components": { "Name": "poursuivant", "Transform3d": { "translation": [0, 0, 0] } } }),
        )
        .unwrap(),
    );
    rig.call(
        "create_entity",
        json!({ "components": {
            "Name": "barrière",
            "Transform3d": { "translation": [0.5, 0, -30] },
            "TrailObstacle": { "radius": 1.5 }
        } }),
    )
    .unwrap();
    let err = rig
        .call(
            "trail_play",
            json!({ "id": car, "path": "trails/absent.setrail" }),
        )
        .unwrap_err();
    assert!(err.contains("absent.setrail"), "{err}");
    rig.call(
        "trail_play",
        json!({ "id": car, "path": "trails/rue.setrail", "mode": "mixed" }),
    )
    .unwrap();
    let mut statuses = Vec::new();
    for _ in 0..120 {
        rig.engine.tick();
        let out = rig.call("trail_info", json!({ "id": car })).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        statuses.push(v["playback"]["status"].as_str().unwrap().to_owned());
    }
    assert!(statuses.iter().any(|s| s == "avoiding"), "{statuses:?}");
    assert!(statuses.iter().any(|s| s == "rejoining"), "{statuses:?}");
    assert_eq!(statuses.last().unwrap(), "finished");

    // 3. Enregistrement d'une entité déplacée à la main, puis écriture du fichier.
    rig.call(
        "trail_record_start",
        json!({ "id": car, "path": "trails/enregistre.setrail", "kind": "npc" }),
    )
    .unwrap();
    for k in 0..10 {
        rig.call(
            "set_component",
            json!({ "id": car, "name": "Transform3d", "value": { "translation": [k as f32, 0.0, 0.0] } }),
        )
        .unwrap();
        rig.engine.tick();
    }
    let out = rig.call("trail_record_stop", json!({ "id": car })).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["samples"], 10);
    assert_eq!(v["kind"], "npc");
    let out = rig
        .call("trail_info", json!({ "path": "trails/enregistre.setrail" }))
        .unwrap();
    assert!(out.contains("\"samples\": 10"), "{out}");
    // Plus d'enregistrement en cours.
    let err = rig
        .call("trail_record_stop", json!({ "id": car }))
        .unwrap_err();
    assert!(err.contains("aucun enregistrement"), "{err}");

    // 4. Annulable : undo efface le fichier écrit.
    rig.call("undo", json!({})).unwrap();
    assert!(!rig.assets.join("trails/enregistre.setrail").exists());
    let _ = std::fs::remove_dir_all(&rig.assets);
}
