//! Validation phase 180 (écrans de chargement) : un écran se crée d'une phrase par MCP, se
//! regarde à trois moments de l'attente et à chaque échec, se redessine et s'annule.
//! Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
//! `SE_SHOT_DIR=dossier` enregistre les captures.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::capture::Capturer;
use se_command::CommandHistory;
use se_core::Engine;
use se_loading::{CONFIG_FILE, Loading, LoadingConfig, LoadingOrder, LoadingOrders, Style};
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
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_attente_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui")).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
        }
    }

    /// `false` sans GPU : le test est ignoré.
    fn draws(&mut self) -> bool {
        match self.call("loading_preview", json!({})) {
            Ok(_) => true,
            Err(e) => {
                assert!(
                    std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1"),
                    "GPU requis : {e}"
                );
                eprintln!("ignoré : pas de GPU ({e})");
                false
            }
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.root.clone();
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

    fn json(&mut self, tool: &str, args: Value) -> Value {
        let reply = self.call(tool, args).unwrap();
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => serde_json::from_str(t).ok(),
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    fn shot(&mut self, name: &str, args: Value) -> ImageData {
        let reply = self.call("loading_preview", args).unwrap();
        let bytes = reply.iter().find_map(|c| match c {
            ToolContent::Png(b) => Some(b),
            _ => None,
        });
        let bytes = bytes.unwrap();
        if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(format!("{dir}/{name}.png"), bytes).unwrap();
        }
        ImageData::from_png_bytes(bytes, name).unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Largeur de la barre : pixels de la couleur choisie, sur la ligne qui en a le plus.
fn bar(image: &ImageData, [r, g, b]: [u8; 3]) -> usize {
    let near = |p: &[u8]| {
        [(p[0], r), (p[1], g), (p[2], b)]
            .iter()
            .all(|(a, b)| a.abs_diff(*b) < 60)
    };
    image
        .rgba()
        .chunks_exact(image.width() as usize * 4)
        .map(|row| row.as_chunks::<4>().0.iter().filter(|p| near(*p)).count())
        .max()
        .unwrap()
}

/// Un rond clair sur fond transparent.
fn logo(path: &std::path::Path) {
    let (size, half) = (128_u32, 64.0_f32);
    let mut rgba = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let d = (x as f32 - half).hypot(y as f32 - half);
            let on = d < 60.0 && !(24.0..36.0).contains(&d);
            rgba.extend([90, 200, 250, if on { 255 } else { 0 }]);
        }
    }
    let image = ImageData::from_rgba(size, size, rgba).unwrap();
    std::fs::write(path, image.to_png().unwrap()).unwrap();
}

#[test]
fn a_screen_is_made_from_one_sentence_and_seen_at_three_moments() {
    let mut s = Session::new("phrase");
    if !s.draws() {
        return;
    }
    logo(&s.root.join("ui/logo.png"));
    s.json(
        "loading_screen_set",
        json!({ "logo": "ui/logo.png", "accent": "#ff8c1a",
                "tips": ["Cours avec Maj.", "Les coffres brillent la nuit."] }),
    );
    let orange = [0xff, 0x8c, 0x1a];
    let widths: Vec<usize> = [("debut", 0.1), ("milieu", 0.5), ("fin", 1.0)]
        .into_iter()
        .map(|(name, share)| bar(&s.shot(name, json!({ "progress": share })), orange))
        .collect();
    // La barre suit l'avancement, et le logo est à l'écran.
    assert!(widths[0] * 3 < widths[1], "{widths:?}");
    assert!(widths[1] * 3 < widths[2] * 2, "{widths:?}");
    let shot = s.shot("milieu", json!({}));
    assert!(bar(&shot, [90, 200, 250]) > 30, "logo absent");
    // Un aperçu ne laisse rien derrière lui.
    assert!(!s.engine.world.contains_resource::<Loading>());

    // Chaque modèle et chaque échec se dessine.
    for style in Style::NAMES {
        s.json("loading_screen_set", json!({ "style": style }));
        s.shot(&format!("modele-{style}"), json!({ "progress": 0.6 }));
    }
    s.json("loading_screen_set", json!({ "style": "bar" }));
    let calm = s.shot("calme", json!({ "progress": 0.55 }));
    for failure in ["missing", "unreachable", "cut", "stuck"] {
        let args = json!({ "progress": 0.55, "failure": failure });
        let shot = s.shot(&format!("echec-{failure}"), args);
        assert_ne!(calm.rgba(), shot.rgba(), "{failure} ne se voit pas");
    }
}

#[test]
fn settings_are_checked_kept_and_undone() {
    let mut s = Session::new("reglages");
    let defaults = s.json("loading_screen_get", json!({}));
    assert!(defaults["file"].is_null());
    assert_eq!(defaults["settings"]["style"], "bar");

    s.json(
        "loading_screen_set",
        json!({ "style": "ring", "min_seconds": 1.5, "transition": "slide_up" }),
    );
    // Un second réglage garde le premier, `null` rend celui du moteur.
    s.json("loading_screen_set", json!({ "press_to_play": true }));
    s.json("loading_screen_set", json!({ "min_seconds": null }));
    let config = LoadingConfig::load(&s.root).unwrap();
    assert_eq!(config.style, Style::Ring);
    assert!(config.press_to_play && config.min_seconds == 0.0);

    // Refusé : rien n'est écrit, et le message dit ce qui existe.
    logo(&s.root.join("ui/logo.png"));
    let before = std::fs::read(s.root.join(CONFIG_FILE)).unwrap();
    for (args, expected) in [
        (json!({ "logo": "ui/absent.png" }), "ui/logo.png"),
        (json!({ "logo": "../secret.png" }), "PNG des assets"),
        (json!({ "accent": "orange" }), "accent"),
        (
            json!({ "steps": [{ "id": "shaders", "text": "x" }] }),
            "déjà prise",
        ),
    ] {
        let error = s.call("loading_screen_set", args).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    assert_eq!(before, std::fs::read(s.root.join(CONFIG_FILE)).unwrap());

    s.call("undo", json!({})).unwrap();
    s.call("undo", json!({})).unwrap();
    assert!(!LoadingConfig::load(&s.root).unwrap().press_to_play);

    // L'écran redessiné par le projet demande une confirmation avant d'être remplacé.
    s.call("loading_screen_export", json!({})).unwrap();
    let doc = se_ui::ScreenDoc::load(&s.root.join("ui/loading.seui")).unwrap();
    assert!(se_loading::screen::is_bound(&doc));
    let error = s.call("loading_screen_export", json!({})).unwrap_err();
    assert!(error.contains("confirm"), "{error}");
    s.call("loading_screen_export", json!({ "confirm": true }))
        .unwrap();
    let now = s.json("loading_screen_get", json!({}));
    assert_eq!(now["screen"], "ui/loading.seui");
}

#[test]
fn progress_is_read_and_a_failure_answered() {
    let mut s = Session::new("reponse");
    let empty = s.json("loading_status", json!({}));
    assert_eq!(empty["loading"], false);
    let error = s
        .call("loading_answer", json!({ "answer": "retry" }))
        .unwrap_err();
    assert!(error.contains("aucun chargement"), "{error}");
    let error = s.call("loading_preview", json!({ "live": true }));
    assert!(error.unwrap_err().contains("aucun chargement"));

    // Le client pose l'état du chargement dans le monde.
    let look = se_loading::LoadingLook {
        config: LoadingConfig::default(),
        name: "Essai".to_owned(),
    };
    let stuck = se_loading::LoadingPreview::sample(look, 0.5, Some("missing"));
    s.engine.world.insert_resource(stuck.loading);
    let status = s.json("loading_status", json!({}));
    assert!(
        status["failure"].to_string().contains("maison.glb"),
        "{status}"
    );
    assert!(status["steps"].as_array().unwrap().len() >= 5, "{status}");

    let error = s.call("loading_answer", json!({ "answer": "play" }));
    assert!(error.unwrap_err().contains("retry, continue, menu"));
    s.call("loading_answer", json!({ "answer": "retry" }))
        .unwrap();
    let orders = &s.engine.world.resource::<LoadingOrders>().0;
    let retry = LoadingOrder::Answer(se_loading::Answer::Retry);
    assert_eq!(orders.last(), Some(&retry));
}
