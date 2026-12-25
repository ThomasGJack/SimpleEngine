//! Phase 204 à l'écran, entièrement par MCP : trois verres, bois, béton armé, fissures, machine
//! d'essai. Demande un GPU ; sans GPU : ignoré, sauf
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
        let root = std::env::temp_dir().join(format!("se-casse204-{name}-{}", std::process::id()));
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
fn three_glasses_break_three_ways() {
    let Some(mut s) = Session::new("verres") else {
        return;
    };
    let panes = ["glass", "glass_tempered", "glass_laminated"].map(|material| {
        let x = match material {
            "glass" => -1.7,
            "glass_tempered" => 0.0,
            _ => 1.7,
        };
        s.json(
            "destruction_object",
            json!({ "kind": "pane", "material": material, "position": [x, 0.02, 0],
                    "size": [1.4, 1.6, 0.006] }),
        )["id"]
            .clone()
    });
    let view = ([0.6, 1.25, -4.2], [0.0, 0.65, 0.0]);
    s.step(1);
    let before = s.shot("verres-0-entiers", view.0, view.1);
    for id in &panes {
        s.json(
            "destruction_hit",
            json!({ "id": id, "mass": 1.0, "speed": 14 }),
        );
    }
    s.step(1);
    s.shot("verres-1-choc", view.0, view.1);
    s.step(6);
    let broken = s.shot("verres-2-chute", view.0, view.1);
    assert!(change(&before, &broken) > 0.01);
    s.step(90);
    s.shot("verres-3-apres", view.0, view.1);
    s.shot("verres-4-des", [0.3, 0.45, -1.3], [0.0, 0.0, -0.1]);
    s.shot("verres-5-ordinaire", [-1.4, 1.0, -2.0], [-1.7, 0.7, 0.0]);
    s.shot("verres-6-feuillete", [1.4, 1.0, -2.0], [1.7, 0.7, 0.0]);
}

#[test]
fn a_loaded_beam_shows_its_cracks() {
    let Some(mut s) = Session::new("fissures") else {
        return;
    };
    for (z, material) in [(-0.5, "concrete"), (0.5, "concrete")] {
        let beam = s.json(
            "destruction_object",
            json!({ "kind": "floor", "material": material, "position": [0, 0.9, z],
                    "size": [2.0, 0.1, 0.35] }),
        );
        s.step(1);
        let state = s.json("destruction_state", json!({ "id": beam["id"] }));
        let limit = state["breakable"][0]["resistance"]["load_at_center_kg"]
            .as_f64()
            .unwrap();
        // Le poids monte jusqu'à la première fissure ; il s'arrête avant la rupture.
        let weight = |share: f64| {
            json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } },
                    "density": share * limit / 0.008 })
        };
        let load = s.json(
            "create_entity",
            json!({ "components": {
                "Transform3d": { "translation": [0, 1.1, z], "scale": [0.2, 0.2, 0.2] },
                "Model3d": { "model": "@cube" },
                "Collider3d": weight(0.5),
                "RigidBody3d": { "kind": "dynamic" }
            } }),
        );
        let cracked = (25..200).map(|k| 0.02 * f64::from(k)).find(|share| {
            s.json(
                "set_component",
                json!({ "id": load["id"], "name": "Collider3d", "value": weight(*share) }),
            );
            s.step(8);
            let state = s.json("destruction_state", json!({ "id": beam["id"] }));
            assert_eq!(state["broken"], json!([]), "{material} cède sans fissurer");
            state["breakable"][0]["cracks"][0]["depth"]
                .as_f64()
                .is_some_and(|d| d > 0.2)
        });
        println!("{material} : fissure nette à {cracked:?} fois la charge annoncée");
        assert!(cracked.is_some());
    }
    s.shot("fissures-0", [0.7, 0.55, -2.0], [0.0, 0.95, -0.4]);
    s.shot("fissures-1", [0.25, 0.7, -1.2], [0.0, 0.92, -0.5]);
    s.shot("fissures-2", [0.25, 0.7, 1.2], [0.0, 0.92, 0.5]);
}

#[test]
fn the_testing_machine_draws_its_curve() {
    let Some(mut s) = Session::new("banc") else {
        return;
    };
    for (n, material, trial) in [
        ("pin-flexion", "pine", "bending"),
        ("acier-traction", "steel", "tension"),
        ("beton-compression", "concrete", "compression"),
        ("trempe-choc", "glass_tempered", "impact"),
        ("verre-flexion", "glass", "bending"),
    ] {
        let out = s
            .call(
                "test_bench",
                json!({ "material": material, "trial": trial, "duration": 3, "yaw": 180 }),
            )
            .unwrap();
        let (mut id, mut png) = (Value::Null, None);
        for part in out {
            match part {
                ToolContent::Text(t) => {
                    id = serde_json::from_str::<Value>(&t).unwrap()["id"].clone()
                }
                ToolContent::Json(v) => id = v["id"].clone(),
                ToolContent::Png(bytes) => png = Some(bytes),
            }
        }
        let png = png.expect("image de la machine");
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("banc-{n}.png")), &png).unwrap();
        }
        let peak = ImageData::from_png_bytes(&png, "banc").unwrap();
        s.step(70);
        let state = s.json("destruction_state", json!({ "id": id }));
        assert_eq!(state["benches"][0]["progress"], json!(1.0), "{state}");
        let after = s.shot(
            &format!("banc-{n}-fin"),
            [-0.45, 1.35, -2.3],
            [-0.55, 1.0, 0.0],
        );
        assert!(peak.rgba().len() > 100 && after.rgba().len() > 100);
        s.json("delete_entity", json!({ "id": id, "confirm": true }));
    }
}
