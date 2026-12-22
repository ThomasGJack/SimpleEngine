//! Validation phase 120 (partie MCP) : une perte du GPU provoquée par `test_gpu_loss` en
//! pleine partie ne ferme pas le jeu ; le rendu revient en moins de 5 s, avec la même image.
//!
//! Rendu GPU réel (matériel ou logiciel). Sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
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

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

struct Session {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    capturer: Capturer,
}

impl Session {
    fn new() -> Self {
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(assets(), TextureFilter::Linear),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = assets();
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

    fn ok(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn screenshot(&mut self, name: &str) -> Option<ImageData> {
        let reply = match self.call("screenshot", json!({"width": 480, "height": 270})) {
            Ok(reply) => reply,
            Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {err}");
                return None;
            }
            Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
        };
        let png = reply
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
        Some(ImageData::from_png_bytes(&png, name).unwrap())
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

/// Perd le GPU entre deux captures de `scene`, puis compare.
fn survives_gpu_loss(scene: &str, name: &str) {
    let mut s = Session::new();
    s.ok("load_scene", json!({ "path": scene }));
    let Some(before) = s.screenshot(&format!("{name}_avant")) else {
        return;
    };
    let r = json_of(&s.ok("get_gpu_recovery", json!({})));
    assert_eq!(r["count"], json!(0), "{r}");

    s.ok("test_gpu_loss", json!({}));
    let r = json_of(&s.ok("get_gpu_recovery", json!({})));
    assert_eq!(r["pending"], json!(true), "{r}");

    let after = s.screenshot(&format!("{name}_apres")).unwrap();
    let r = json_of(&s.ok("get_gpu_recovery", json!({})));
    assert_eq!(r["count"], json!(1), "{r}");
    assert_eq!(r["pending"], json!(false), "{r}");
    let seconds = r["last_seconds"].as_f64().unwrap();
    println!(
        "{name} : rendu revenu en {seconds:.2} s, {}",
        r["last_steps"]
    );
    assert!(r["last_steps"].as_array().unwrap().len() >= 3, "{r}");
    // lavapipe compile et calcule sur le CPU : la durée n'a de sens que sur un vrai GPU.
    let software = se_render::GpuContext::new_headless()
        .unwrap()
        .adapter
        .get_info()
        .device_type
        == wgpu::DeviceType::Cpu;
    assert!(
        software || seconds < 5.0,
        "retour en {seconds} s : {}",
        r["last_steps"]
    );
    assert_eq!(before.rgba(), after.rgba(), "{name} : image changée");
}

#[test]
fn a_3d_game_survives_a_gpu_loss() {
    survives_gpu_loss("scenes/village3d.sescene", "perte_3d");
}

#[test]
fn a_2d_game_survives_a_gpu_loss() {
    survives_gpu_loss("scenes/demo.sescene", "perte_2d");
}
