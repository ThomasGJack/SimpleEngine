//! Validation phase 124 (partie MCP) : les ambiances de couleurs, le contrôle par zone de
//! luminosité et la sortie HDR se règlent en un appel, se vérifient et s'annulent.
//!
//! La partie capture demande un GPU (matériel ou logiciel) ; sans GPU elle est ignorée,
//! sauf si `SE_REQUIRE_GPU=1`.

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

/// Couleur moyenne (rouge, vert, bleu) de l'image.
fn mean(image: &ImageData) -> [f32; 3] {
    let pixels = image.rgba().as_chunks::<4>().0;
    [0, 1, 2]
        .map(|c| pixels.iter().map(|p| f32::from(p[c])).sum::<f32>() / pixels.len() as f32 / 255.0)
}

#[test]
fn looks_change_the_colours_and_undo() {
    let mut s = Session::new();
    s.ok("load_scene", json!({"path": "scenes/village3d.sescene"}));
    s.ok("set_render_quality", json!({"quality": "low"}));
    s.ok("apply_color_look", json!({"look": "neutral"}));
    let Some(neutral) = s.screenshot("ambiance_neutral") else {
        return;
    };
    let base = mean(&neutral);
    let mut look = |name: &str| {
        s.ok("apply_color_look", json!({"look": name}));
        mean(&s.screenshot(&format!("ambiance_{name}")).unwrap())
    };
    let warmth = |m: [f32; 3]| m[0] - m[2];
    let light = |m: [f32; 3]| (m[0] + m[1] + m[2]) / 3.0;
    let spread = |m: [f32; 3]| m[0].max(m[1]).max(m[2]) - m[0].min(m[1]).min(m[2]);
    assert!(warmth(look("warm")) > warmth(base) + 0.03);
    assert!(warmth(look("cold")) < warmth(base) - 0.03);
    assert!(spread(look("noir")) < 0.01);
    let night = look("night");
    assert!(light(night) < light(base) * 0.8, "{night:?} {base:?}");
    assert!(warmth(night) < warmth(base), "{night:?} {base:?}");
    for name in ["cinema", "vivid", "vintage", "horror"] {
        let m = look(name);
        assert!(
            (0..3).any(|c| (m[c] - base[c]).abs() > 0.004),
            "{name} ne change rien : {m:?} {base:?}"
        );
        assert!(light(m) > 0.1, "{name} trop sombre : {m:?}");
    }

    // Force nulle : l'image neutre. Annulation : l'ambiance d'avant.
    let horror = s.screenshot("ambiance_horror").unwrap();
    s.ok("apply_color_look", json!({"look": "noir", "strength": 0}));
    assert_eq!(
        s.screenshot("ambiance_zero").unwrap().rgba(),
        neutral.rgba()
    );
    s.ok("undo", json!({}));
    assert_eq!(s.screenshot("ambiance_undo").unwrap().rgba(), horror.rgba());

    // Réglage fin : du rouge dans les ombres seulement.
    s.ok("apply_color_look", json!({"look": "neutral"}));
    s.ok(
        "set_render_effect",
        json!({"effect": "color_grading", "settings": {"shadows": [0.6, 0.0, 0.0]}}),
    );
    let red = s.screenshot("ombres_rouges").unwrap();
    let (mut dark, mut bright) = (vec![], vec![]);
    for (a, b) in neutral
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(red.rgba().as_chunks::<4>().0)
    {
        let l = 0.2126 * f32::from(a[0]) + 0.7152 * f32::from(a[1]) + 0.0722 * f32::from(a[2]);
        let more = f32::from(b[0]) - f32::from(a[0]);
        if l < 80.0 {
            dark.push(more);
        } else if l > 140.0 {
            bright.push(more);
        }
    }
    let average = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    assert!(
        dark.len() > 50 && average(&dark) > 5.0,
        "{}",
        average(&dark)
    );
    assert!(average(&bright).abs() < 1.0, "{}", average(&bright));

    let err = s
        .call("apply_color_look", json!({"look": "sépia"}))
        .unwrap_err();
    assert!(err.contains("vintage"), "{err}");
}

#[test]
fn hdr_output_is_set_read_and_undone() {
    let mut s = Session::new();
    let state = json_of(&s.ok("get_hdr_output", json!({})));
    assert_eq!(state["settings"]["mode"], json!("off"), "{state}");
    assert_eq!(state["output"], Value::Null, "sans fenêtre : {state}");
    s.ok(
        "set_hdr_output",
        json!({"mode": "auto", "paper_white": 250}),
    );
    let state = json_of(&s.ok("get_hdr_output", json!({})));
    assert_eq!(state["settings"]["mode"], json!("auto"), "{state}");
    assert_eq!(state["settings"]["paper_white"], json!(250.0), "{state}");
    s.ok("undo", json!({}));
    let state = json_of(&s.ok("get_hdr_output", json!({})));
    assert_eq!(state["settings"]["mode"], json!("off"), "{state}");
    for (args, word) in [
        (json!({"mode": "hdr10"}), "auto"),
        (json!({"paper_white": 5}), "80"),
        (json!({"peak": 50_000}), "10000"),
        (json!({}), "rien à changer"),
    ] {
        let err = s.call("set_hdr_output", args).unwrap_err();
        assert!(err.contains(word), "{err}");
    }
}
