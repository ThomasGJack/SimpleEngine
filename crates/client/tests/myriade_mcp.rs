//! Validation phase 71 (partie MCP) : l'IA ajoute des centaines de lumières ombrées en une
//! commande (`lights_add`), lit l'état de Myriade (`get_myriade`), le règle par
//! `set_render_effect` (effet `myriade`) et annule avec `undo`.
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

#[allow(dead_code)]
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
fn myriade_lights_are_added_and_driven_by_mcp() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    s.ok("set_render_quality", json!({"quality": "medium"}));
    // Nuit : les lampes se voient.
    s.ok("set_time_of_day", json!({"hour": 23}));
    let Some(before) = s.screenshot("myriade_mcp_avant") else {
        return;
    };
    let lights: Vec<Value> = (0..300)
        .map(|i| {
            let color = [[1.0, 0.6, 0.3], [0.3, 0.6, 1.0], [1.0, 0.3, 0.6]][(i % 3) as usize];
            json!({
                "position": [f64::from(i % 20) * 1.5 - 15.0, 0.6, f64::from(i / 20) * 1.5 - 12.0],
                "color": color,
                "intensity": 4.0,
                "range": 3.0,
            })
        })
        .collect();
    let out = json_of(&s.ok("lights_add", json!({ "lights": lights })));
    assert_eq!(out["created"], 300);
    let after = s.screenshot("myriade_mcp_300").unwrap();
    assert!(different_pixels(&before, &after) > 2000);
    let state = json_of(&s.ok("get_myriade", json!({})));
    let st = &state["state"];
    assert_eq!(st["active"], true, "{state}");
    assert!(st["lights"].as_u64().unwrap() >= 300, "{state}");
    assert!(st["visible"].as_u64().unwrap() > 8, "{state}");
    assert_eq!(state["effective"]["shadow_rays"], 2, "{state}");

    // Coupé par la scène : 16 lumières au plus, image différente ; puis annulé.
    s.ok(
        "set_render_effect",
        json!({"effect": "myriade", "settings": {"enabled": false}}),
    );
    let off = s.screenshot("myriade_mcp_coupe").unwrap();
    assert!(different_pixels(&after, &off) > 1000);
    let state = json_of(&s.ok("get_myriade", json!({})));
    assert_eq!(state["state"]["active"], false, "{state}");
    assert_eq!(state["scene_override"]["enabled"], false, "{state}");
    s.ok("undo", json!({}));
    s.screenshot("myriade_mcp_retour").unwrap();
    assert_eq!(
        json_of(&s.ok("get_myriade", json!({})))["state"]["active"],
        true
    );

    // Erreurs lisibles.
    let err = s
        .call("lights_add", json!({"lights": [{"position": [0, 1]}]}))
        .unwrap_err();
    assert!(err.contains("position"), "{err}");
    let err = s
        .call(
            "set_render_effect",
            json!({"effect": "myriade", "settings": {"rayons": 2}}),
        )
        .unwrap_err();
    assert!(err.contains("rayons"), "{err}");
}
