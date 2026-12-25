//! `detail_show` : la boîte de chaque objet mou dans la couleur de son niveau, rouge quand la
//! limite de temps l'allège (phase 184).
//!
//! `SE_CAPTURES=<dossier>` garde les images.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{ImageData, TextureFilter};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    assets: PathBuf,
    capturer: Capturer,
    png: Vec<u8>,
}

impl Rig {
    fn new() -> Self {
        let assets = std::env::temp_dir().join(format!("se_detail_{}", std::process::id()));
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        let config = se_physics::Physics3dConfig::default();
        se_destruction::install_physics_with_destruction(&mut engine, config);
        Self {
            engine,
            history: CommandHistory::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            assets,
            png: Vec::new(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut RunState { paused: true },
            log: &mut McpLog::default(),
            assets_root: &self.assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        let content = rx.try_recv().unwrap();
        for c in content.unwrap_or_else(|e| panic!("{tool} : {e}")) {
            if let ToolContent::Png(p) = c {
                self.png = p;
            }
        }
    }

    /// Pixels nettement bleus et nettement rouges de la vue.
    fn colors(&mut self, name: &str) -> (usize, usize) {
        self.call(
            "screenshot",
            json!({ "eye": [0.0, 2.0, 4.0], "look_at": [0.0, 0.4, 0.0], "width": 640, "height": 360 }),
        );
        if let Ok(folder) = std::env::var("SE_CAPTURES") {
            std::fs::write(PathBuf::from(folder).join(format!("{name}.png")), &self.png).unwrap();
        }
        let image = ImageData::from_png_bytes(&self.png, name).unwrap();
        let pixels = (0..image.height()).flat_map(|y| (0..image.width()).map(move |x| (x, y)));
        let (mut cold, mut red) = (0, 0);
        for (x, y) in pixels {
            let [r, g, b, _] = image.pixel(x, y).unwrap().map(i32::from);
            cold += usize::from(b.max(g) > r + 60);
            red += usize::from(r > b.max(g) + 60);
        }
        (cold, red)
    }
}

#[test]
fn zones_are_drawn_and_turn_red_when_time_is_short() {
    let mut rig = Rig::new();
    rig.call(
        "create_entity",
        json!({ "name": "sol", "components": {
            "Transform3d": { "translation": [0.0, -0.5, 0.0], "scale": [10.0, 1.0, 10.0] },
            "Model3d": { "model": "@cube" },
            "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }
        } }),
    );
    for (x, size) in [(-1.2, 0.3), (0.0, 0.6), (1.2, 0.9)] {
        rig.call(
            "soft_body",
            json!({ "shape": "box", "size": [size, size, size], "young": 0.1,
                    "position": [x, size, 0.0] }),
        );
    }
    for _ in 0..12 {
        rig.engine.tick();
    }
    let without = rig.colors("detail-cache");
    rig.call("detail_show", json!({ "on": true }));
    let shown = rig.colors("detail-montre");
    assert!(shown.0 > without.0 + 1000, "{without:?} puis {shown:?}");
    assert!(shown.1 < without.1 + 200, "{without:?} puis {shown:?}");
    rig.call(
        "detail_settings",
        json!({ "system": "physics", "ms": 0.01 }),
    );
    let eased = rig.colors("detail-allege");
    assert!(eased.1 > without.1 + 1000, "{without:?} puis {eased:?}");
}
