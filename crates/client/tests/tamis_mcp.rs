//! Validation phase 91 (partie MCP) : le profil de l'image se lit par
//! `get_render_profile`, le tri des objets (Tamis) se règle par `set_render_effect`
//! (effet `culling`) sans changer l'image, et s'annule avec `undo`.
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
fn render_profile_and_culling_are_driven_by_mcp() {
    let mut s = Session::new();
    // Sans image : erreur qui dit quoi faire.
    let err = s.call("get_render_profile", json!({})).unwrap_err();
    assert!(err.contains("screenshot"), "{err}");
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    s.ok("set_render_quality", json!({"quality": "low"}));
    let Some(culled) = s.screenshot("tamis_mcp_actif") else {
        return;
    };
    let p = json_of(&s.ok("get_render_profile", json!({})));
    let profile = &p["profile"];
    let instances = profile["instances"].as_u64().unwrap();
    assert!(instances > 0, "{p}");
    assert!(profile["main_drawn"].as_u64().unwrap() > 0, "{p}");
    assert!(profile["views"].as_u64().unwrap() >= 2, "{p}");
    assert_eq!(p["culling"]["enabled"], json!(true), "{p}");
    // Phase 93 : occlusion Hi-Z active par défaut, ses compteurs sont dans le profil.
    assert_eq!(p["culling"]["occlusion"], json!(true), "{p}");
    assert!(profile["main_occluded"].is_u64(), "{p}");
    if profile["gpu_timing"] == json!(true) {
        assert!(!profile["passes"].as_array().unwrap().is_empty(), "{p}");
    }

    // Tri coupé par l'IA : tout est dessiné partout, l'image ne change pas.
    let reply = json_of(&s.ok(
        "set_render_effect",
        json!({"effect": "culling", "settings": {"enabled": false}}),
    ));
    // Phase 105 : la réponse décrit cet effet, et rien d'autre.
    let summary = reply["result"]["summary"].as_str().unwrap();
    assert!(summary.starts_with("effet culling"), "{reply}");
    assert!(!summary.contains("créée"), "{reply}");
    let all = s.screenshot("tamis_mcp_coupe").unwrap();
    let p = json_of(&s.ok("get_render_profile", json!({})));
    let profile = &p["profile"];
    assert_eq!(profile["main_drawn"].as_u64().unwrap(), instances, "{p}");
    assert_eq!(profile["main_outside"], json!(0), "{p}");
    assert_eq!(profile["shadow_culled"], json!(0), "{p}");
    let changed = different_pixels(&culled, &all);
    let total = (culled.width() * culled.height()) as usize;
    assert!(
        changed * 200 < total,
        "le tri change {changed} pixels sur {total}"
    );

    // Réglage inconnu : erreur qui nomme le champ.
    let err = s
        .call(
            "set_render_effect",
            json!({"effect": "culling", "settings": {"pixels": 2}}),
        )
        .unwrap_err();
    assert!(err.contains("pixels"), "{err}");

    // undo : le tri revient.
    s.ok("undo", json!({}));
    s.screenshot("tamis_mcp_undo").unwrap();
    let p = json_of(&s.ok("get_render_profile", json!({})));
    assert_eq!(p["culling"]["enabled"], json!(true), "{p}");
}
