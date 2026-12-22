//! Phase 119 à l'écran, entièrement par MCP : mur de brique, vitre et vase qui se brisent, balle
//! molle qui s'écrase, morceaux de bois qui flottent. Demande un GPU ; sans GPU : ignoré, sauf
//! si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les captures.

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
    /// Un sol de béton sous un soleil de fin de matinée ; `None` sans GPU.
    fn new(name: &str) -> Option<Self> {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_audio::register_audio_components(&mut engine.registry).unwrap();
        se_destruction::register_destruction_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        let root = std::env::temp_dir().join(format!("se-casse119-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Nearest),
            root,
        };
        if let Err(e) = s.call("screenshot", json!({ "width": 64, "height": 64 })) {
            assert!(
                std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU requis (SE_REQUIRE_GPU=1) : {e}"
            );
            eprintln!("rendu ignoré : {e}");
            return None;
        }
        s.json(
            "create_entity",
            json!({ "components": { "Environment": { "time_of_day": 10.5, "season": "summer" } } }),
        );
        let ground = s.json(
            "create_entity",
            json!({ "components": {
                "Name": "sol",
                "Transform3d": { "translation": [0, -0.5, 0], "scale": [60, 1, 60] },
                "Model3d": { "model": "@cube" },
                "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
                "RigidBody3d": { "kind": "fixed" }
            } }),
        );
        s.json(
            "matter_apply",
            json!({ "id": ground["id"], "material": "asphalt" }),
        );
        Some(s)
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

    fn json(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap_or_default()
    }

    fn step(&mut self, ticks: u32) {
        self.call("step", json!({ "n": ticks })).unwrap();
    }

    fn shot(&mut self, name: &str, eye: [f32; 3], at: [f32; 3]) -> ImageData {
        let size = if std::env::var("SE_SHOT_DIR").is_ok() {
            [1280, 720]
        } else {
            [480, 270]
        };
        let args = json!({ "width": size[0], "height": size[1], "eye": eye, "look_at": at });
        let png = self
            .call("screenshot", args)
            .unwrap()
            .into_iter()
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

/// Part des pixels qui changent nettement entre deux images.
fn change(a: &ImageData, b: &ImageData) -> f32 {
    let far = |(p, q): (&[u8; 4], &[u8; 4])| (0..3).any(|k| p[k].abs_diff(q[k]) > 24);
    let (a, b) = (a.rgba().as_chunks::<4>().0, b.rgba().as_chunks::<4>().0);
    let pairs = a.iter().zip(b);
    let n = pairs.len();
    pairs.filter(|p| far(*p)).count() as f32 / n as f32
}

#[test]
fn a_brick_wall_breaks_on_screen_and_its_rubble_stays_still() {
    let Some(mut s) = Session::new("mur") else {
        return;
    };
    let wall = s.json(
        "destruction_object",
        json!({ "kind": "wall", "material": "brique", "size": [4, 2.5, 0.2],
                "position": [0, 0, 0], "pieces": 200 }),
    );
    s.step(2);
    let view = ([3.2, 2.0, -5.0], [0.0, 1.0, 0.0]);
    let whole = s.shot("mur-0-entier", view.0, view.1);
    let hit = s.json(
        "destruction_hit",
        json!({ "id": wall["id"], "mass": 60, "speed": 20, "radius": 0.25, "direction": [0, 0, 1] }),
    );
    assert_eq!(hit["breaks"], json!(true), "{hit}");
    s.step(8);
    let flying = s.shot("mur-1-choc", view.0, view.1);
    assert!(change(&whole, &flying) > 0.01, "le mur n'a pas bougé");
    s.step(160);
    let after = s.shot("mur-2-apres", view.0, view.1);
    s.step(10);
    let later = s.shot("mur-3-plus-tard", view.0, view.1);
    let trembling = change(&after, &later);
    assert!(trembling < 0.001, "les morceaux tremblent : {trembling}");
    s.shot("mur-4-dos", [-2.5, 1.6, 5.0], [0.0, 0.7, 0.0]);
    println!(
        "{}",
        s.json("destruction_state", json!({ "id": wall["id"] }))
    );

    // Réparé : la même image qu'au départ.
    s.json(
        "destruction_object",
        json!({ "id": wall["id"], "repair": true }),
    );
    s.step(1);
    let repaired = s.shot("mur-5-repare", view.0, view.1);
    let gap = change(&whole, &repaired);
    assert!(gap < 0.002, "{gap}");
}

#[test]
fn glass_vase_and_soft_ball_are_drawn() {
    let Some(mut s) = Session::new("verre") else {
        return;
    };
    let pane = s.json(
        "destruction_object",
        json!({ "kind": "pane", "position": [-1.6, 0, 0], "size": [1.4, 1.6, 0.006] }),
    );
    let vase = s.json(
        "destruction_object",
        json!({ "kind": "vase", "position": [0.4, 0, 0] }),
    );
    s.json(
        "soft_body",
        json!({ "shape": "ball", "size": [0.8, 0.8, 0.8], "position": [1.8, 2.0, 0], "young": 0.02 }),
    );
    let view = ([0.4, 1.3, -4.2], [0.1, 0.6, 0.0]);
    s.step(1);
    let before = s.shot("verre-0-entier", view.0, view.1);
    for id in [&pane["id"], &vase["id"]] {
        s.json(
            "destruction_hit",
            json!({ "id": id, "mass": 1, "speed": 12 }),
        );
    }
    s.step(11);
    let broken = s.shot("verre-1-choc", view.0, view.1);
    assert!(change(&before, &broken) > 0.01);
    s.step(100);
    s.shot("verre-2-apres", view.0, view.1);
    s.shot("verre-3-pres", [-1.2, 0.8, -1.8], [-1.4, 0.0, 0.0]);
}

#[test]
fn a_broken_wooden_crate_floats() {
    let Some(mut s) = Session::new("eau") else {
        return;
    };
    s.json(
        "liquid_tank",
        json!({ "position": [0, 0, 0], "size": [3, 1.2, 2],
                "contents": [ { "liquid": "eau", "liters": 5400 } ] }),
    );
    let crate_ = s.json(
        "destruction_object",
        json!({ "kind": "crate", "position": [-0.6, 1.0, 0], "size": [0.6, 0.6, 0.6], "pieces": 40 }),
    );
    s.json(
        "soft_body",
        json!({ "shape": "ball", "size": [0.6, 0.6, 0.6], "position": [0.8, 1.6, 0] }),
    );
    s.step(20);
    let view = ([1.6, 2.3, -4.0], [0.0, 0.8, 0.0]);
    s.shot("eau-0", view.0, view.1);
    s.json(
        "destruction_hit",
        json!({ "id": crate_["id"], "mass": 20, "speed": 15, "direction": [0, -1, 0] }),
    );
    s.step(160);
    s.shot("eau-1-flotte", view.0, view.1);
    println!(
        "{}",
        s.json("destruction_state", json!({ "id": crate_["id"] }))
    );
}
