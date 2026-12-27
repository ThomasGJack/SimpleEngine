//! Phase 174 par MCP : « verse un tas de gravats contre le mur », le tas à l'image, puis une
//! caisse lourde qui le bouscule. Demande un GPU ; sans GPU : images ignorées, sauf si
//! `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les captures.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use client::rubble_view::RubbleHeaps;
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_physics::Physics3dConfig;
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
    /// `None` sans GPU.
    fn new(name: &str) -> Option<Self> {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_destruction::install_physics_with_destruction(&mut engine, Physics3dConfig::default());
        let root = std::env::temp_dir().join(format!("se-gravats-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut session = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        };
        if let Err(e) = session.call("screenshot", json!({ "width": 64, "height": 64 })) {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis (SE_REQUIRE_GPU=1) : {e}"
            );
            eprintln!("rendu ignoré : {e}");
            return None;
        }
        Some(session)
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, req: &ScreenshotRequest| capturer.capture(engine, req);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn create(&mut self, components: Value) {
        let args = json!({ "components": components });
        self.call("create_entity", args).unwrap();
    }

    fn shot(&mut self, name: &str) -> ImageData {
        let args = json!({ "width": 640, "height": 360, "eye": [4.0, 2.6, 5.0],
            "look_at": [0.0, 0.3, 0.0] });
        let png = (self.call("screenshot", args).unwrap().into_iter())
            .find_map(|c| match c {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        ImageData::from_png_bytes(&png, name).unwrap()
    }
}

/// Part des pixels nettement plus rouges que gris : la brique du tas.
fn bricks(image: &ImageData) -> f32 {
    let red = |p: &&[u8; 4]| i32::from(p[0]) > i32::from(p[2]) + 40;
    let pixels = image.rgba().as_chunks::<4>().0.iter();
    let all = pixels.len() as f32;
    pixels.filter(red).count() as f32 / all
}

#[test]
fn a_heap_is_poured_by_one_component_and_seen_at_rest() {
    let Some(mut ai) = Session::new("tas") else {
        return;
    };
    ai.create(json!({ "Name": "Dalle",
        "Transform3d": { "translation": [0.0, -0.5, 0.0], "scale": [40.0, 1.0, 40.0] },
        "Model3d": { "model": "@cube", "tint": [0.32, 0.31, 0.3, 1.0] } }));
    ai.create(
        json!({ "Name": "Dalle solide", "Transform3d": { "translation": [0.0, -0.5, 0.0] },
        "Collider3d": { "shape": { "box": { "half_extents": [20.0, 0.5, 20.0] } } } }),
    );
    ai.create(json!({ "Name": "Soleil",
        "DirectionalLight": { "direction": [-0.8, -0.6, -0.35], "intensity": 3.2 } }));
    ai.call("step", json!({ "n": 2 })).unwrap();
    let bare = bricks(&ai.shot("gravats_vide"));
    ai.create(json!({ "Name": "Gravats", "Transform3d": {},
        "LooseDebris": { "count": 1500, "area": [2.0, 2.0], "color": [0.45, 0.13, 0.07] } }));
    ai.call("step", json!({ "n": 1 })).unwrap();
    let heap = bricks(&ai.shot("gravats_tas"));
    assert!(
        heap > bare + 0.03,
        "le tas ne se voit pas : {bare} puis {heap}"
    );
    let heaps = ai.engine.world.get_non_send::<RubbleHeaps>().unwrap();
    assert_eq!(heaps.pieces(), 1500);
}

/// Le serveur ne garde que quelques morceaux ; ceux qu'il retire restent chez le joueur.
#[test]
fn pieces_dropped_by_the_budget_stay_on_screen() {
    let Some(mut ai) = Session::new("restes") else {
        return;
    };
    ai.create(
        json!({ "Name": "Dalle solide", "Transform3d": { "translation": [0.0, -0.5, 0.0] },
        "Collider3d": { "shape": { "box": { "half_extents": [20.0, 0.5, 20.0] } } } }),
    );
    ai.create(json!({ "DestructionSettings": { "max_debris": 30 } }));
    for x in [0.0, 3.0] {
        ai.create(
            json!({ "Name": "Mur", "Transform3d": { "translation": [x, 1.0, 0.0] },
            "Collider3d": { "shape": { "box": { "half_extents": [1.0, 1.0, 0.1] } } },
            "Breakable": { "pieces": 30, "strength": 0.0, "anchors": "none" } }),
        );
        for _ in 0..4 {
            ai.call("step", json!({ "n": 3 })).unwrap();
            ai.shot("gravats_restes");
        }
    }
    let heaps = ai.engine.world.get_non_send::<RubbleHeaps>().unwrap();
    assert!(heaps.pieces() >= 10, "{} morceaux", heaps.pieces());
}
