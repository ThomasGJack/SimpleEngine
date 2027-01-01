//! Validation phase 97 (partie MCP) : le rythme des images se règle par
//! `set_frame_pacing` (limite de FPS, mode de présentation, latence ; annulable), le
//! travail réparti de Lueur par `set_render_effect` (effet `cadence`), et le profil le dit.
//!
//! La partie capture demande un GPU (matériel ou logiciel) ; sans GPU elle est ignorée,
//! sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::AdvancedRendering;
use se_mcp::{
    McpLog, McpRequest, RunState, ScreenshotRequest, ToolContent, ToolContext, handle_request,
};
use se_render::{ImageData, PresentChoice, TextureFilter};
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

fn quality(s: &mut Session) -> Option<AdvancedRendering> {
    let world = &mut s.engine.world;
    let mut query = world.query::<&AdvancedRendering>();
    query.iter(world).next().copied()
}

#[test]
fn frame_pacing_is_driven_by_mcp() {
    let mut s = Session::new();
    // Erreurs lisibles.
    let err = s.call("set_frame_pacing", json!({})).unwrap_err();
    assert!(err.contains("fps_limit"), "{err}");
    let err = s
        .call("set_frame_pacing", json!({"present": "turbo"}))
        .unwrap_err();
    assert!(err.contains("vsync") && err.contains("immediate"), "{err}");
    let err = s
        .call("set_frame_pacing", json!({"fps_limit": 5}))
        .unwrap_err();
    assert!(err.contains("fps_limit"), "{err}");
    let err = s
        .call("set_frame_pacing", json!({"frame_latency": 7}))
        .unwrap_err();
    assert!(err.contains("frame_latency"), "{err}");
    assert!(quality(&mut s).is_none());

    // Réglage par l'IA : appliqué par la fenêtre (même résolution que le client).
    let reply = s.ok(
        "set_frame_pacing",
        json!({"fps_limit": 144, "present": "fast", "frame_latency": 1}),
    );
    let v = json_of(&reply);
    assert_eq!(v["render_quality"]["present"], json!("fast"), "{v}");
    let q = quality(&mut s).unwrap();
    let target = client::pacing::resolve(Some(&q), &client::pacing::PacingOptions::default(), true);
    assert_eq!(target.present, PresentChoice::Fast);
    assert_eq!(target.latency, 1);
    assert!((target.fps_limit - 144.0).abs() < 1e-3);

    // Seuls les champs donnés changent ; present à null revient au réglage du joueur.
    s.ok("set_frame_pacing", json!({"present": null}));
    let q = quality(&mut s).unwrap();
    assert_eq!(q.present, None);
    assert_eq!((q.frame_latency, q.fps_limit as u32), (1, 144));
    let target =
        client::pacing::resolve(Some(&q), &client::pacing::PacingOptions::default(), false);
    assert_eq!(target.present, PresentChoice::Immediate);

    // Images créées : coupées tant que le jeu ne les demande pas.
    assert!(!target.created_frames);
    let err = s
        .call("set_frame_pacing", json!({"created_frames": "oui"}))
        .unwrap_err();
    assert!(err.contains("created_frames"), "{err}");
    s.ok("set_frame_pacing", json!({"created_frames": true}));
    let q = quality(&mut s).unwrap();
    let options = client::pacing::PacingOptions::default();
    assert!(client::pacing::resolve(Some(&q), &options, true).created_frames);
    s.ok("undo", json!({}));

    // undo : retour au réglage précédent, puis plus de réglage du tout.
    s.ok("undo", json!({}));
    assert_eq!(
        quality(&mut s).unwrap().present,
        Some(se_ecs::PresentMode::Fast)
    );
    s.ok("undo", json!({}));
    assert!(quality(&mut s).is_none());
}

#[test]
fn cadence_effect_and_profile_through_mcp() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    s.ok("set_render_quality", json!({"quality": "medium"}));
    s.ok(
        "set_render_effect",
        json!({"effect": "cadence", "settings": {"spread_lueur": false}}),
    );
    if s.screenshot("cadence_mcp").is_none() {
        return;
    }
    let p = json_of(&s.ok("get_render_profile", json!({})));
    assert_eq!(p["render_cadence"]["spread_lueur"], json!(false), "{p}");
    assert_eq!(p["render_cadence"]["early_submit"], json!(true), "{p}");
    assert!(p["profile"].get("early_submit").is_some(), "{p}");
    assert!(p["profile"].get("lueur_cascades_updated").is_some(), "{p}");
    let err = s
        .call(
            "set_render_effect",
            json!({"effect": "cadence", "settings": {"async": true}}),
        )
        .unwrap_err();
    assert!(err.contains("async"), "{err}");
}
