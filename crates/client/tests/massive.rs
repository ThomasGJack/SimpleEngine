//! Validation phase 21 : l'IA plante une forêt d'un million d'arbres uniquement par MCP
//! (`create_entity` + `ScatterField`), la vérifie par capture, change sa graine, la supprime
//! et annule. Rendu GPU réel ; sans GPU : ignoré, sauf si `SE_REQUIRE_GPU=1`.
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

    fn create(&mut self, components: Value) -> u64 {
        let reply = self
            .call("create_entity", json!({ "components": components }))
            .unwrap();
        reply
            .iter()
            .find_map(|c| match c {
                ToolContent::Json(v) => v["id"].as_u64(),
                ToolContent::Text(t) => serde_json::from_str::<Value>(t).ok()?["id"].as_u64(),
                ToolContent::Png(_) => None,
            })
            .unwrap()
    }

    /// Capture depuis un point de vue libre de l'IA (`eye`, `look_at`).
    fn shot(&mut self, name: &str) -> Result<ImageData, String> {
        let reply = self.call(
            "screenshot",
            json!({"width": 480, "height": 270, "eye": [0, 30, 1050], "look_at": [0, 0, 600]}),
        )?;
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
        Ok(ImageData::from_png_bytes(&png, name).unwrap())
    }
}

fn tree_pixels(image: &ImageData) -> usize {
    // Feuillage : vert franc, plus saturé que le sol olive.
    image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| u16::from(p[1]) > u16::from(p[0]) + 25 && p[1] > p[2] + 10)
        .count()
}

#[test]
fn ai_plants_a_million_trees_through_mcp() {
    let mut s = Session::new();
    s.create(json!({"Name": "soleil", "DirectionalLight": {"shadows": false}}));
    s.create(json!({
        "Name": "sol",
        "Model3d": {"model": "@plan", "tint": [0.35, 0.42, 0.22, 1.0]},
        "Transform3d": {"translation": [0, 0, 0], "scale": [4000, 1, 4000]}
    }));
    let empty = match s.shot("1_sol_nu") {
        Ok(image) => image,
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            return;
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    };
    assert!(tree_pixels(&empty) < 50);

    // Un million d'arbres en un seul composant.
    let forest = s.create(json!({
        "Name": "forêt",
        "Transform3d": {"translation": [0, 0, 0]},
        "ScatterField": {"model": "@sapin", "count": 1000000, "area": [2000, 2000], "seed": 1}
    }));
    let planted = s.shot("2_foret").unwrap();
    let trees = tree_pixels(&planted);
    assert!(trees > 480 * 270 / 6, "{trees} pixels d'arbres");

    // L'IA lit le composant, puis change la graine : autre forêt, même densité.
    let read = s
        .call(
            "get_component",
            json!({"id": forest, "name": "ScatterField"}),
        )
        .unwrap();
    assert!(format!("{read:?}").contains("1000000"), "{read:?}");
    s.call(
        "set_component",
        json!({"id": forest, "name": "ScatterField",
               "value": {"model": "@arbre", "count": 1000000, "area": [2000, 2000], "seed": 9}}),
    )
    .unwrap();
    let other = s.shot("3_feuillus").unwrap();
    let diff = planted
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(other.rgba().as_chunks::<4>().0.iter())
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 12))
        .count();
    assert!(diff > 5_000, "{diff} pixels changés");

    // Suppression puis annulation.
    s.call("delete_entity", json!({"id": forest, "confirm": true}))
        .unwrap();
    let removed = s.shot("4_supprimee").unwrap();
    assert!(tree_pixels(&removed) < 50);
    s.call("undo", json!({})).unwrap();
    let back = s.shot("5_annulee").unwrap();
    assert!(tree_pixels(&back) > 480 * 270 / 6);

    // Valeur invalide : l'erreur dit quoi corriger.
    s.create(json!({
        "Transform3d": {"translation": [0, 0, 0]},
        "ScatterField": {"model": "@sapin", "count": 10, "area": [0, 10]}
    }));
    let err = s.shot("6_erreur").unwrap_err();
    assert!(err.contains("area"), "{err}");
}

#[test]
fn unknown_builtin_lists_the_existing_ones() {
    let err = client::view3d::load_model_data(std::path::Path::new("@licorne")).unwrap_err();
    assert!(err.to_string().contains("@sapin"), "{err}");
}
