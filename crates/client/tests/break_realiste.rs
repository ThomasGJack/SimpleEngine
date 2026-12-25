//! Le break de `demos/piste-essais` à l'écran : ouvertures, vue éclatée, direction, suspension.
//!
//! Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`. `SE_SHOT_DIR=dossier` enregistre les images.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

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
    fn new() -> Option<Self> {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/piste-essais/assets");
        let mut s = Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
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
        s.json(
            "create_entity",
            json!({ "components": {
                "Name": "sol",
                "Transform3d": { "translation": [0, -0.5, 0], "scale": [200, 1, 200] },
                "Model3d": { "model": "@cube", "tint": [0.2, 0.2, 0.21, 1] },
                "Collider3d": { "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } },
                "RigidBody3d": { "kind": "fixed" }
            } }),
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

    fn equip(&mut self, id: &Value, value: Value) {
        self.json(
            "set_component",
            json!({ "id": id, "component": "VehicleEquipment", "value": value }),
        );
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
fn everything_opens_and_the_mechanics_show() {
    let Some(mut s) = Session::new() else {
        return;
    };
    let car = s.json(
        "vehicle_spawn",
        json!({ "type": "vehicles/cevenne.sevehicle", "position": [0, 0, 0], "yaw": 0 }),
    );
    let id = car["id"].clone();
    s.json("step", json!({ "n": 20 }));
    let front = ([-3.4, 1.7, -4.6], [0.0, 0.65, -0.3]);
    let side = ([-3.9, 1.0, -2.6], [0.0, 0.45, -1.2]);
    let closed = s.shot("1_fermee", front.0, front.1);
    s.equip(
        &id,
        json!({ "doors": [1, 1, 1, 1], "windows": [0.5, 0, 1, 0], "hood": 1, "trunk": 1 }),
    );
    // Chaque ouverture prend son temps : l'horloge avance.
    s.json("step", json!({ "n": 100 }));
    let open = s.shot("2_ouverte", front.0, front.1);
    assert!(change(&closed, &open) > 0.05, "{}", change(&closed, &open));
    s.shot("3_ouverte_arriere", [3.6, 1.9, 4.9], [0.0, 0.7, 0.4]);
    s.equip(&id, json!({ "cutaway": true, "slow_motion": 0.01 }));
    s.json("step", json!({ "n": 100 }));
    s.shot("4_eclatee", front.0, front.1);
    s.shot("5_eclatee_moteur", side.0, side.1);
    s.json(
        "vehicle_drive",
        json!({ "id": id, "throttle": 0, "steer": 1 }),
    );
    s.json("step", json!({ "n": 30 }));
    s.shot("6_braquee", [-1.5, 0.35, -3.6], [-0.2, 0.32, -1.3]);
    s.shot("7_dessous", [0.0, 0.04, -3.2], [0.0, 0.42, -1.2]);
}

#[test]
fn zz_driver() {
    let Some(mut s) = Session::new() else { return };
    s.json("vehicle_spawn", json!({ "type": "vehicles/cevenne.sevehicle", "position": [0, 0, 0], "yaw": 0 }));
    for (x, z, c) in [(-6.0, -16.0, [0.8, 0.1, 0.1, 1.0]), (3.0, -14.0, [0.1, 0.3, 0.8, 1.0]), (0.0, -30.0, [0.8, 0.7, 0.2, 1.0])] {
        s.json("create_entity", json!({ "components": {
            "Transform3d": { "translation": [x, 1.5, z], "scale": [3, 3, 3] },
            "Model3d": { "model": "@cube", "tint": c } } }));
    }
    s.json("step", json!({ "n": 20 }));
    let q = s.json("set_render_quality", json!({ "quality": "ultra" }));
    println!("{q}");
    s.shot("volant_ultra", [-0.38, 1.18, 0.25], [-0.3, 1.05, -6.0]);
    s.shot("dehors_ultra", [-2.6, 1.5, -4.2], [0.0, 0.9, 0.0]);
}
