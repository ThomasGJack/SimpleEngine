//! Pales des hélicoptères et hélices des avions à l'écran, uniquement par les outils MCP :
//! immobiles sans pilote, elles tournent dès qu'il est à bord.
//!
//! `SE_SHOT_DIR=dossier` enregistre les images, `SE_FILM=1` y ajoute celles d'un décollage.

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
    capturer: Capturer,
    assets: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_pales_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_vehicle::install(&mut engine).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(assets.clone(), TextureFilter::Linear),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        let assets = self.assets.clone();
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
        (rx.try_recv().unwrap()).unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        (self.call(tool, args).into_iter())
            .find_map(|c| match c {
                ToolContent::Json(v) => Some(v),
                ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                ToolContent::Png(_) => None,
            })
            .unwrap_or(Value::Null)
    }

    fn shot(&mut self, name: &str) -> image::RgbaImage {
        let size = if std::env::var("SE_FILM").is_ok() {
            [960, 540]
        } else {
            [480, 270]
        };
        let png = (self.call("screenshot", json!({ "width": size[0], "height": size[1] })))
            .into_iter()
            .find_map(|c| match c {
                ToolContent::Png(p) => Some(p),
                _ => None,
            })
            .unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), &png).unwrap();
        }
        image::load_from_memory(&png).unwrap().to_rgba8()
    }

    /// Part de l'image (‰) qui change d'un tick au suivant.
    fn moving(&mut self, name: &str) -> f64 {
        let a = self.shot(&format!("{name}_1"));
        self.ok("step", json!({ "n": 1 }));
        let b = self.shot(&format!("{name}_2"));
        let changed = (a.pixels().zip(b.pixels()))
            .filter(|(a, b)| (0..3).any(|i| a.0[i].abs_diff(b.0[i]) > 12))
            .count();
        changed as f64 * 1000.0 / f64::from(a.width() * a.height())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.assets);
    }
}

fn check(name: &str, create: (&str, Value), eye: [f32; 3], look: [f32; 2]) {
    if OffscreenRenderer::new(16, 16).is_err() {
        eprintln!("pas de carte graphique : test passé");
        return;
    }
    let mut rig = Rig::new(name);
    for components in [
        json!({ "Name": "Soleil", "Transform3d": { "translation": [0, 10, 0], "rotation": [-50, 35, 0] },
                "DirectionalLight": { "intensity": 3.0 } }),
        json!({ "Name": "Sol", "Transform3d": { "translation": [0, -0.01, 0], "scale": [400, 1, 400] },
                "Model3d": { "model": "@plan", "tint": [0.2, 0.3, 0.12, 1] } }),
        json!({ "Name": "Vue", "Transform3d": { "translation": eye, "rotation": [look[0], look[1], 0] },
                "Camera3d": { "fov": 50 } }),
    ] {
        rig.ok("create_entity", json!({ "components": components }));
    }
    let id = rig.ok(create.0, create.1)["id"].clone();
    rig.ok("step", json!({ "n": 40 }));
    rig.shot(&format!("{name}_avant"));
    let parked = rig.moving(&format!("{name}_arret"));
    let pilot = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "pilote", "Transform3d": {} } }),
    )["id"]
        .clone();
    rig.ok("vehicle_enter", json!({ "id": id, "passenger": pilot }));
    // Le pilote s'assoit et le rotor se lance.
    for _ in 0..30 {
        rig.ok("step", json!({ "n": 4 }));
        rig.shot(&format!("{name}_lancement"));
    }
    let running = rig.moving(&format!("{name}_marche"));
    println!("{name} : {parked:.2} ‰ de l'image change à l'arrêt, {running:.2} ‰ en marche");
    assert!(
        parked < 0.2,
        "{name} : {parked:.2} ‰ de l'image bouge sans pilote"
    );
    assert!(
        running > 1.0,
        "{name} : {running:.2} ‰, les pales ne tournent pas"
    );
    if std::env::var("SE_FILM").is_ok() {
        rig.ok(
            "vehicle_drive",
            json!({ "id": id, "throttle": 0, "buttons": ["throttle_up"] }),
        );
        for i in 0..100 {
            rig.shot(&format!("{name}_film_{i:03}"));
            rig.ok("step", json!({ "n": 1 }));
        }
    }
}

#[test]
fn a_helicopter_turns_its_rotors() {
    check(
        "helicoptere",
        (
            "vehicle_design",
            json!({ "name": "helico", "example": "helicoptere", "position": [0, 0, 0] }),
        ),
        [-9.0, 5.0, -10.0],
        [-14.0, -138.0],
    );
}

#[test]
fn a_plane_turns_its_propeller() {
    check(
        "avion",
        (
            "vehicle_design",
            json!({ "name": "avion", "example": "avion", "position": [0, 0, 0] }),
        ),
        [-4.0, 2.6, -8.0],
        [-9.0, -153.0],
    );
}
