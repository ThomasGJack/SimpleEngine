//! Validation phase 194, uniquement par MCP : pluie, flaques, gerbes, séchage et adhérence.
//! Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
    root: PathBuf,
}

impl Session {
    fn new() -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut s = Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        s.ok(
            "create_entity",
            json!({"components": {
                "Name": "sol",
                "Model3d": {"model": "@plan"},
                "Material3d": {"base_color": [0.1, 0.1, 0.1, 1.0], "roughness": 0.9},
                "Transform3d": {"translation": [0, 0, 0], "scale": [3000, 1, 3000]}
            }}),
        );
        for (i, x) in [-6.0, 0.0, 6.0].into_iter().enumerate() {
            s.ok(
                "create_entity",
                json!({"components": {
                    "Name": format!("maison {i}"),
                    "Model3d": {"model": "@cube", "tint": [0.6, 0.35, 0.25, 1.0]},
                    "Transform3d": {"translation": [x, 1.5, -14], "scale": [3, 3, 3]}
                }}),
            );
        }
        // Même préréglage sur toutes les machines.
        s.ok("set_render_quality", json!({"quality": "high"}));
        s
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.root.clone();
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

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let reply = self
            .call(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"));
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                _ => None,
            })
            .unwrap_or(Value::Null)
    }

    /// Capture depuis `eye` vers `look` ; `None` sans GPU.
    fn shot(&mut self, name: &str, eye: [f32; 3], look: [f32; 3]) -> Option<ImageData> {
        let args = json!({
            "width": 960, "height": 540, "eye": eye, "look_at": look
        });
        let reply = match self.call("screenshot", args) {
            Ok(reply) => reply,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return None;
            }
            Err(e) => panic!("{name} : {e}"),
        };
        let png = reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes.clone()),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }

    /// Laisse passer `seconds` de jeu.
    fn wait(&mut self, seconds: f32) {
        self.engine.run_ticks((seconds * 20.0).round() as u64);
    }
}

/// Images de contrôle : averse, ronds dans une flaque, gerbe d'une voiture, route qui sèche.
#[test]
fn rain_puddles_and_spray_are_shown() {
    let mut s = Session::new();
    s.ok("set_time_of_day", json!({"hour": 15, "day_length": 0}));
    s.ok(
        "set_sky",
        json!({"stratus": 1, "cumulus": 0, "cirrus": 0, "rain": 20}),
    );
    s.wait(600.0);
    let road = ([0.0, 1.7, 6.0], [0.0, 1.0, -14.0]);
    if s.shot("averse", road.0, road.1).is_none() {
        return;
    }
    s.shot("flaque", [0.0, 1.1, 6.0], [0.5, 0.0, 3.5]);
    let car = s.ok(
        "vehicle_spawn",
        json!({"preset": "berline", "position": [0, 0, 80], "yaw": 0}),
    )["id"]
        .clone();
    s.ok("vehicle_drive", json!({"id": car, "throttle": 1}));
    s.wait(5.0);
    let at = s.ok("vehicle_status", json!({"id": car}));
    println!("{at}");
    let z = at["position"][2].as_f64().unwrap_or(0.0) as f32;
    s.shot("gerbe", [5.0, 1.3, z - 9.0], [0.0, 0.6, z]);
    s.shot("gerbe-arriere", [2.5, 1.5, z + 12.0], [0.0, 0.6, z]);
    s.ok(
        "set_sky",
        json!({"stratus": 0.1, "cumulus": 0.2, "rain": 0}),
    );
    s.wait(1200.0);
    s.shot("seche-20-min", road.0, road.1);
}
