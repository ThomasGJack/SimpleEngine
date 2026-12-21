//! Phase 72 : l'IA pose des modèles Maille (géométrie virtualisée) par MCP (`create_entity` +
//! `Maille`), les vérifie par capture, provoque une erreur lisible puis supprime et annule.
//! Rendu GPU réel ; sans GPU (ou GPU sans Maille) : ignoré, sauf si `SE_REQUIRE_GPU=1`.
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
            json!({"width": 480, "height": 270, "eye": [0, 6, 26], "look_at": [0, 2, 0]}),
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
    image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| u16::from(p[1]) > u16::from(p[0]) + 25 && p[1] > p[2] + 10)
        .count()
}

#[test]
fn ai_places_maille_models_through_mcp() {
    let mut s = Session::new();
    s.create(json!({"Name": "soleil", "DirectionalLight": {"shadows": false}}));
    s.create(json!({
        "Name": "sol",
        "Model3d": {"model": "@plan", "tint": [0.45, 0.38, 0.3, 1.0]},
        "Transform3d": {"translation": [0, 0, 0], "scale": [200, 1, 200]}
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

    // 25 arbres : un seul lot Maille (même modèle, mêmes réglages).
    let mut ids = Vec::new();
    for i in 0..25 {
        let (x, z) = ((i % 5) as f32 * 5.0 - 10.0, (i / 5) as f32 * 5.0 - 10.0);
        ids.push(s.create(json!({
            "Transform3d": {"translation": [x, 0, z]},
            "Maille": {"model": "@arbre"}
        })));
    }
    let planted = s.shot("2_arbres_maille").unwrap();
    let trees = tree_pixels(&planted);
    if trees < 50 && std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") {
        eprintln!("Maille indisponible sur ce GPU : test ignoré");
        return;
    }
    assert!(trees > 480 * 270 / 20, "{trees} pixels d'arbres");

    // Réglage invalide : l'erreur dit quoi corriger.
    s.call(
        "set_component",
        json!({"id": ids[0], "name": "Maille", "value": {"model": "@arbre", "threshold": 99}}),
    )
    .unwrap();
    let err = s.shot("3_erreur").unwrap_err();
    assert!(err.contains("threshold"), "{err}");
    s.call("undo", json!({})).unwrap();

    // Suppression d'un arbre du premier rang puis annulation : le lot suit.
    s.call("delete_entity", json!({"id": ids[22], "confirm": true}))
        .unwrap();
    let fewer = tree_pixels(&s.shot("4_un_de_moins").unwrap());
    assert!(fewer < trees, "{fewer} ≥ {trees}");
    s.call("undo", json!({})).unwrap();
    let back = tree_pixels(&s.shot("5_annule").unwrap());
    assert!(back.abs_diff(trees) < trees / 20, "{back} ≠ {trees}");
}

/// Phase 73 : une forêt `ScatterField` en vraie géométrie (`maille: true`) avec le feuillu
/// intégré, puis le même champ en imposteurs (phase 21) : les deux s'affichent.
#[test]
fn ai_plants_a_maille_forest_through_mcp() {
    let mut s = Session::new();
    s.create(json!({"Name": "soleil", "DirectionalLight": {}}));
    s.create(json!({
        "Name": "sol",
        "Model3d": {"model": "@plan", "tint": [0.45, 0.38, 0.3, 1.0]},
        "Transform3d": {"translation": [0, 0, 0], "scale": [2000, 1, 2000]}
    }));
    let forest = s.create(json!({
        "Name": "forêt",
        "Transform3d": {"translation": [0, 0, -1020]},
        "ScatterField": {"model": "@feuillu", "count": 200000, "area": [2000, 2000],
                         "maille": true}
    }));
    let maille = match s.shot("6_foret_maille") {
        Ok(image) => image,
        Err(err) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {err}");
            return;
        }
        Err(err) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {err}"),
    };
    let leaves = tree_pixels(&maille);
    assert!(leaves > 480 * 270 / 10, "{leaves} pixels de feuillage");
    // Même champ sans Maille : imposteurs de la phase 21, la forêt reste là.
    s.call(
        "set_component",
        json!({"id": forest, "name": "ScatterField", "value": {"model": "@feuillu",
               "count": 200000, "area": [2000, 2000], "maille": false}}),
    )
    .unwrap();
    let classic = tree_pixels(&s.shot("7_foret_classique").unwrap());
    assert!(classic > 480 * 270 / 10, "{classic} pixels de feuillage");
}
