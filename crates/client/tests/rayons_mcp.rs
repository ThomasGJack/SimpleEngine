//! Validation phase 104 (partie MCP) : le ray tracing matériel se règle par
//! `set_raytracing` (modes) et `set_render_effect` (effet `ray_tracing`), son état se lit par
//! `get_ray_tracing`, il change la capture et s'annule avec `undo`. Sur un GPU sans ray
//! tracing, les mêmes appels réussissent et l'état explique le repli.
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
fn ray_tracing_is_driven_by_mcp_and_reports_its_state_or_fallback() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    s.ok("set_render_quality", json!({"quality": "low"}));
    let Some(low) = s.screenshot("rayons_mcp_bas") else {
        return;
    };
    let state = json_of(&s.ok("get_ray_tracing", json!({})));
    let supported = state["state"]["supported"].as_bool().unwrap();
    assert_eq!(state["effective"]["enabled"], false, "{state}");
    assert_eq!(state["state"]["reflections"], false, "{state}");

    // Mode « full » : ombres douces + reflets + occlusion.
    let reply = json_of(&s.ok("set_raytracing", json!({"mode": "full"})));
    assert_eq!(reply["active"].as_bool(), Some(supported), "{reply}");
    let full = s.screenshot("rayons_mcp_full").unwrap();
    let state = json_of(&s.ok("get_ray_tracing", json!({})));
    eprintln!("{state}");
    if supported {
        for k in ["shadows", "reflections", "ao", "denoise"] {
            assert_eq!(state["state"][k], true, "{k} : {state}");
        }
        assert!(
            different_pixels(&low, &full) > 500,
            "le ray tracing doit changer l'image"
        );
    } else {
        assert!(
            state["state"]["status"].as_str().unwrap().contains("repli"),
            "{state}"
        );
        assert_eq!(state["state"]["reflections"], false, "{state}");
    }

    // Réglage fin par effet : reflets coupés, AO plus large.
    s.ok(
        "set_render_effect",
        json!({"effect": "ray_tracing", "settings": {"reflections": false, "ao_radius": 2.5}}),
    );
    s.screenshot("rayons_mcp_sans_reflets").unwrap();
    let state = json_of(&s.ok("get_ray_tracing", json!({})));
    // Le mode « full » passe devant la surcharge pour les interrupteurs.
    assert_eq!(state["scene_override"]["ao_radius"], 2.5, "{state}");
    assert_eq!(state["effective"]["ao_radius"], 2.5, "{state}");

    // Champ inconnu : erreur lisible qui liste les champs.
    let err = s
        .call(
            "set_render_effect",
            json!({"effect": "ray_tracing", "settings": {"reflets": true}}),
        )
        .unwrap_err();
    assert!(
        err.contains("reflets") && err.contains("ray_tracing"),
        "{err}"
    );

    // Path tracing : actif seulement si le GPU lit les sommets touchés.
    let reply = json_of(&s.ok("set_raytracing", json!({"mode": "path_tracing"})));
    s.screenshot("rayons_mcp_path").unwrap();
    let state = json_of(&s.ok("get_ray_tracing", json!({})));
    let caps = json_of(&s.ok("get_render_capabilities", json!({})));
    let path_ok = caps["path_tracing"].as_bool().unwrap();
    assert_eq!(reply["active"].as_bool(), Some(path_ok), "{reply}");
    assert_eq!(
        state["state"]["path_tracing"].as_bool(),
        Some(path_ok),
        "{state}"
    );

    // Annulations : retour au préréglage bas, rien de tracé.
    s.ok("undo", json!({}));
    s.ok("undo", json!({}));
    s.ok("undo", json!({}));
    s.screenshot("rayons_mcp_annule").unwrap();
    let state = json_of(&s.ok("get_ray_tracing", json!({})));
    assert_eq!(state["state"]["reflections"], false, "{state}");
    assert_eq!(state["state"]["path_tracing"], false, "{state}");
}
