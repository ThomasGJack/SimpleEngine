//! Validation phase 70 (partie MCP) : Lueur se règle par `set_render_effect` (effet
//! `lueur`), son état se lit par `get_lueur`, il change la capture et s'annule avec `undo`.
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

fn different_pixels(a: &ImageData, b: &ImageData) -> usize {
    a.rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 6))
        .count()
}

#[test]
fn lueur_is_driven_by_mcp_and_reports_its_state() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    // Préréglage bas : Lueur coupée (repli sur les sondes de la phase 20).
    s.ok("set_render_quality", json!({"quality": "low"}));
    let Some(low) = s.screenshot("lueur_mcp_bas") else {
        return;
    };
    let state = json_of(&s.ok("get_lueur", json!({})));
    assert_eq!(state["state"]["active"], json!(false), "{state}");
    assert_eq!(state["effective"]["enabled"], json!(false), "{state}");

    // Activée en logiciel par l'IA (même préréglage) : l'image change.
    s.ok(
        "set_render_effect",
        json!({"effect": "lueur", "settings": {"enabled": true, "mode": "software"}}),
    );
    let lit = s.screenshot("lueur_mcp_logiciel").unwrap();
    let state = json_of(&s.ok("get_lueur", json!({})));
    assert_eq!(state["state"]["active"], json!(true), "{state}");
    assert_eq!(state["state"]["tracing"], json!("logiciel"), "{state}");
    assert_eq!(
        state["scene_override"]["mode"],
        json!("software"),
        "{state}"
    );
    assert!(state["state"]["probes"].as_u64().unwrap() > 0, "{state}");
    assert!(state["state"]["instances"].as_u64().unwrap() > 0, "{state}");
    let changed = different_pixels(&low, &lit);
    assert!(changed > 500, "Lueur ne change que {changed} pixels");

    // Réglage inconnu : erreur qui liste les champs.
    let err = s
        .call(
            "set_render_effect",
            json!({"effect": "lueur", "settings": {"rayons": 8}}),
        )
        .unwrap_err();
    assert!(err.contains("rayons"), "{err}");

    // undo : retour à l'image sans Lueur.
    s.ok("undo", json!({}));
    let back = s.screenshot("lueur_mcp_undo").unwrap();
    assert_eq!(
        different_pixels(&low, &back),
        0,
        "undo n'a pas restauré l'image"
    );
    let state = json_of(&s.ok("get_lueur", json!({})));
    assert_eq!(state["state"]["active"], json!(false), "{state}");
}
