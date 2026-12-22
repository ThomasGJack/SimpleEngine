//! Critère de la phase 168 rejoué par MCP : une IA crée bateaux et sous-marin, mesure leur
//! flottaison, les fait naviguer, les perce, les pompe et regarde leur sillage.
//!
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{OffscreenRenderer, TextureFilter};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    assets: PathBuf,
    capturer: Capturer,
    png: Option<Vec<u8>>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            root,
            assets,
            png: None,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let size = client::game_ui::ui_size((1280, 720));
        let assets = self.assets.clone();
        // Ce que fait la boucle du client avant chaque appel.
        for line in client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        ) {
            assert!(line.starts_with("UI en jeu"), "{line}");
        }
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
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
        let content = rx.try_recv().unwrap()?;
        let mut out = Value::Null;
        for c in content {
            match c {
                ToolContent::Text(t) => {
                    out = serde_json::from_str(&t).unwrap_or(Value::String(t));
                }
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = Some(p),
            }
        }
        client::race_view::headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &assets,
            size,
        );
        Ok(out)
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("nombre attendu : {v}"))
}

fn sea(rig: &mut Rig) {
    rig.ok(
        "create_entity",
        json!({ "components": { "Environment": { "time_of_day": 10.0, "season": "summer" } } }),
    );
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Soleil", "Transform3d": { "translation": [0, 10, 0], "rotation": [-40, 35, 0] },
                "DirectionalLight": { "intensity": 3.0 } } }),
    );
    rig.ok(
        "create_entity",
        json!({ "components": { "Name": "Mer", "Transform3d": { "translation": [0, 0, 0] },
                "Water": { "size": [2000, 2000], "wave_height": 0.0, "depth": 40 } } }),
    );
}

fn shot(rig: &mut Rig, name: &str, eye: [f64; 3], at: [f64; 3]) -> Vec<u8> {
    rig.ok(
        "screenshot",
        json!({ "width": 1280, "height": 720, "eye": eye, "look_at": at }),
    );
    let png = rig.png.take().unwrap();
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
    }
    png
}

#[test]
fn the_wake_is_drawn_behind_the_boat() {
    let mut rig = Rig::new("naval_sillage");
    if OffscreenRenderer::new(16, 16).is_err() {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    }
    sea(&mut rig);
    for (name, text, ticks) in [
        ("canot", "un bateau de 6 m avec 150 chevaux", 300),
        ("remorqueur", "un bateau de 24 m et 300 ch", 800),
    ] {
        let made = rig.ok(
            "vehicle_design",
            json!({ "name": name, "text": text, "position": [0, 0, 60] }),
        );
        println!("{}", made["masses"]);
        let id = made["id"].clone();
        rig.ok("vehicle_drive", json!({ "id": id, "throttle": 1 }));
        rig.ok("step", json!({ "n": ticks }));
        let s = rig.ok("vehicle_status", json!({ "id": id }));
        println!("{} {}", s["speed_ms"], s["position"]);
        let at = [num(&s["position"][0]), num(&s["position"][2])];
        let look = |d: [f64; 3]| [at[0] + d[0], d[1], at[1] + d[2]];
        shot(
            &mut rig,
            &format!("{name}_haut"),
            look([60.0, 60.0, 90.0]),
            look([0.0, 0.0, 40.0]),
        );
        shot(
            &mut rig,
            &format!("{name}_poupe"),
            look([9.0, 5.0, -14.0]),
            look([0.0, 0.0, 12.0]),
        );
        rig.ok("delete_entity", json!({ "id": id, "confirm": true }));
    }
}
