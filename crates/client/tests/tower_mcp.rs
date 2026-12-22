//! Phase 137 pilotée par l'IA : « crée un immeuble de cinq étages et envoie 100 personnes au
//! dernier ». Tout passe par les outils MCP ; captures de la montée et de l'arrivée.
//!
//! Rendu GPU réel (matériel ou logiciel) pour la capture : sans GPU, la capture est sautée,
//! sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::TextureFilter;
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    assets: PathBuf,
}

impl Session {
    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.assets.clone();
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    /// Appel qui doit réussir ; renvoie le premier bloc JSON.
    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        for c in &reply {
            if let ToolContent::Text(t) = c {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    return v;
                }
                println!("{tool} → {t}");
            }
        }
        Value::Null
    }

    fn screenshot(&mut self, name: &str, eye: [f32; 3], look_at: [f32; 3]) -> Option<Vec<u8>> {
        let reply = match self.call(
            "screenshot",
            json!({"width": 1280, "height": 720, "eye": eye, "look_at": look_at}),
        ) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("capture ignorée (pas de GPU) : {err}");
                return None;
            }
            Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
        };
        let png = reply.into_iter().find_map(|c| match c {
            ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        })?;
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(png)
    }
}

fn session(name: &str) -> Session {
    let assets = std::env::temp_dir().join(format!("se_phase137_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&assets).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    Session {
        engine,
        history: CommandHistory::default(),
        run: RunState { paused: true },
        log: McpLog::default(),
        capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
        assets,
    }
}

fn count(status: &Value, state: &str) -> u64 {
    status["by_state"][state].as_u64().unwrap_or(0)
}

#[test]
fn ai_sends_100_npcs_to_the_fifth_floor() {
    let mut s = session("immeuble");
    s.ok(
        "create_entity",
        json!({"components": {
            "Name": "sol",
            "Transform3d": {"translation": [0, -0.06, -8], "scale": [60, 0.1, 60]},
            "Model3d": {"model": "models/building/cube.glb", "tint": [0.32, 0.36, 0.33, 1]}
        }}),
    );
    // Réglages par défaut : cinq étages, escalier, ascenseur, portes.
    let tower = s.ok("nav_tower_create", json!({}));
    println!("immeuble : {tower}");
    let fifth = tower["floors"][5].clone();
    assert_eq!(fifth["floor"], 5);
    let nav = s.ok("nav_build", json!({"min": [-25, -35], "max": [25, 15]}));
    println!("navmesh : {nav}");
    assert_eq!(nav["broken_links"], json!([]), "{nav}");
    assert!(nav["stats"]["level_regions"].as_u64().unwrap() > 20);

    // Un chemin passe par l'ascenseur ou, si on l'interdit, par l'escalier.
    let route = json!({"from": [0, 0, -14], "to": fifth["room_center"]});
    let lift = s.ok("nav_path", route.clone());
    assert_eq!(lift["links"][0]["kind"], "elevator", "{lift}");
    let mut walk = route;
    walk["elevators"] = json!(false);
    let walk = s.ok("nav_path", walk);
    assert_eq!(walk["links"], json!([]));
    assert!(walk["length"].as_f64().unwrap() > 55.0, "{walk}");

    let crowd = s.ok(
        "crowd_spawn",
        json!({"count": 100, "wander": false, "center": [0, -20], "radius": 9, "seed": 137}),
    );
    assert_eq!(crowd["created"], 100);
    let half = &tower["room_half"];
    let sent = s.ok(
        "crowd_goto",
        json!({"destination": fifth["room_center"], "spread": half}),
    );
    assert_eq!(sent["sent"], 100);

    s.ok("step", json!({"n": 900}));
    let status = s.ok("crowd_status", json!({}));
    println!("à 45 s : {status}");
    s.screenshot("montee", [7.4, 8.3, 2.2], [-2.0, 7.0, 5.0]);
    let mut status = status;
    let mut seconds = 45;
    while count(&status, "arrived") < 100 && seconds < 240 {
        s.ok("step", json!({"n": 200}));
        seconds += 10;
        status = s.ok("crowd_status", json!({}));
    }
    println!("à {seconds} s : {status}");
    assert_eq!(count(&status, "arrived"), 100, "{status}");
    let top = fifth["y"].as_f64().unwrap();
    let up: u64 = status["by_height"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| (h["y"].as_f64().unwrap() - top).abs() < 0.6)
        .map(|h| h["agents"].as_u64().unwrap())
        .sum();
    assert_eq!(up, 100, "tous au 5e étage : {status}");
    let carried = status["elevators"][0]["carried"].as_u64().unwrap();
    assert!(
        (5..=95).contains(&carried),
        "escalier et ascenseur : {status}"
    );
    s.screenshot("arrivee", [14.0, 24.0, -24.0], [0.0, 13.0, 0.0]);
    let _ = std::fs::remove_dir_all(&s.assets);
}

#[test]
fn ai_adds_links_doors_and_undoes_them() {
    let mut s = session("passages");
    // Une terrasse à 3 m, sans escalier.
    s.ok(
        "create_entity",
        json!({"components": {
            "Name": "terrasse",
            "Transform3d": {"translation": [0, 2.9, 6], "scale": [8, 0.2, 8]},
            "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}
        }}),
    );
    s.ok("nav_build", json!({"min": [-12, -12], "max": [12, 12]}));
    let route = json!({"from": [0, 0, -6], "to": [0, 3, 6]});
    let err = s.call("nav_path", route.clone()).unwrap_err();
    println!("sans échelle : {err}");
    let ladder = s.ok(
        "nav_link_add",
        json!({"kind": "ladder", "from": [0, 0, 1.4], "to": [0, 3, 2.7]}),
    );
    assert_eq!(ladder["warning"], Value::Null, "{ladder}");
    let up = s.ok("nav_path", route.clone());
    assert_eq!(up["links"][0]["kind"], "ladder");
    // Un seul undo retire l'échelle et ses barreaux.
    s.ok("undo", json!({}));
    s.ok("step", json!({"n": 1}));
    assert!(s.call("nav_path", route.clone()).is_err());
    // Un passage dans le vide est signalé.
    let lost = s.ok(
        "nav_link_add",
        json!({"kind": "jump", "from": [0, 0, 1], "to": [0, 9, 6]}),
    );
    assert!(
        lost["warning"].as_str().unwrap().contains("aucun sol"),
        "{lost}"
    );
    s.ok("undo", json!({}));

    // Une porte dans un mur qui coupe la carte en deux.
    for x in [-6.75, 6.75] {
        s.ok(
            "create_entity",
            json!({"components": {
                "Name": "mur",
                "Transform3d": {"translation": [x, 1.5, -3], "scale": [12.5, 3, 0.2]},
                "Collider3d": {"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}}
            }}),
        );
    }
    let door = s.ok("nav_door_add", json!({"position": [0, 0, -3]}));
    let through = json!({"from": [0, 0, -8], "to": [0, 0, 0]});
    s.ok("nav_path", through.clone());
    s.ok("nav_door_set", json!({"id": door["id"], "locked": true}));
    assert!(s.call("nav_path", through.clone()).is_err());
    s.ok("undo", json!({}));
    s.ok("step", json!({"n": 1}));
    s.ok("nav_path", through);
    let err = s.call("nav_door_set", json!({"id": 9999})).unwrap_err();
    assert!(err.contains("portes : ["), "{err}");
    let _ = std::fs::remove_dir_all(&s.assets);
}
