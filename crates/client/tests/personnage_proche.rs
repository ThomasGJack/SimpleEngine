//! Un personnage animé vu de près garde le relief et la rugosité de son modèle Blender ; plus
//! loin, il rejoint la foule. Fait par MCP, comme l'IA le ferait.
//!
//! `SE_SHOT_DIR=dossier` enregistre les captures.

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
    assets: PathBuf,
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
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
            assets_root: &self.assets,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap()
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let reply = self.call(tool, args).unwrap();
        let text = reply.iter().find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            _ => None,
        });
        text.unwrap()
    }

    fn shot(&mut self, name: &str) -> Option<ImageData> {
        let reply = match self.call("screenshot", json!({"width": 320, "height": 240})) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {err}");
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
            std::fs::write(Path::new(&dir).join(format!("proche_{name}.png")), &png).unwrap();
        }
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }
}

fn changed(a: &ImageData, b: &ImageData) -> f32 {
    let (a, b) = (a.rgba().as_chunks::<4>().0, b.rgba().as_chunks::<4>().0);
    let far = |(p, q): &(&[u8; 4], &[u8; 4])| (0..3).any(|k| p[k].abs_diff(q[k]) > 12);
    a.iter().zip(b).filter(far).count() as f32 / a.len() as f32
}

#[test]
fn a_near_character_keeps_its_relief() {
    let assets = std::env::temp_dir().join(format!("se_proche_{}", std::process::id()));
    std::fs::create_dir_all(assets.join("models")).unwrap();
    let arm = Path::new(env!("CARGO_MANIFEST_DIR")).join("../render/tests/matieres/bras.glb");
    std::fs::copy(arm, assets.join("models/bras.glb")).unwrap();
    let mut s = Session {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        run: RunState::default(),
        log: McpLog::default(),
        capturer: Capturer::new(&assets, TextureFilter::Linear),
        assets: assets.clone(),
    };
    s.json(
        "create_entity",
        json!({"name": "camera", "components": {
            "Camera3d": {"fov": 50, "target": [0, 1, 0]},
            "Transform3d": {"translation": [2, 1.5, 2.6]}
        }}),
    );
    s.json(
        "create_entity",
        json!({"name": "soleil", "components": {
            "DirectionalLight": {"direction": [-0.5, -0.8, -0.45], "intensity": 3}
        }}),
    );
    s.json(
        "create_entity",
        json!({"name": "bras", "components": {
            "Model3d": {"model": "models/bras.glb"},
            "Transform3d": {"translation": [0, 0, 0]},
            "Animator": {"clip": "plier", "speed": 1}
        }}),
    );
    let Some(near) = s.shot("cartes") else {
        return;
    };
    let stats = s.json("crowd_stats", json!({}));
    assert_eq!((&stats["full"], &stats["total"]), (&json!(1), &json!(0)));

    // Réglage à 0 : le même personnage passe par la foule, sans son relief.
    s.json(
        "crowd_settings_set",
        json!({"settings": {"full_distance": 0}}),
    );
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let crowd = s.shot("foule").unwrap();
    let stats = s.json("crowd_stats", json!({}));
    assert_eq!((&stats["full"], &stats["total"]), (&json!(0), &json!(1)));
    let part = changed(&near, &crowd);
    println!("pixels changés : {part}");
    assert!(part > 0.01, "le relief ne se voit pas de près : {part}");
    let _ = std::fs::remove_dir_all(&assets);
}
